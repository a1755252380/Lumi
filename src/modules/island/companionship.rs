//! 仅在事件到来时计算。只保留计数及单调时钟，不保留输入、通知或剪贴板内容。
use lumi_core::{
    bonds::{TouchKind, preferred_touch_from_counts},
    config::{Island, RobotCompanionStyle},
};
use lumi_island::BubbleIntent;
use std::{collections::HashMap, time::Instant};

/// 连续忙碌程度：仅基于已有活动/打字时长，不新增任何系统钩子。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BusyLevel {
    None,
    Moderate,
    Deep,
}

impl BusyLevel {
    pub fn from_streaks(active_streak_secs: u32, typing_streak_secs: u32) -> Self {
        if typing_streak_secs >= 30 * 60 || active_streak_secs >= 60 * 60 {
            Self::Deep
        } else if typing_streak_secs >= 15 * 60 || active_streak_secs >= 30 * 60 {
            Self::Moderate
        } else {
            Self::None
        }
    }

    pub fn is_busy(self) -> bool {
        !matches!(self, Self::None)
    }
}

/// 入口标识：用于桌宠接入前与灵动岛共享去重和静默状态的最小试验。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub(super) enum Entry {
    Island,
    Pet,
}

impl Entry {
    const fn bit(self) -> u8 {
        match self {
            Self::Island => 1 << 0,
            Self::Pet => 1 << 1,
        }
    }
}

#[derive(Default)]
pub(super) struct Companion {
    pub story: super::encounters::Story,
    recent: HashMap<String, History>,
    last_ambient: Option<Instant>,
    temp_muted_until: Option<Instant>,
    feedback_target: Option<(String, BubbleIntent, bool)>,
    active_entries: u8,
    last_touch_claim: Option<(Entry, Instant)>,
    last_ai_claim: Option<(Entry, Instant)>,
}

#[derive(Default)]
struct History {
    touch: Option<Instant>,
    touches: u8,
    excitement: u8,
    fatigue: u8,
    pet_count: u32,
    hold_count: u32,
    returned: Option<Instant>,
    care: Option<Instant>,
    last_ambient: Option<Instant>,
    dismissed: Option<Instant>,
    skips: u8,
    care_ignores: u8,
    last_care_ignore: Option<Instant>,
    ambient_ignores: u8,
    last_ambient_ignore: Option<Instant>,
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(super) enum Mood {
    #[default]
    Neutral,
    Warm,
    Excited,
    Resting,
}

impl Mood {
    pub fn line(&self) -> Option<&'static str> {
        match self {
            Self::Warm => Some("还想再摸摸呀"),
            Self::Excited => Some("再摸就要开心得冒泡啦"),
            Self::Resting => Some("轻一点，陪我歇一会儿吧"),
            Self::Neutral => None,
        }
    }
}

fn within(time: Option<Instant>, now: Instant, seconds: u64) -> bool {
    time.is_some_and(|t| now.saturating_duration_since(t).as_secs() < seconds)
}

impl Companion {
    pub fn enabled(cfg: &Island) -> bool {
        cfg.enabled
            && cfg.robot_companionship
            && cfg.companion_preferences.enabled
            && cfg.companion_style() != RobotCompanionStyle::Quiet
    }

    pub fn configure(&mut self, cfg: &Island) {
        if !Self::enabled(cfg) {
            *self = Self::default();
            return;
        }
        self.story.configure(cfg);
        // 无关设置热更新时仍能对屏幕上的气泡反馈，切换人格或关掉自适应则立即解绑。
        if !cfg.companion_preferences.adaptive
            || self
                .feedback_target
                .as_ref()
                .is_none_or(|(id, _, _)| id != &cfg.bubble_ai.personas.active)
        {
            self.feedback_target = None;
        }
        self.recent.retain(|id, history| {
            if !cfg.companion_preferences.adaptive {
                history.skips = 0;
                history.dismissed = None;
                history.care_ignores = 0;
                history.last_care_ignore = None;
                history.ambient_ignores = 0;
                history.last_ambient_ignore = None;
            }
            id.is_empty()
                || cfg.bubble_ai.personas.custom.contains_key(id)
                || lumi_core::persona::presets().contains_key(id)
        });
    }

    pub fn observe(&mut self, cfg: &Island, event: &BubbleIntent, now: Instant) -> Mood {
        self.observe_with_style(cfg, event, 1, now)
    }

    /// 按人格行为倾向推进亲近节奏，同时累计本次会话的互动方式偏好。
    /// 1=温柔(均衡), 2=害羞(慢热), 3=活泼(热得快易累), 4=克制(稳重不易大起大落), 5=调皮(起伏快恢复快)。
    pub fn observe_with_style(
        &mut self,
        cfg: &Island,
        event: &BubbleIntent,
        style: u8,
        now: Instant,
    ) -> Mood {
        if !Self::enabled(cfg) {
            return Mood::Neutral;
        }
        let id = &cfg.bubble_ai.personas.active;
        let h = self.recent.entry(id.clone()).or_default();
        match event {
            BubbleIntent::LockScreenReunion | BubbleIntent::FullscreenReturn => {
                h.returned = Some(now);
                h.touches = 0;
                h.excitement = 0;
                h.fatigue = 0;
                h.touch = None;
                Mood::Neutral
            }
            BubbleIntent::Petting | BubbleIntent::Hold => {
                // 用户主动互动说明愿意回应，顺势缓解此前对关心/闲聊的忽略退避。
                h.care_ignores = 0;
                h.last_care_ignore = None;
                h.ambient_ignores = 0;
                h.last_ambient_ignore = None;
                if cfg.companion_preferences.adaptive && cfg.companion_preferences.bonds {
                    for idx in 0..3 {
                        self.story.persist_care_backoff(idx, 0);
                    }
                }
                match event {
                    BubbleIntent::Petting => h.pet_count = h.pet_count.saturating_add(1),
                    BubbleIntent::Hold => h.hold_count = h.hold_count.saturating_add(1),
                    _ => {}
                }
                if !within(h.touch, now, 90) {
                    h.touches = 0;
                }
                let elapsed = h.touch.map_or(255, |t| {
                    now.saturating_duration_since(t).as_secs().min(255) as u8
                });
                let (exc_decay, exc_gain, fat_decay, fat_gain, rest_at, exc_at, warm_touches) =
                    match style {
                        // 害羞：慢热，需要更多次轻柔互动才暖起来，不易被吓到
                        2 => (2u8, 26u8, 1u8, 18u8, 90u8, 78u8, 3u8),
                        // 活泼：热得快，第 2 次就可能兴奋，但也更容易玩累
                        3 => (2, 44, 1, 26, 85, 72, 2),
                        // 克制：稳重长情，不易进入过度兴奋，也不易疲倦
                        4 => (2, 24, 1, 15, 96, 88, 2),
                        // 调皮：升温快、冷却和恢复也快，起伏更灵动
                        5 => (3, 42, 2, 24, 88, 74, 2),
                        // 温柔 / 默认：均衡节奏
                        _ => (2, 36, 1, 22, 90, 75, 2),
                    };
                h.excitement = h
                    .excitement
                    .saturating_sub(elapsed.saturating_mul(exc_decay))
                    .saturating_add(exc_gain)
                    .min(100);
                h.fatigue = h
                    .fatigue
                    .saturating_sub(elapsed.saturating_mul(fat_decay))
                    .saturating_add(fat_gain)
                    .min(100);
                h.touch = Some(now);
                h.touches = (h.touches + 1).min(6);
                // 连续互动先兴奋再疲倦，短暂休息恢复；久别后首次互动更亲近。
                if h.fatigue >= rest_at {
                    Mood::Resting
                } else if h.excitement >= exc_at {
                    Mood::Excited
                } else if h.touches >= warm_touches || within(h.returned, now, 180) {
                    Mood::Warm
                } else {
                    Mood::Neutral
                }
            }
            _ => Mood::Neutral,
        }
    }

    /// 返回当前人格在本次会话中识别出的偏好互动方式（受本地互动记忆开关控制）。
    pub fn preferred_touch(&self, cfg: &Island) -> Option<TouchKind> {
        if !Self::enabled(cfg) {
            return None;
        }
        let h = self.recent.get(&cfg.bubble_ai.personas.active)?;
        preferred_touch_from_counts(h.pet_count, h.hold_count)
    }

    pub fn muted(&self, cfg: &Island, event: &BubbleIntent, now: Instant) -> bool {
        self.muted_with_activity(cfg, event, 0, 0, now)
    }

    pub fn clear_temp_mute(&mut self) {
        self.temp_muted_until = None;
    }

    /// 结合打扰程度、连续忙碌状态、临时静音与忽略退避判断是否应静默主动气泡。
    pub fn muted_with_activity(
        &self,
        cfg: &Island,
        event: &BubbleIntent,
        active_streak_secs: u32,
        typing_streak_secs: u32,
        now: Instant,
    ) -> bool {
        let prefs = &cfg.companion_preferences;
        if !prefs.proactivity.allow_ambient() {
            return true;
        }
        if !Self::enabled(cfg) {
            if prefs.adaptive && self.temp_muted_until.is_some_and(|until| now < until) {
                return true;
            }
            // 未开启本地互动记忆时，仍尊重用户设定的“忙碌自动降噪”与“最短间隔”。
            let is_care = care(event);
            if prefs.busy_mute && typing_streak_secs >= 15 * 60 && !is_care {
                return true;
            }
            return within(self.last_ambient, now, prefs.global_interval_secs());
        }
        let id = &cfg.bubble_ai.personas.active;
        let h = self.recent.get(id);
        let busy_guard = prefs.busy_mute && prefs.adaptive;
        let busy = if busy_guard {
            BusyLevel::from_streaks(active_streak_secs, typing_streak_secs)
        } else {
            BusyLevel::None
        };
        let is_care = care(event);
        // 连续专注打字 15 分钟以上且开启忙碌降噪时，静默与工作无关的纯闲聊主动气泡。
        if busy_guard && typing_streak_secs >= 15 * 60 && !is_care {
            return true;
        }
        let base_interval = prefs.interval(id);
        let interval = match busy {
            BusyLevel::Deep if !is_care => base_interval.saturating_mul(3),
            BusyLevel::Moderate if !is_care => base_interval.saturating_mul(2),
            _ => base_interval,
        };
        let skips = h
            .filter(|v| prefs.adaptive && within(v.dismissed, now, 1800.max(base_interval * 2)))
            .map_or(0, |v| v.skips);
        // 活跃 / 粘人档下自然消失不再额外加倍惩罚，仅右键挥走才触发安静期。
        let penalize_passive_ignore = !prefs.proactivity.allow_daydream_bubble();
        let ambient_backoff = h
            .filter(|v| {
                prefs.adaptive
                    && penalize_passive_ignore
                    && v.ambient_ignores >= 2
                    && within(v.last_ambient_ignore, now, 7200)
            })
            .map_or(0u8, |_| 1);
        let total_shift = skips.saturating_add(ambient_backoff).min(3);
        let global = prefs.global_interval_secs();
        let mem_care_ignores = h
            .filter(|v| prefs.adaptive && within(v.last_care_ignore, now, 86_400))
            .map_or(0, |v| v.care_ignores);
        let persisted_care_ignores = if prefs.adaptive && prefs.bonds {
            care_index(event).map_or(0, |idx| self.story.care_backoff(idx))
        } else {
            0
        };
        let care_ignores = mem_care_ignores.max(persisted_care_ignores);
        let care_cooldown = 1800u64 << care_ignores.min(3);
        // 多次忽略关心且正处于忙碌时，不再打扰。
        if is_care && care_ignores >= 3 && busy.is_busy() {
            return true;
        }
        within(self.last_ambient, now, global)
            || h.is_some_and(|v| {
                // 悬停会暂停气泡退场，拒绝后的安静期应从右键时刻开始。
                let start = if skips > 0 {
                    v.last_ambient.max(v.dismissed)
                } else {
                    v.last_ambient
                };
                within(start, now, interval * (1 << total_shift))
            })
            || (is_care && h.is_some_and(|v| within(v.care, now, care_cooldown)))
    }

    pub fn shown(&mut self, cfg: &Island, event: Option<&BubbleIntent>, now: Instant) {
        self.feedback_target = None;
        if let Some(event) = event {
            self.last_ambient = Some(now);
            if !Self::enabled(cfg) {
                return;
            }
            let id = &cfg.bubble_ai.personas.active;
            let h = self.recent.entry(id.clone()).or_default();
            h.last_ambient = Some(now);
            if care(event) {
                h.care = Some(now);
            }
            if cfg.companion_preferences.adaptive {
                self.feedback_target = Some((id.clone(), event.clone(), false));
            }
        }
    }

    /// 用户悬停阅读或点击主动气泡时调用：标记本次已被注意，并恢复对应类型的忽略退避。
    pub fn noticed(&mut self) {
        let mut reset_care_idx = None;
        if let Some((id, event, noticed)) = &mut self.feedback_target {
            *noticed = true;
            if let Some(h) = self.recent.get_mut(id) {
                if let Some(idx) = care_index(event) {
                    h.care_ignores = 0;
                    h.last_care_ignore = None;
                    reset_care_idx = Some(idx);
                } else {
                    h.ambient_ignores = 0;
                    h.last_ambient_ignore = None;
                }
            }
        }
        if let Some(idx) = reset_care_idx {
            self.story.persist_care_backoff(idx, 0);
        }
    }

    /// 主动气泡自然过期消失时调用：若期间从未被悬停或点击，则记为一次忽略并逐步降频。
    pub fn ignored(&mut self, now: Instant) {
        let Some((id, event, noticed)) = self.feedback_target.take() else {
            return;
        };
        if noticed {
            return;
        }
        let h = self.recent.entry(id).or_default();
        if let Some(idx) = care_index(&event) {
            let next = if within(h.last_care_ignore, now, 86_400) {
                (h.care_ignores + 1).min(4)
            } else {
                self.story.care_backoff(idx).saturating_add(1).min(4)
            };
            h.care_ignores = next;
            h.last_care_ignore = Some(now);
            self.story.persist_care_backoff(idx, next);
        } else {
            h.ambient_ignores = if within(h.last_ambient_ignore, now, 7200) {
                (h.ambient_ignores + 1).min(3)
            } else {
                1
            };
            h.last_ambient_ignore = Some(now);
        }
    }

    pub fn dismiss(&mut self, now: Instant) {
        self.temp_muted_until = Some(now + std::time::Duration::from_secs(30 * 60));
        if let Some((id, _, _)) = self.feedback_target.take() {
            let h = self.recent.entry(id).or_default();
            h.skips = if within(h.dismissed, now, 1800) {
                (h.skips + 1).min(3)
            } else {
                1
            };
            h.dismissed = Some(now);
        }
    }

    #[allow(dead_code)]
    pub fn register_entry(&mut self, entry: Entry) {
        self.active_entries |= entry.bit();
    }

    /// 关闭入口（例如关闭桌宠）时立即释放其持有的临时去重状态，不留悬空资源。
    #[allow(dead_code)]
    pub fn unregister_entry(&mut self, entry: Entry) {
        self.active_entries &= !entry.bit();
        if self.last_touch_claim.is_some_and(|(owner, _)| owner == entry) {
            self.last_touch_claim = None;
        }
        if self.last_ai_claim.is_some_and(|(owner, _)| owner == entry) {
            self.last_ai_claim = None;
        }
        if self.active_entries == 0 {
            self.feedback_target = None;
        }
    }

    #[allow(dead_code)]
    pub fn has_entry(&self, entry: Entry) -> bool {
        self.active_entries & entry.bit() != 0
    }

    /// 跨入口互动去重：一次摸头/按住动作在去重窗口内只由首个入口回应一次。
    #[allow(dead_code)]
    pub fn observe_from(
        &mut self,
        entry: Entry,
        cfg: &Island,
        event: &BubbleIntent,
        now: Instant,
    ) -> Option<Mood> {
        if !Self::enabled(cfg) || !self.has_entry(entry) {
            return None;
        }
        if matches!(event, BubbleIntent::Petting | BubbleIntent::Hold) {
            if let Some((owner, at)) = self.last_touch_claim
                && owner != entry
                && now.saturating_duration_since(at).as_millis() < 1500
            {
                return None;
            }
            self.last_touch_claim = Some((entry, now));
        }
        Some(self.observe(cfg, event, now))
    }

    /// 跨入口 AI 请求互斥：静默生效或短时间内已有入口发起请求时不再重复发起。
    #[allow(dead_code)]
    pub fn claim_ai_request(
        &mut self,
        entry: Entry,
        cfg: &Island,
        event: &BubbleIntent,
        now: Instant,
    ) -> bool {
        if !Self::enabled(cfg) || !self.has_entry(entry) || self.muted(cfg, event, now) {
            return false;
        }
        if let Some((_, at)) = self.last_ai_claim
            && now.saturating_duration_since(at).as_millis() < 3000
        {
            return false;
        }
        self.last_ai_claim = Some((entry, now));
        true
    }
}

fn care_index(event: &BubbleIntent) -> Option<usize> {
    match event {
        BubbleIntent::FocusStreak => Some(0),
        BubbleIntent::TimeLateNight => Some(1),
        BubbleIntent::TimeOffWork => Some(2),
        _ => None,
    }
}

fn care(event: &BubbleIntent) -> bool {
    care_index(event).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn enabled() -> Island {
        let mut cfg = Island {
            enabled: true,
            robot_companionship: true,
            robot_companion_style: "balanced".into(),
            ..Default::default()
        };
        cfg.companion_preferences.enabled = true;
        cfg.companion_preferences.adaptive = true;
        cfg.bubble_ai.personas.active = "lumi".into();
        cfg
    }

    #[test]
    fn mood_recovers_isolated_and_clears() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let start = Instant::now();
        let pet = BubbleIntent::Petting;
        for (i, expected) in [
            Mood::Neutral,
            Mood::Warm,
            Mood::Excited,
            Mood::Excited,
            Mood::Resting,
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                c.observe(&cfg, &pet, start + Duration::from_secs(i as u64 * 4)),
                expected
            );
        }
        let now = start + Duration::from_secs(20);
        cfg.bubble_ai.personas.active = "bean".into();
        assert_eq!(c.observe(&cfg, &pet, now), Mood::Neutral);
        cfg.bubble_ai.personas.active = "lumi".into();
        assert_eq!(c.observe(&cfg, &pet, now), Mood::Resting);
        assert_eq!(
            c.observe(&cfg, &pet, now + Duration::from_secs(180)),
            Mood::Neutral
        );
        cfg.companion_preferences.enabled = false;
        c.configure(&cfg);
        c.observe(&cfg, &pet, now);
        assert!(c.recent.is_empty());
    }

    #[test]
    fn dismissal_backoff_and_care_are_scoped() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let now = Instant::now();
        let after = |s| now + Duration::from_secs(s);
        let care = BubbleIntent::FocusStreak;
        let event = BubbleIntent::TimeMorning;
        c.shown(&cfg, Some(&care), now);
        c.dismiss(now);
        assert!(c.muted(&cfg, &event, after(61)));
        assert!(!c.muted(&cfg, &event, after(120)));
        assert!(c.muted(&cfg, &BubbleIntent::TimeLateNight, after(120)));
        cfg.bubble_ai.personas.active = "bean".into();
        assert!(!c.muted(&cfg, &care, after(61)));
        c.shown(&cfg, Some(&event), after(62));
        c.shown(&cfg, None, after(63));
        c.dismiss(after(64));
        assert!(!c.muted(&cfg, &event, after(123)));
        cfg.companion_preferences.interval_minutes = 15;
        cfg.companion_preferences
            .personal_minutes
            .insert("bean".into(), 5);
        assert!(c.muted(&cfg, &event, after(961)));
        assert!(!c.muted(&cfg, &event, after(962)));
    }

    #[test]
    fn delayed_dismissal_survives_unrelated_reload_and_stays_with_its_owner() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let now = Instant::now();
        let after = |s| now + Duration::from_secs(s);
        let event = BubbleIntent::TimeMorning;
        c.shown(&cfg, Some(&event), now);
        c.configure(&cfg);
        c.dismiss(after(80));
        assert!(c.muted(&cfg, &event, after(199)));
        assert!(!c.muted(&cfg, &event, after(200)));
        cfg.companion_preferences.adaptive = false;
        c.configure(&cfg);
        cfg.companion_preferences.adaptive = true;
        c.shown(&cfg, Some(&event), after(210));
        cfg.bubble_ai.personas.active = "bean".into();
        c.configure(&cfg);
        c.dismiss(after(215));
        cfg.bubble_ai.personas.active = "lumi".into();
        assert!(!c.muted(&cfg, &event, after(270)));
    }

    #[test]
    fn pet_and_island_coordination_experiment() {
        let mut c = Companion::default();
        let cfg = enabled();
        let now = Instant::now();
        let pet = BubbleIntent::Petting;
        let event = BubbleIntent::TimeMorning;

        c.register_entry(Entry::Island);
        c.register_entry(Entry::Pet);
        assert!(c.has_entry(Entry::Island) && c.has_entry(Entry::Pet));

        // 1. 一次摸头同时到达两个入口，仅首个入口回应一次
        assert!(c.observe_from(Entry::Pet, &cfg, &pet, now).is_some());
        assert!(
            c.observe_from(Entry::Island, &cfg, &pet, now + Duration::from_millis(200))
                .is_none()
        );

        // 2. 不重复发起 AI 请求
        assert!(c.claim_ai_request(Entry::Pet, &cfg, &event, now));
        assert!(!c.claim_ai_request(
            Entry::Island,
            &cfg,
            &event,
            now + Duration::from_millis(500)
        ));

        // 3. 静默与忽略退避跨入口生效
        c.shown(&cfg, Some(&event), now);
        c.dismiss(now);
        assert!(c.muted(&cfg, &event, now + Duration::from_secs(60)));
        assert!(!c.claim_ai_request(
            Entry::Island,
            &cfg,
            &event,
            now + Duration::from_secs(60)
        ));

        // 4. 关闭桌宠释放其资源，未注册入口不再认领互动
        c.unregister_entry(Entry::Pet);
        assert!(!c.has_entry(Entry::Pet));
        assert!(c.last_touch_claim.is_none());
        assert!(c.last_ai_claim.is_none());
        assert!(
            c.observe_from(Entry::Pet, &cfg, &pet, now + Duration::from_secs(5))
                .is_none()
        );
        // 灵动岛仍可正常响应
        assert!(
            c.observe_from(Entry::Island, &cfg, &pet, now + Duration::from_secs(5))
                .is_some()
        );
    }

    #[test]
    fn busy_streaks_reduce_ambient_presence_without_blocking_care() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let now = Instant::now();
        let after = |s| now + Duration::from_secs(s);
        let ambient = BubbleIntent::TimeMorning;
        let care_event = BubbleIntent::FocusStreak;

        // 连续打字 15 分钟时，纯闲聊直接静默，必要关心仍允许
        assert!(c.muted_with_activity(&cfg, &ambient, 900, 900, now));
        assert!(!c.muted_with_activity(&cfg, &care_event, 900, 900, now));

        // 仅连续活动 30 分钟（未连续打字）时，闲聊间隔拉长至 2 倍（默认 60s -> 120s）
        c.shown(&cfg, Some(&ambient), now);
        assert!(!c.muted_with_activity(&cfg, &ambient, 0, 0, after(61)));
        assert!(c.muted_with_activity(&cfg, &ambient, 1800, 0, after(61)));
        assert!(!c.muted_with_activity(&cfg, &ambient, 1800, 0, after(121)));

        // 关闭自适应开关后，不再因忙碌压低频率
        cfg.companion_preferences.adaptive = false;
        assert!(!c.muted_with_activity(&cfg, &ambient, 1800, 1200, after(61)));
    }

    #[test]
    fn ignored_care_backs_off_and_resets_when_noticed_or_disabled() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let now = Instant::now();
        let after = |s| now + Duration::from_secs(s);
        let care_event = BubbleIntent::FocusStreak;

        // 第 1 次关心自然过期未悬停 -> 冷却从 30 分钟拉长到 60 分钟
        c.shown(&cfg, Some(&care_event), now);
        c.ignored(after(6));
        assert!(c.muted_with_activity(&cfg, &care_event, 0, 0, after(1805)));
        assert!(!c.muted_with_activity(&cfg, &care_event, 0, 0, after(3605)));

        // 第 2 次关心被悬停阅读 -> 视为已注意，自然过期不再算忽略，并恢复 30 分钟正常冷却
        c.shown(&cfg, Some(&care_event), after(3610));
        c.noticed();
        c.ignored(after(3620));
        assert!(!c.muted_with_activity(&cfg, &care_event, 0, 0, after(3610 + 1805)));

        // 连续 3 次忽略关心后，忙碌状态下直接静默
        for i in 0..3u64 {
            let t = after(6000 + i * 10);
            c.shown(&cfg, Some(&care_event), t);
            c.ignored(t + Duration::from_secs(5));
        }
        assert!(c.muted_with_activity(&cfg, &care_event, 1800, 0, after(6000 + 20_000)));

        // 关掉 adaptive 立即清除忽略记忆
        cfg.companion_preferences.adaptive = false;
        c.configure(&cfg);
        cfg.companion_preferences.adaptive = true;
        assert!(!c.muted_with_activity(&cfg, &care_event, 1800, 0, after(6000 + 20_000)));
    }

    #[test]
    fn different_styles_have_distinct_closeness_curves_and_remember_touch_preference() {
        let mut c = Companion::default();
        let mut cfg = enabled();
        let t = Instant::now();
        let step = |i: u64| t + Duration::from_secs(i * 4);

        // 害羞(2) 慢热：第 2 次摸头仍是 Neutral，第 3 次才 Warm
        cfg.bubble_ai.personas.active = "shy".into();
        let shy_seq: Vec<Mood> = (0..3)
            .map(|i| c.observe_with_style(&cfg, &BubbleIntent::Petting, 2, step(i)))
            .collect();
        assert_eq!(shy_seq, vec![Mood::Neutral, Mood::Neutral, Mood::Warm]);

        // 活泼(3) 热得快：第 2 次摸头就进入 Excited
        cfg.bubble_ai.personas.active = "lively".into();
        let lively_seq: Vec<Mood> = (0..2)
            .map(|i| c.observe_with_style(&cfg, &BubbleIntent::Petting, 3, step(i)))
            .collect();
        assert_eq!(lively_seq, vec![Mood::Neutral, Mood::Excited]);

        // 克制(4) 稳重：4 次互动后保持 Warm，不轻易 Excited 或 Resting
        cfg.bubble_ai.personas.active = "calm".into();
        let calm_seq: Vec<Mood> = (0..4)
            .map(|i| c.observe_with_style(&cfg, &BubbleIntent::Hold, 4, step(i)))
            .collect();
        assert_eq!(calm_seq, vec![Mood::Neutral, Mood::Warm, Mood::Warm, Mood::Warm]);
        // 4 次 Hold 后记住用户喜欢长按
        assert_eq!(c.preferred_touch(&cfg), Some(TouchKind::Hold));

        // 关闭本地互动记忆后立即清空偏好
        cfg.companion_preferences.enabled = false;
        c.configure(&cfg);
        assert_eq!(c.preferred_touch(&cfg), None);
    }
}
