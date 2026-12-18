//! 仅在事件到来时计算。只保留计数及单调时钟，不保留输入、通知或剪贴板内容。
use lumi_core::config::{Island, RobotCompanionStyle};
use lumi_island::BubbleIntent;
use std::{collections::HashMap, time::Instant};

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
    recent: HashMap<String, History>,
    last_ambient: Option<Instant>,
    feedback_target: Option<String>,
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
    returned: Option<Instant>,
    care: Option<Instant>,
    last_ambient: Option<Instant>,
    dismissed: Option<Instant>,
    skips: u8,
}

#[derive(Default, Debug, PartialEq)]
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
    fn enabled(cfg: &Island) -> bool {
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
        self.feedback_target = None;
        self.recent.retain(|id, history| {
            if !cfg.companion_preferences.adaptive {
                history.skips = 0;
                history.dismissed = None;
            }
            id.is_empty()
                || cfg.bubble_ai.personas.custom.contains_key(id)
                || lumi_core::persona::presets().contains_key(id)
        });
    }

    pub fn observe(&mut self, cfg: &Island, event: &BubbleIntent, now: Instant) -> Mood {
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
                if !within(h.touch, now, 90) {
                    h.touches = 0;
                }
                let elapsed = h.touch.map_or(255, |t| {
                    now.saturating_duration_since(t).as_secs().min(255) as u8
                });
                h.excitement = h
                    .excitement
                    .saturating_sub(elapsed.saturating_mul(2))
                    .saturating_add(36)
                    .min(100);
                h.fatigue = h
                    .fatigue
                    .saturating_sub(elapsed)
                    .saturating_add(22)
                    .min(100);
                h.touch = Some(now);
                h.touches = (h.touches + 1).min(6);
                // 连续互动先兴奋再疲倦，短暂休息恢复；久别后首次互动更亲近。
                match h.touches {
                    _ if h.fatigue >= 90 => Mood::Resting,
                    _ if h.excitement >= 75 => Mood::Excited,
                    2.. => Mood::Warm,
                    _ if within(h.returned, now, 180) => Mood::Warm,
                    _ => Mood::Neutral,
                }
            }
            _ => Mood::Neutral,
        }
    }

    pub fn muted(&self, cfg: &Island, event: &BubbleIntent, now: Instant) -> bool {
        if !Self::enabled(cfg) {
            return false;
        }
        let prefs = &cfg.companion_preferences;
        let id = &cfg.bubble_ai.personas.active;
        let h = self.recent.get(id);
        let interval = prefs.interval(id);
        let skips = h
            .filter(|v| prefs.adaptive && within(v.dismissed, now, 1800.max(interval * 2)))
            .map_or(0, |v| v.skips);
        let global = prefs.global_interval_secs();
        within(self.last_ambient, now, global)
            || h.is_some_and(|v| within(v.last_ambient, now, interval * (1 << skips)))
            || (care(event) && h.is_some_and(|v| within(v.care, now, 1800)))
    }

    pub fn shown(&mut self, cfg: &Island, event: Option<&BubbleIntent>, now: Instant) {
        self.feedback_target = None;
        if !Self::enabled(cfg) {
            return;
        }
        if let Some(event) = event {
            let id = &cfg.bubble_ai.personas.active;
            self.last_ambient = Some(now);
            let h = self.recent.entry(id.clone()).or_default();
            h.last_ambient = Some(now);
            if care(event) {
                h.care = Some(now);
            }
            if cfg.companion_preferences.adaptive {
                self.feedback_target = Some(id.clone());
            }
        }
    }

    pub fn dismiss(&mut self, now: Instant) {
        if let Some(id) = self.feedback_target.take() {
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

fn care(event: &BubbleIntent) -> bool {
    matches!(
        event,
        BubbleIntent::FocusStreak | BubbleIntent::TimeLateNight | BubbleIntent::TimeOffWork
    )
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
}
