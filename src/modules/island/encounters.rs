//! 只消费灵动岛已有的胜出事件。时间窗口使用单调时钟，不保存输入内容。
use super::companionship::{Companion, Mood};
use lumi_core::{
    bonds::{self, Action, Bond, TouchKind},
    config::Island,
    expressions::Expression as Face,
};
use lumi_island::BubbleIntent as Event;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, mpsc},
    time::{Instant, SystemTime},
};

/// 传递给奇遇与共同经历规划的上下文，全部复用已有本地状态，不新增采样。
#[derive(Clone, Copy, Default)]
pub(super) struct StoryContext {
    pub minute: u16,
    pub day: u32,
    pub away_secs: Option<u32>,
    pub resumed_from_sleep: bool,
    pub preferred_touch: Option<TouchKind>,
}

#[derive(Default)]
pub(super) struct Story {
    previous: Option<Face>,
    owner: String,
    revision: u32,
    prefs: (bool, bool, bool),
    seen: HashMap<&'static str, Instant>,
    cooldown: [Option<Instant>; 16],
    /// 5 项共同经历的自然重现冷却，避免同一段回忆反复刷屏。
    recall_cooldown: [Option<Instant>; 5],
    /// 互动方式偏好呼应冷却（至少间隔 10 分钟）。
    pref_cooldown: Option<Instant>,
    /// 跨多日久别重逢当日仅触发一次。
    long_reunion_day: u32,
    last_touch: Option<Mood>,
    bond: Arc<Mutex<Bond>>,
    writer: Option<mpsc::SyncSender<Action>>,
    turn: u32,
}

#[derive(Default)]
pub(super) struct Beat {
    pub face: Option<Face>,
    pub line: Option<&'static str>,
    pub resting_quietly: bool,
    code: usize,
    recall: Option<usize>,
    used_pref: bool,
    used_long_reunion: bool,
    mood: Mood,
}
impl Story {
    /// 网络再次中断时，之前的恢复已经失效，即使断网提示被勿扰挡住也不能再邀功。
    pub fn disconnected(&mut self) {
        self.seen.remove("fixed");
    }

    /// 读取已加密持久化的关心退避等级（仅在开启共同经历时生效）。
    pub fn care_backoff(&self, idx: usize) -> u8 {
        if !self.prefs.2 || idx >= 3 {
            return 0;
        }
        self.bond.lock().map_or(0, |b| b.care_backoff[idx])
    }

    /// 持久化关心忽略退避等级到共同经历档案（受 `bonds` 开关约束，清空即重置）。
    pub fn persist_care_backoff(&mut self, idx: usize, level: u8) {
        if !self.prefs.2 || idx >= 3 {
            return;
        }
        let clamped = level.min(4);
        if let Ok(mut b) = self.bond.lock() {
            if b.care_backoff[idx] == clamped {
                return;
            }
            b.care_backoff[idx] = clamped;
        }
        self.submit(Action::SetCareBackoff(idx, clamped, SystemTime::now()));
    }

    pub fn configure(&mut self, cfg: &Island) {
        let p = &cfg.companion_preferences;
        let id = &cfg.bubble_ai.personas.active;
        let prefs = (p.lively, p.encounters, p.bonds);
        if &self.owner != id || self.prefs != prefs || self.revision != p.bond_revision {
            *self = Self {
                owner: id.clone(),
                revision: p.bond_revision,
                prefs,
                ..Default::default()
            };
        }
    }
    fn submit(&mut self, action: Action) {
        if self.writer.is_none() {
            let (tx, rx) = mpsc::sync_channel(16);
            let owner = self.owner.clone();
            let cache = self.bond.clone();
            if std::thread::Builder::new()
                .name("lumi-bonds".into())
                .spawn(move || {
                    for op in rx {
                        match bonds::update(&owner, op) {
                            Ok(b) => *cache.lock().unwrap() = b,
                            Err(e) => {
                                lumi_core::diag_log::log_event("bonds", &format!("update_failed: {e}"));
                                eprintln!("共同经历读写失败：{e}");
                            }
                        }
                    }
                })
                .is_err()
            {
                return;
            }
            self.writer = Some(tx);
        }
        if let Some(tx) = &self.writer
            && tx.try_send(action).is_err()
        {
            lumi_core::diag_log::log_event("bonds", "writer_queue_full_or_closed");
        }
    }
    pub(super) fn style(cfg: &Island) -> u8 {
        let p = &cfg.companion_preferences;
        let preset = p
            .temperaments
            .get(&cfg.bubble_ai.personas.active)
            .copied()
            .unwrap_or(0);
        match preset {
            1..=5 => preset,
            _ => cfg.bubble_ai.personas.current().map_or(3, |a| {
                match (a.expression, a.initiative, a.speech) {
                    (0..=35, _, _) => 4,
                    (_, 0..=30, _) => 2,
                    (75.., 75.., _) => 5,
                    (_, _, 65..) => 3,
                    _ => 1,
                }
            }),
        }
    }

    /// 沿用既有空闲节奏和持续时间，不新增轮询。休息优先，不抢占工作或系统提示。
    #[cfg(test)]
    pub fn idle(&mut self, cfg: &Island, original: Face, now: Instant) -> Face {
        self.idle_with_busy(cfg, original, false, now)
    }

    /// 连续忙碌时保持安静克制，避免活泼表情分散注意力。
    pub fn idle_with_busy(
        &mut self,
        cfg: &Island,
        original: Face,
        busy: bool,
        now: Instant,
    ) -> Face {
        use Face::*;
        if !Companion::enabled(cfg)
            || !cfg.companion_preferences.lively
            || !matches!(
                original,
                Daydream | Peek | Stretch | Chill | Watching | Slacking | Happy
            )
            || cfg
                .bubble_ai
                .personas
                .current()
                .is_some_and(|p| p.expression < 30)
        {
            return original;
        }
        self.configure(cfg);
        if self
            .seen
            .get("tired")
            .is_some_and(|t| now.saturating_duration_since(*t).as_secs() < 90)
        {
            return Sleepy;
        }
        if busy {
            return Chill;
        }
        let choices = match Self::style(cfg) {
            1 => [Chill, Watching, Happy],
            2 => [Peek, Shy, Daydream],
            3 => [Stretch, Rock, Happy],
            4 => [Watching, Thinking, Chill],
            _ => [Wink, Peek, Smug],
        };
        let mut n = (std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos()
            % 3) as usize;
        if self.previous == Some(choices[n]) {
            n = (n + 1) % 3;
        }
        self.previous = Some(choices[n]);
        choices[n]
    }

    #[cfg(test)]
    pub fn plan(&mut self, cfg: &Island, e: &Event, mood: Mood, minute: u16, now: Instant) -> Beat {
        self.plan_with_context(
            cfg,
            e,
            mood,
            StoryContext {
                minute,
                ..Default::default()
            },
            now,
        )
    }

    pub fn plan_with_context(
        &mut self,
        cfg: &Island,
        e: &Event,
        mood: Mood,
        ctx: StoryContext,
        now: Instant,
    ) -> Beat {
        if !Companion::enabled(cfg) {
            return Beat::default();
        }
        self.configure(cfg);
        let (live, events, save) = self.prefs;
        if save && self.writer.is_none() {
            self.submit(Action::Read);
        }
        let bond = self.bond.lock().unwrap().clone();
        let style = Self::style(cfg);
        // 不同人格拥有独立的亲近成长曲线；关闭共同经历时保持初识阶段。
        let level = if save {
            bond.level_for_style(style)
        } else {
            0
        };
        let preferred_touch = save
            .then(|| bond.preferred_touch())
            .flatten()
            .or(ctx.preferred_touch);
        let can_recall = |idx: usize| -> bool {
            save && idx < 5
                && bond.first[idx] > 0
                && self.recall_cooldown[idx]
                    .is_none_or(|t| now.saturating_duration_since(t).as_secs() >= 1800)
        };
        let recent = |key: &str, sec: u64| {
            self.seen
                .get(key)
                .is_some_and(|t| now.saturating_duration_since(*t).as_secs() < sec)
        };
        use Event::*;
        use Face::*;
        let mut beat = Beat {
            mood,
            ..Default::default()
        };
        if (live || events) && matches!(e, Petting | Hold) && mood == Mood::Resting {
            // 已经累了就不再抢着庆祝。第一次解释，连续触摸只保留困倦表情。
            beat.face = Some(Sleepy);
            beat.resting_quietly = self.last_touch == Some(mood) && recent("tired", 90);
            return beat;
        }
        let welcome = [Happy, Peek, Stretch, Watching, Wink][style as usize - 1];
        // 不靠台词区分初次、亲近和兴奋。熟悉度只改变开场，不跳过后续反应。
        let excited = [Love, Shy, Rock, Happy, Proud][style as usize - 1];
        let away_days = if save && ctx.day > 0 {
            bond.days_since_last(ctx.day)
        } else {
            0
        };
        if live {
            beat.face = match e {
                LockScreenReunion => {
                    if ctx.resumed_from_sleep || ctx.away_secs.is_some_and(|s| s >= 7200) || away_days >= 3 {
                        Some([Love, Shy, Happy, Happy, Wink][style as usize - 1])
                    } else if ctx.away_secs.is_some_and(|s| s >= 900) {
                        Some([Happy, Peek, Stretch, Chill, Smug][style as usize - 1])
                    } else {
                        Some(welcome)
                    }
                }
                FullscreenReturn => Some(welcome),
                Petting | Hold => Some(match mood {
                    Mood::Resting => Sleepy,
                    Mood::Excited => excited,
                    Mood::Warm => [Shy, Happy, Happy, Chill, Wink][style as usize - 1],
                    Mood::Neutral if style == 5 && self.turn.is_multiple_of(2) => Peek,
                    Mood::Neutral if level >= 2 => {
                        [Wink, Love, Love, Watching, Smug][style as usize - 1]
                    }
                    Mood::Neutral => [Happy, Peek, Stretch, Watching, Smug][style as usize - 1],
                }),
                FocusStreak => Some(if level >= 1 || style == 4 {
                    Working
                } else {
                    Thinking
                }),
                TimeLateNight => Some(Yawn),
                TimeNoon => Some(Daydream),
                TimeMorning => Some(Stretch),
                TimeOffWork => Some(Done),
                RapidWindowSwitch => Some(Watching),
                _ => None,
            };

            // 1. 跨多日久别重逢（需开启共同经历且距上次互动 >= 3 天，当日仅触发一次）
            if away_days >= 3
                && self.long_reunion_day != ctx.day
                && matches!(e, LockScreenReunion | Petting | Hold | TimeMorning)
            {
                beat.line = reunion_line(3, style);
                beat.used_long_reunion = true;
            }
            // 2. 当日锁屏/休眠重逢按离开时长分级响应
            else if matches!(e, LockScreenReunion) {
                if ctx.resumed_from_sleep || ctx.away_secs.is_some_and(|s| s >= 7200) {
                    beat.line = reunion_line(2, style);
                } else if ctx.away_secs.is_some_and(|s| s >= 900) {
                    beat.line = reunion_line(1, style);
                } else if ctx.away_secs.is_some_and(|s| s > 0) {
                    beat.line = reunion_line(0, style);
                } else if can_recall(0) && level >= 2 {
                    beat.line = recall_line(0, style);
                    beat.recall = Some(0);
                } else if level >= 1 {
                    beat.line = stage_reunion_line(style);
                }
            }
            // 3. 共同经历在收工与专注情境下自然重现
            else if matches!(e, TimeOffWork) && level >= 3 && can_recall(4) {
                beat.line = recall_line(4, style);
                beat.recall = Some(4);
            } else if matches!(e, FocusStreak) && level >= 2 && can_recall(1) {
                beat.line = recall_line(1, style);
                beat.recall = Some(1);
            }
            // 4. 记住用户喜欢的互动方式：在普通互动且冷却满足时自然呼应
            else if matches!(e, Petting | Hold)
                && matches!(mood, Mood::Neutral | Mood::Warm)
                && self
                    .pref_cooldown
                    .is_none_or(|t| now.saturating_duration_since(t).as_secs() >= 600)
            {
                let current_touch = if matches!(e, Petting) {
                    TouchKind::Petting
                } else {
                    TouchKind::Hold
                };
                if preferred_touch == Some(current_touch) {
                    beat.line = preferred_touch_line(current_touch, style);
                    beat.used_pref = true;
                } else if level >= 2 && can_recall(0) {
                    beat.line = recall_line(0, style);
                    beat.recall = Some(0);
                }
            }
        }
        if !events {
            return beat;
        }
        let minute = ctx.minute;
        let (code, face, line, recall_idx) = match e {
            NetworkRestored if recent("offline", 86400) => {
                let recall = can_recall(2).then_some(2);
                let text = if recall.is_some() {
                    recall_line(2, style).unwrap_or("这次也一起等到啦")
                } else if save && bond.first[2] > 0 {
                    "这次也一起等到啦"
                } else {
                    "接好啦，刚才我也在等"
                };
                (1, Smug, text, recall)
            }
            Petting if recent("fixed", 30) => {
                let recall = can_recall(3).then_some(3);
                let text = if recall.is_some() {
                    recall_line(3, style).unwrap_or("修好啦，夸奖收到")
                } else {
                    "修好啦，夸奖收到"
                };
                (2, Love, text, recall)
            }
            Petting if recent("dizzy", 60) => (8, Chill, "扶稳了，谢谢你", None),
            Petting if recent("returned", 180) => (6, Happy, "刚醒就等到你啦", None),
            Petting if recent("tired", 600) && !recent("tired", 90) => {
                (3, Stretch, "刚才睡了个好觉", None)
            }
            Petting if mood == Mood::Excited && self.last_touch != Some(mood) => {
                let face = if live {
                    excited
                } else if style == 2 {
                    Shy
                } else {
                    Love
                };
                (4, face, "再摸一下就要冒泡啦", None)
            }
            Hold if recent("excited", 20) => (5, Chill, "好，安静陪你一会儿", None),
            DragWallHit => (7, Shocked, "咦，这里有面墙", None),
            HighLoadCool if recent("hot", 3600) => (9, Chill, "总算凉快了", None),
            FocusStreak if recent("switch", 7200) => (10, Working, "找到要忙的事啦", None),
            FocusStreak if !(360..1380).contains(&minute) => (11, Yawn, "我轻点，陪你忙完", None),
            TimeOffWork if recent("focus", 14400) => {
                let recall = can_recall(4).then_some(4);
                let text = if recall.is_some() {
                    recall_line(4, style).unwrap_or("老规矩，一起收工")
                } else if save && bond.first[4] > 0 {
                    "老规矩，一起收工"
                } else {
                    "今天这段一起收工"
                };
                (12, Offwork, text, recall)
            }
            TimeMonday if minute < 720 => (13, Stretch, "伸个懒腰，周一加油", None),
            Hold if recent("full", 180) => (14, Peek, "回来啦，我在呢", None),
            VolumeMuted if recent("loud", 120) => (15, Chill, "嘘，切换轻声模式", None),
            _ => return beat,
        };
        if self.cooldown[code].is_none_or(|t| now.saturating_duration_since(t).as_secs() >= 60) {
            beat.code = code;
            beat.face = Some(face);
            beat.recall = recall_idx;
            beat.used_pref = false;
            beat.line = Some(if recall_idx.is_some() {
                line
            } else if live {
                touch_line(code, style).unwrap_or(line)
            } else {
                line
            });
        }
        beat
    }

    /// 仅在表情被机器人接受或气泡确实发出后推进，不能在候选阶段解锁。
    pub fn shown(&mut self, e: &Event, b: &Beat, day: u32, now: Instant) {
        use Event::*;
        self.turn = self.turn.wrapping_add(1);
        if let Some(idx) = b.recall
            && idx < self.recall_cooldown.len()
        {
            self.recall_cooldown[idx] = Some(now);
        }
        if b.used_pref {
            self.pref_cooldown = Some(now);
        }
        if b.used_long_reunion && day > 0 {
            self.long_reunion_day = day;
        }
        // 一次互动只接最近一件事。系统插播不打断连续摸头，也不让旧话题排队补说。
        let touch = matches!(e, Petting | Hold);
        let reunion = matches!(e, LockScreenReunion | FullscreenReturn);
        if touch || reunion || matches!(e, DragDizzy) || b.code == 1 {
            for key in ["fixed", "dizzy", "returned", "full", "excited"] {
                self.seen.remove(key);
            }
        }
        if touch || reunion {
            self.last_touch = touch.then_some(b.mood);
            self.seen.remove("tired");
        }
        match e {
            NetworkOffline => self.disconnected(),
            NetworkRestored => {
                self.seen.remove("offline");
            }
            _ => {}
        }
        let mut mark = |key| {
            self.seen.insert(key, now);
        };
        match e {
            NetworkOffline => mark("offline"),
            HighLoadHot | HighLoadWarm => mark("hot"),
            VolumeLoud => mark("loud"),
            RapidWindowSwitch => mark("switch"),
            FocusStreak => mark("focus"),
            FullscreenReturn => mark("full"),
            LockScreenReunion => mark("returned"),
            DragDizzy => mark("dizzy"),
            Petting | Hold if b.mood == Mood::Resting => mark("tired"),
            Petting if b.mood == Mood::Excited => mark("excited"),
            _ => {}
        }
        if b.code != 0 {
            self.cooldown[b.code] = Some(now);
            match b.code {
                1 => {
                    self.seen.insert("fixed", now);
                }
                9 => {
                    self.seen.remove("hot");
                }
                10 => {
                    self.seen.remove("switch");
                }
                12 => {
                    self.seen.remove("focus");
                }
                15 => {
                    self.seen.remove("loud");
                }
                _ => {}
            }
        }
        if self.prefs.2 {
            let at = SystemTime::now();
            if matches!(e, Petting | Hold) {
                let touch_kind = if matches!(e, Petting) {
                    TouchKind::Petting
                } else {
                    TouchKind::Hold
                };
                self.submit(Action::RecordTouch(day, touch_kind, at));
            }
            let kind = match (e, b.code) {
                (_, 1) => Some(2),
                (_, 2) => Some(3),
                (_, 12) => Some(4),
                (Petting | Hold, _) => Some(0),
                (FocusStreak, _) => Some(1),
                _ => return,
            };
            self.submit(Action::Record(day, kind, at));
        }
    }
}

/// 按离开时长分级的重逢台词（tier: 0=短暂, 1=中等, 2=长久/休眠, 3=跨多日）。
fn reunion_line(tier: usize, style: u8) -> Option<&'static str> {
    let lines = match tier {
        0 => [
            "回来啦，继续陪你",
            "嗯…你回来啦",
            "这么快就回来啦！",
            "继续吧",
            "才刚走一小会呀",
        ],
        1 => [
            "歇了一会儿吧，欢迎回来",
            "等你有一小会儿了…",
            "等你回来接着玩！",
            "欢迎回来，状态还好吗",
            "我还以为你把我忘了呢",
        ],
        2 => [
            "好久不见，一直在等你呢",
            "终于回来啦…刚才有点想你",
            "睡醒就看到你，太好啦！",
            "很久没动静了，欢迎回来",
            "再不回来我就要睡成小石头啦",
        ],
        3 => [
            "隔了好几天，真高兴又见到你",
            "好几天没见…你还好吗",
            "好久不见！这几天去哪玩啦",
            "隔了几天，欢迎回来",
            "失踪人口回归啦！",
        ],
        _ => return None,
    };
    lines.get(usize::from(style.checked_sub(1)?)).copied()
}

/// 熟悉阶段以上的常规重逢问候（无时长信息时兜底，按五种行为倾向差异化）。
fn stage_reunion_line(style: u8) -> Option<&'static str> {
    let lines = [
        "老地方，给你留着呢",
        "嗯…我一直在这里等你",
        "回来啦，老位置给你占着呢！",
        "位置留着，欢迎回来",
        "老地方见，就知道你会回来",
    ];
    lines.get(usize::from(style.checked_sub(1)?)).copied()
}

/// 记住用户喜欢的互动方式时的自然呼应（五种行为倾向差异化）。
fn preferred_touch_line(touch: TouchKind, style: u8) -> Option<&'static str> {
    let lines = match touch {
        TouchKind::Petting => [
            "就知道你喜欢这样摸摸我",
            "被你摸头…已经习惯了呢",
            "嘿嘿，最喜欢你摸头啦！",
            "嗯，还是习惯你这样拍拍",
            "乖乖把头凑过来给你摸",
        ],
        TouchKind::Hold => [
            "嗯，我也喜欢这样静静待着",
            "不用说话…这样靠着就很好",
            "按住不放，我也陪你充电！",
            "这样安静待一会儿挺好",
            "好啦，今天也陪你发会儿呆",
        ],
    };
    lines.get(usize::from(style.checked_sub(1)?)).copied()
}

/// 5 项共同经历在对应情境下的自然重现（idx 对应 bonds::TITLES 0..5）。
fn recall_line(idx: usize, style: u8) -> Option<&'static str> {
    let lines = match idx {
        // 0: 第一次打招呼
        0 => [
            "从第一次打招呼到现在，已经陪你不少天啦",
            "不知不觉…和你待了这么久呢",
            "从第一次见面到现在，我们越来越熟啦！",
            "不知不觉也相处了不少天",
            "老熟人啦，还记得第一次戳我吗",
        ],
        // 1: 第一次一起专注
        1 => [
            "又到我们一起安静忙活的时候啦",
            "我会放轻声音，像以前那样陪你忙",
            "专注模式启动，老搭档继续加油！",
            "我懂，像以前一样安静陪你忙",
            "嘘，我知道现在不能打扰你",
        ],
        // 2: 第一次等到网络恢复
        2 => [
            "这次也像上次一样，一起等到网回来啦",
            "又一起熬过断网了呢…",
            "老传统啦，一起等到信号满格！",
            "这次也顺利连上了",
            "断网老搭档，又一起等回来了",
        ],
        // 3: 第一次收到夸奖
        3 => [
            "上次被你夸也是修好网的时候呢",
            "又被夸了…记得第一次也是这样",
            "夸奖收集加一，像第一次那样开心！",
            "嗯，记着上次的夸奖呢",
            "嘿嘿，修网领奖已经是保留节目啦",
        ],
        // 4: 第一次一起收工
        4 => [
            "老搭档，今天也像以前一样一起收工吧",
            "辛苦啦…今天也能一起收工真好",
            "收工打卡！今天也顺利通关啦！",
            "老规矩，一起收工休息吧",
            "收工时间到，不许再偷偷加班啦",
        ],
        _ => return None,
    };
    lines.get(usize::from(style.checked_sub(1)?)).copied()
}

/// 同一段经历沿用用户选择的行为倾向。仅作为候选，仍由文案引擎处理自定义台词、禁语和冷却。
fn touch_line(code: usize, style: u8) -> Option<&'static str> {
    // 与行为倾向编号一致，依次为温柔、害羞、活泼、克制、调皮。
    let lines = match code {
        2 => [
            "嗯，一起等到啦",
            "是在夸我吗…",
            "连上啦，击掌！",
            "嗯，连上了",
            "等网也有奖励呀",
        ],
        3 => [
            "睡醒啦，谢谢你等我",
            "我刚才没打呼吧…",
            "睡饱啦，又有劲了！",
            "休息好了",
            "再赖一秒就起",
        ],
        4 => [
            "再靠近一点吧",
            "脸好像有点烫…",
            "开心得要冒泡啦",
            "嗯，很舒服",
            "再摸一下，算你赢",
        ],
        5 => [
            "好，就这样陪你一会儿",
            "那就…再待一会儿",
            "好，陪你安静一会儿",
            "嗯，我在",
            "好啦，不闹了",
        ],
        6 => [
            "回来就好",
            "嗯…你回来啦",
            "等到你啦！",
            "欢迎回来",
            "刚醒就被你发现了",
        ],
        8 => [
            "谢谢，慢慢站稳了",
            "刚才有点晕…",
            "站稳啦，多亏你！",
            "好多了",
            "地板终于不转了",
        ],
        _ => return None,
    };
    lines.get(usize::from(style.checked_sub(1)?)).copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use Event::*;
    use std::time::Duration;
    fn config() -> Island {
        let mut c = Island {
            enabled: true,
            robot_companionship: true,
            ..Default::default()
        };
        c.companion_preferences.enabled = true;
        c.companion_preferences.encounters = true;
        c.companion_preferences.lively = true;
        c
    }
    #[test]
    fn all_encounters_need_the_right_sequence_and_cool_down() {
        use Mood::*;
        let cfg = config();
        let t = Instant::now();
        for (n, (first, initial, event, mood, delay)) in [
            (NetworkOffline, Neutral, NetworkRestored, Neutral, 3),
            (NetworkRestored, Neutral, Petting, Warm, 3),
            (Petting, Resting, Petting, Neutral, 95),
            (TimeMorning, Neutral, Petting, Excited, 2),
            (Petting, Excited, Hold, Warm, 2),
            (LockScreenReunion, Neutral, Petting, Warm, 1),
            (TimeMorning, Neutral, DragWallHit, Neutral, 2),
            (DragDizzy, Neutral, Petting, Warm, 3),
            (HighLoadHot, Neutral, HighLoadCool, Neutral, 60),
            (RapidWindowSwitch, Neutral, FocusStreak, Neutral, 600),
            (TimeMorning, Neutral, FocusStreak, Neutral, 1),
            (FocusStreak, Neutral, TimeOffWork, Neutral, 300),
            (TimeMorning, Neutral, TimeMonday, Neutral, 1),
            (FullscreenReturn, Neutral, Hold, Warm, 1),
            (VolumeLoud, Neutral, VolumeMuted, Neutral, 1),
        ]
        .into_iter()
        .enumerate()
        {
            let mut s = Story::default();
            let minute = if n == 10 { 0 } else { 500 };
            if n == 1 {
                s.configure(&cfg);
                s.seen.insert("offline", t);
            }
            let a = s.plan(&cfg, &first, initial, minute, t);
            s.shown(&first, &a, 20261219, t);
            let next = t + Duration::from_secs(delay);
            let b = s.plan(&cfg, &event, mood, minute, next);
            assert_eq!(b.code, n + 1, "{event:?}");
            s.shown(&event, &b, 20261219, next);
            assert_eq!(s.plan(&cfg, &event, mood, minute, next).code, 0);
        }
    }
    #[test]
    fn default_timelines_connect_recovery_to_a_real_pet_without_bubbles() {
        use super::super::{
            petting_and_hold::RobotTouch,
            timeline_registry::{TimelineContext, TimelineRegistry},
        };
        let mut registry = TimelineRegistry::build_default();
        let mut touch = RobotTouch::default();
        let mut companion = Companion::default();
        let mut cfg = config();
        cfg.robot_bubbles = false;
        let start = Instant::now();
        let mut story = vec![];
        for i in 0..=8 {
            let now = start + Duration::from_millis(i * 500);
            if i >= 5 {
                for j in 0..=5 {
                    let x = (((i * 5 + j) % 10) as i32 - 5).abs() * 5;
                    touch.track(Some((x, 0)), now - Duration::from_millis((5 - j) * 100));
                }
            }
            let ctx = TimelineContext {
                network_online: i >= 4,
                robot_petted: touch.take_gestures(now).1,
                weekday: 3,
                local_minute: 860,
                ..Default::default()
            };
            let (_, reaction) = registry.tick(500, &ctx);
            if let Some(event @ (NetworkOffline | NetworkRestored | Petting)) =
                reaction.and_then(|r| r.bubble).and_then(|b| b.0)
            {
                let mood = companion.observe(&cfg, &event, now);
                let beat = companion
                    .story
                    .plan(&cfg, &event, mood, ctx.local_minute, now);
                companion.story.shown(&event, &beat, 20261220, now);
                story.push((event, beat.code));
            }
        }
        assert_eq!(
            story,
            [(NetworkOffline, 0), (NetworkRestored, 1), (Petting, 2)]
        );
    }

    #[test]
    fn interrupted_stories_do_not_queue_old_replies() {
        let cfg = config();
        let mut s = Story::default();
        let start = Instant::now();
        let mut display = |event, seconds| {
            let at = start + Duration::from_secs(seconds);
            let b = s.plan(&cfg, &event, Mood::Neutral, 500, at);
            s.shown(&event, &b, 20261220, at);
            b.code
        };
        display(NetworkOffline, 0);
        assert_eq!(display(NetworkRestored, 3), 1);
        display(NetworkOffline, 5);
        assert_eq!(display(Petting, 7), 0);
        assert_eq!(display(NetworkRestored, 10), 0);
        assert_eq!(display(NetworkRestored, 80), 0);
        display(LockScreenReunion, 100);
        display(DragDizzy, 105);
        assert_eq!(display(Petting, 110), 8);
        assert_eq!(display(Petting, 120), 0);
    }

    #[test]
    fn rest_overrides_celebration_then_recovers_once() {
        let cfg = config();
        let mut s = Story::default();
        let start = Instant::now();
        let mut display = |event, mood, seconds| {
            let at = start + Duration::from_secs(seconds);
            let b = s.plan(&cfg, &event, mood, 500, at);
            s.shown(&event, &b, 20261220, at);
            b
        };
        assert_eq!(display(Petting, Mood::Excited, 0).code, 4);
        let tired = display(Hold, Mood::Resting, 2);
        assert_eq!(tired.face, Some(Face::Sleepy));
        assert_eq!(tired.code, 0);
        assert!(!tired.resting_quietly);
        display(VolumeLoud, Mood::Neutral, 3);
        assert!(display(Petting, Mood::Resting, 4).resting_quietly);
        assert_eq!(display(Petting, Mood::Neutral, 94).code, 3);
        assert_eq!(display(Petting, Mood::Warm, 100).code, 0);
    }

    #[test]
    fn each_temperament_has_four_distinct_touch_stages_without_text() {
        let mut cfg = config();
        cfg.robot_bubbles = false;
        let now = Instant::now();
        for encounters in [true, false] {
            cfg.companion_preferences.encounters = encounters;
            for style in 1..=5 {
                cfg.companion_preferences
                    .temperaments
                    .insert(cfg.bubble_ai.personas.active.clone(), style);
                let mut s = Story::default();
                let mut faces = Vec::new();
                for mood in [Mood::Neutral, Mood::Warm, Mood::Excited, Mood::Resting] {
                    let b = s.plan(&cfg, &Petting, mood, 500, now);
                    let face = b.face.unwrap();
                    assert!(!faces.contains(&face), "{style} {mood:?}");
                    faces.push(face);
                    s.shown(&Petting, &b, 20261220, now);
                }
                assert_eq!(faces.last(), Some(&Face::Sleepy));
            }
        }
    }

    #[test]
    fn temperament_changes_the_reply_only_when_lively_is_enabled() {
        let mut cfg = config();
        let t = Instant::now();
        let mut replies = std::collections::HashSet::new();
        for n in 1..=5 {
            cfg.companion_preferences
                .temperaments
                .insert(cfg.bubble_ai.personas.active.clone(), n);
            let b = Story::default().plan(&cfg, &Petting, Mood::Excited, 500, t);
            assert!(replies.insert(b.line.unwrap()));
        }
        cfg.companion_preferences.lively = false;
        let b = Story::default().plan(&cfg, &Petting, Mood::Excited, 500, t);
        assert_eq!(b.line, Some("再摸一下就要冒泡啦"));
    }

    #[test]
    fn no_credit_for_lost_event_expiry_or_persona_change() {
        let mut cfg = config();
        let mut s = Story::default();
        let t = Instant::now();
        let a = s.plan(&cfg, &NetworkOffline, Mood::Neutral, 500, t);
        assert_eq!(
            s.plan(&cfg, &NetworkRestored, Mood::Neutral, 500, t).code,
            0
        );
        s.shown(&NetworkOffline, &a, 20261219, t);
        let b = s.plan(&cfg, &NetworkRestored, Mood::Neutral, 500, t);
        s.shown(&NetworkRestored, &b, 20261219, t);
        assert_eq!(
            s.plan(&cfg, &Petting, Mood::Warm, 500, t + Duration::from_secs(31))
                .code,
            0
        );
        cfg.bubble_ai.personas.active = "midnight".into();
        assert_eq!(s.plan(&cfg, &Petting, Mood::Warm, 500, t).code, 0);
        let mut faces = vec![];
        for n in 1..=5 {
            cfg.companion_preferences
                .temperaments
                .insert("midnight".into(), n);
            let face = s
                .plan(&cfg, &LockScreenReunion, Mood::Neutral, 500, t)
                .face
                .unwrap();
            assert!(!faces.contains(&face));
            faces.push(face);
        }
    }

    #[test]
    fn reunion_scales_with_away_duration_and_multi_day_gap_fires_once() {
        let mut cfg = config();
        cfg.companion_preferences.bonds = true;
        cfg.companion_preferences
            .temperaments
            .insert(cfg.bubble_ai.personas.active.clone(), 1);
        let mut s = Story::default();
        s.configure(&cfg);
        let t = Instant::now();

        let short = s.plan_with_context(
            &cfg,
            &LockScreenReunion,
            Mood::Neutral,
            StoryContext {
                minute: 600,
                day: 20261220,
                away_secs: Some(300),
                ..Default::default()
            },
            t,
        );
        let medium = s.plan_with_context(
            &cfg,
            &LockScreenReunion,
            Mood::Neutral,
            StoryContext {
                minute: 600,
                day: 20261220,
                away_secs: Some(1800),
                ..Default::default()
            },
            t,
        );
        let long = s.plan_with_context(
            &cfg,
            &LockScreenReunion,
            Mood::Neutral,
            StoryContext {
                minute: 600,
                day: 20261220,
                away_secs: Some(9000),
                ..Default::default()
            },
            t,
        );
        assert_ne!(short.line, medium.line);
        assert_ne!(medium.line, long.line);
        assert_eq!(long.face, Some(Face::Love));

        // 注入 5 天前的共同经历，验证跨多日重逢当日仅触发一次
        {
            let mut b = s.bond.lock().unwrap();
            *b = serde_json::from_str(
                r#"{"days":10,"last":20261215,"first":[20261201,20261202,20261203,0,0]}"#,
            )
            .unwrap();
        }
        let multi = s.plan_with_context(
            &cfg,
            &LockScreenReunion,
            Mood::Neutral,
            StoryContext {
                minute: 600,
                day: 20261220,
                away_secs: Some(300),
                ..Default::default()
            },
            t,
        );
        assert!(multi.used_long_reunion);
        assert_ne!(multi.line, short.line);
        s.shown(&LockScreenReunion, &multi, 20261220, t);
        let second = s.plan_with_context(
            &cfg,
            &LockScreenReunion,
            Mood::Neutral,
            StoryContext {
                minute: 620,
                day: 20261220,
                away_secs: Some(300),
                ..Default::default()
            },
            t + Duration::from_secs(120),
        );
        assert!(!second.used_long_reunion);
        assert_eq!(second.line, short.line);
    }

    #[test]
    fn shared_memories_recall_with_cooldown_and_respect_bonds_switch() {
        let mut cfg = config();
        cfg.companion_preferences.bonds = true;
        cfg.companion_preferences
            .temperaments
            .insert(cfg.bubble_ai.personas.active.clone(), 3);
        let mut s = Story::default();
        s.configure(&cfg);
        {
            let mut b = s.bond.lock().unwrap();
            *b = serde_json::from_str(
                r#"{"days":15,"last":20261220,"first":[20261201,20261202,20261203,20261204,20261205],"pet_count":6,"hold_count":1}"#,
            )
            .unwrap();
        }
        let t = Instant::now();
        let ctx = StoryContext {
            minute: 600,
            day: 20261220,
            ..Default::default()
        };
        // 共同经历在专注情境自然重现
        let focus = s.plan_with_context(&cfg, &FocusStreak, Mood::Neutral, ctx, t);
        assert_eq!(focus.recall, Some(1));
        assert!(focus.line.is_some());
        s.shown(&FocusStreak, &focus, 20261220, t);
        // 冷却内不重复念叨同一回忆
        let focus_again =
            s.plan_with_context(&cfg, &FocusStreak, Mood::Neutral, ctx, t + Duration::from_secs(60));
        assert_eq!(focus_again.recall, None);

        // 偏好互动方式（摸头）自然呼应
        let pet = s.plan_with_context(&cfg, &Petting, Mood::Warm, ctx, t + Duration::from_secs(120));
        assert!(pet.used_pref);
        assert!(pet.line.is_some());

        // 关闭共同经历开关后，不再重现任何共同经历
        cfg.companion_preferences.bonds = false;
        let off = s.plan_with_context(
            &cfg,
            &TimeOffWork,
            Mood::Neutral,
            ctx,
            t + Duration::from_secs(3600),
        );
        assert_eq!(off.recall, None);
    }

    #[test]
    fn idle_stays_calm_when_user_is_busy() {
        let cfg = config();
        let mut s = Story::default();
        let t = Instant::now();
        assert_eq!(s.idle_with_busy(&cfg, Face::Daydream, true, t), Face::Chill);
    }
}
