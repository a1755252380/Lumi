use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use lumi_core::config::{ProactivityLevel, RobotCompanionStyle};
use serde::Deserialize;

use crate::BubbleTone;

/// L1 去重历史容量（最近 16 条已展示气泡不重复抽选）。
const RECENT_CAPACITY: usize = 16;
/// 气泡文案字符长度上限（L1 / L2 统一质检门槛）。
pub const MAX_BUBBLE_CHARS: usize = 22;

/// 统一气泡语义意图：供事件线与系统模块声明“想说什么”，由 [`BubbleCopyEngine`] 负责生成最终自然短句。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BubbleIntent {
    TimeMorning,
    TimeNoon,
    TimeEvening,
    TimeLateNight,
    TimeMonday,
    TimeOffWork,
    FocusStreak,
    FullscreenReturn,
    Hold,
    Screenshot,
    Petting,
    ClipboardCopy,
    ClipboardBurst,
    NetworkOffline,
    NetworkRestored,
    HighLoadWarm,
    HighLoadHot,
    HighLoadCool,
    VolumeMuted,
    VolumeLoud,
    NotifyGentle,
    NotifyFlood,
    BackspaceRage,
    CapsLockShout,
    DragWallHit,
    DragDizzy,
    LockScreenReunion,
    RapidWindowSwitch,
    WindowShakeDizzy,
    RobotTease,
    IdleWake,
    TypingFinish,
    VideoSlacking,
    IdleDaydream,
    SceneSwitch,
    MeetingEnd,
    MusicComment,
    /// 自定义意图或原始文案（兼容后续新事件线与声明式 JSON 自由扩展）。
    Custom {
        domain: String,
        fallback: String,
    },
}

impl BubbleIntent {
    /// 返回用于 L1 JSON 词库查找的精确事件 key（与 `docs/features/BUBBLE_COPY_SPEC.md` 规范一致）。
    pub fn event_key(&self) -> &str {
        match self {
            Self::TimeMorning => "time_greeting",
            Self::TimeNoon | Self::TimeEvening => "time_meal",
            Self::TimeLateNight => "time_late_night",
            Self::TimeMonday => "time_monday",
            Self::TimeOffWork => "time_off_work",
            Self::FocusStreak => "work_fatigue",
            Self::FullscreenReturn => "fullscreen_return",
            Self::Hold => "long_press_hold",
            Self::Screenshot => "sys_screenshot",
            Self::Petting => "pet_head",
            Self::ClipboardCopy => "clipboard_copy",
            Self::ClipboardBurst => "clipboard_burst",
            Self::NetworkOffline => "network_offline",
            Self::NetworkRestored => "network_online",
            Self::HighLoadWarm => "cpu_warm",
            Self::HighLoadHot => "cpu_high",
            Self::HighLoadCool => "cpu_cool",
            Self::VolumeMuted => "volume_mute",
            Self::VolumeLoud => "volume_loud",
            Self::NotifyGentle => "notify_arrive",
            Self::NotifyFlood => "notify_flood",
            Self::BackspaceRage => "backspace_rage",
            Self::CapsLockShout => "caps_lock_shout",
            Self::DragWallHit => "island_drag_hit",
            Self::DragDizzy => "island_drag_dizzy",
            Self::LockScreenReunion => "lock_screen_reunion",
            Self::RapidWindowSwitch => "rapid_window_switch",
            Self::WindowShakeDizzy => "window_shake_dizzy",
            Self::RobotTease => "robot_tease",
            Self::IdleWake => "idle_wake",
            Self::TypingFinish => "typing_finish",
            Self::VideoSlacking => "video_slacking",
            Self::IdleDaydream => "idle_daydream",
            Self::SceneSwitch => "scene_switch",
            Self::MeetingEnd => "meeting_end",
            Self::MusicComment => "music_comment",
            Self::Custom { domain, .. } => domain.as_str(),
        }
    }

    /// 返回用于 L2 分桶缓存与统计的规范事件域名称。
    pub fn domain(&self) -> &str {
        match self {
            Self::TimeMorning
            | Self::TimeNoon
            | Self::TimeEvening
            | Self::TimeLateNight
            | Self::TimeMonday
            | Self::TimeOffWork => "time_rituals",
            Self::FocusStreak => "focus_streak",
            Self::FullscreenReturn => "fullscreen_return",
            Self::Hold | Self::Screenshot => self.event_key(),
            Self::Petting => "petting",
            Self::ClipboardCopy | Self::ClipboardBurst => "clipboard",
            Self::NetworkOffline | Self::NetworkRestored => "network",
            Self::HighLoadWarm | Self::HighLoadHot | Self::HighLoadCool => "high_load",
            Self::VolumeMuted | Self::VolumeLoud => "volume",
            Self::NotifyGentle | Self::NotifyFlood => "notify",
            Self::BackspaceRage => "backspace_rage",
            Self::CapsLockShout => "caps_lock_shout",
            Self::DragWallHit | Self::DragDizzy => "drag_physics",
            Self::LockScreenReunion => "lock_screen_reunion",
            Self::RapidWindowSwitch => "rapid_window_switch",
            Self::WindowShakeDizzy => "window_shake_dizzy",
            Self::RobotTease => "robot_tease",
            Self::IdleWake => "idle_wake",
            Self::TypingFinish => "typing_finish",
            Self::VideoSlacking => "video_slacking",
            Self::IdleDaydream => "idle_daydream",
            Self::SceneSwitch => "scene_switch",
            Self::MeetingEnd => "meeting_end",
            Self::MusicComment => "music_comment",
            Self::Custom { domain, .. } => domain.as_str(),
        }
    }

    /// 重点高价值气泡（双模式融入陪伴聊天时直接入对话流，其余碎碎念仅底栏引用）。
    pub fn is_high_value(&self) -> bool {
        matches!(
            self,
            Self::TimeMorning
                | Self::TimeOffWork
                | Self::TimeLateNight
                | Self::FocusStreak
                | Self::LockScreenReunion
                | Self::SceneSwitch
                | Self::MeetingEnd
                | Self::VideoSlacking
        )
    }

    /// 纯系统微提示（自动过滤，不融入陪伴聊天，避免刷屏）。
    pub fn is_system_noise(&self) -> bool {
        matches!(
            self,
            Self::ClipboardCopy
                | Self::Screenshot
                | Self::VolumeMuted
                | Self::VolumeLoud
                | Self::NetworkOffline
                | Self::NetworkRestored
                | Self::HighLoadWarm
                | Self::HighLoadHot
                | Self::HighLoadCool
                | Self::CapsLockShout
        ) || matches!(self, Self::Custom { domain, .. } if domain.starts_with("sys_"))
    }

    /// 将现有事件线 `source_id` 与原始短语映射为结构化 [`BubbleIntent`]，
    /// 使现役事件线零改动即可接入 L1 动态模板与冷却去重。
    pub fn from_timeline_source(source_id: &str, raw_text: &str) -> Self {
        let id = source_id.trim();
        let text = raw_text.trim();
        match id {
            "time_rituals" => {
                if text.contains("熬夜") || text.contains("咖啡") || text.contains("夜") {
                    Self::TimeLateNight
                } else if text.contains("干饭") || text.contains("午") {
                    Self::TimeNoon
                } else if text.contains("晚饭") {
                    Self::TimeEvening
                } else if text.contains("周一") {
                    Self::TimeMonday
                } else if text.contains("下班") {
                    Self::TimeOffWork
                } else {
                    Self::TimeMorning
                }
            }
            "fullscreen_return" => Self::FullscreenReturn,
            "petting_and_hold" => Self::Petting,
            "clipboard_reaction" => {
                if text.contains("连") || text.contains("狂") || text.contains("停不下") {
                    Self::ClipboardBurst
                } else {
                    Self::ClipboardCopy
                }
            }
            "network_state" => {
                if text.contains("断网") || text.contains("掉线") {
                    Self::NetworkOffline
                } else {
                    Self::NetworkRestored
                }
            }
            "high_load_cheer" => {
                if text.contains("凉") || text.contains("终于") {
                    Self::HighLoadCool
                } else if text.contains("烫") {
                    Self::HighLoadHot
                } else {
                    Self::HighLoadWarm
                }
            }
            "volume_extreme" => {
                if text.contains("嘘") || text.contains("静音") {
                    Self::VolumeMuted
                } else {
                    Self::VolumeLoud
                }
            }
            "notify_reaction" => {
                if text.contains("好多") || text.contains("刷屏") || text.contains("忙") {
                    Self::NotifyFlood
                } else {
                    Self::NotifyGentle
                }
            }
            "backspace_rage" => Self::BackspaceRage,
            "caps_lock_shout" => Self::CapsLockShout,
            "island_drag_physics" => {
                if text.contains("晕") {
                    Self::DragDizzy
                } else {
                    Self::DragWallHit
                }
            }
            "lock_screen_reunion" => Self::LockScreenReunion,
            "rapid_window_switch" => Self::RapidWindowSwitch,
            "window_shake_dizzy" => Self::WindowShakeDizzy,
            _ => Self::Custom {
                domain: if id.is_empty() {
                    "custom".to_owned()
                } else {
                    id.to_owned()
                },
                fallback: text.to_owned(),
            },
        }
    }
}

/// L1 动态语法槽位所需的上下文环境变量快照。
#[derive(Debug, Clone)]
pub struct BubbleSlots {
    pub style: RobotCompanionStyle,
    /// 当天分钟数（`0..=1439`），自动推导 `{period}` 时段词。
    pub local_minute: u16,
    pub streak_min: Option<u32>,
    pub cpu_pct: Option<u8>,
    pub fullscreen_min: Option<u32>,
    pub detail: Option<String>,
}

impl Default for BubbleSlots {
    fn default() -> Self {
        Self {
            style: RobotCompanionStyle::Balanced,
            local_minute: 10 * 60,
            streak_min: None,
            cpu_pct: None,
            fullscreen_min: None,
            detail: None,
        }
    }
}

impl BubbleSlots {
    pub fn period_label(&self) -> &'static str {
        match self.local_minute / 60 {
            5..=8 => "清晨",
            9..=11 => "上午",
            12..=13 => "中午",
            14..=17 => "下午",
            18..=21 => "傍晚",
            22..=23 => "深夜",
            _ => "凌晨",
        }
    }
}

/// 预留给 L2 AI 后台异步进货池的只读消费接口（Phase 3 接入，当前 L1 默认传 `None`）。
pub trait BubblePoolSource {
    fn pop(&mut self, domain: &str, style: RobotCompanionStyle) -> Option<String>;
}

/// 外置 JSON 词库 Schema（`v1.0` / `v1.1`，详见 `docs/features/BUBBLE_COPY_SPEC.md`）。
#[derive(Debug, Clone, Deserialize)]
pub struct BubbleCopyPack {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub shared_slots: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub events: HashMap<String, BubbleEventPack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BubbleEventPack {
    #[serde(default)]
    pub tone: Option<String>,
    #[serde(default = "default_speak_prob")]
    pub speak_prob: f32,
    #[serde(default)]
    pub cooldown_sec: u64,
    #[serde(default)]
    pub local_slots: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub rules: Vec<BubbleRulePack>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BubbleRulePack {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub styles: Vec<String>,
    #[serde(default = "default_rule_weight")]
    pub weight: u32,
    #[serde(default)]
    pub when: Option<BubbleWhenPack>,
    pub pattern: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BubbleWhenPack {
    #[serde(default)]
    pub hours: Vec<u8>,
    #[serde(default)]
    pub min_streak_min: Option<u32>,
    #[serde(default)]
    pub min_fullscreen_min: Option<u32>,
    #[serde(default)]
    pub min_cpu_pct: Option<u8>,
}

fn default_speak_prob() -> f32 {
    1.0
}

fn default_rule_weight() -> u32 {
    10
}

/// L1 动态气泡语言引擎：支持加载外置 JSON 词库 + 内置兜底模板、上下文槽位替换、性格权重与 LRU 冷却去重。
pub struct BubbleCopyEngine {
    recent: VecDeque<String>,
    seed: u64,
    pack: Option<BubbleCopyPack>,
    last_ambient: Option<Instant>,
    min_ambient_secs: u64,
    proactivity: ProactivityLevel,
    event_cooldowns: HashMap<String, Instant>,
}

impl Default for BubbleCopyEngine {
    fn default() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x51a7_2026_beef_cafe);
        let mut engine = Self::with_seed(nanos | 1);
        // 优先加载数据目录中的热覆盖词库 `bubble_copy_l1.json`，其次兼容工作目录与 `assets/bubble_copy_l1.json`。
        let data_pack = lumi_core::config::AppConfig::data_dir().join("bubble_copy_l1.json");
        if !engine.load_from_path(&data_pack)
            && !engine.load_from_path(Path::new("config/bubble_copy_l1.json"))
            && !engine.load_from_path(Path::new("assets/bubble_copy_l1.json"))
        {
            let _ = engine.load_pack_json(include_str!("../../../../assets/bubble_copy_l1.json"));
        }
        engine
    }
}

impl BubbleCopyEngine {
    pub fn with_seed(seed: u64) -> Self {
        Self {
            recent: VecDeque::with_capacity(RECENT_CAPACITY),
            seed: seed | 1,
            pack: None,
            last_ambient: None,
            min_ambient_secs: 15,
            proactivity: ProactivityLevel::Balanced,
            event_cooldowns: HashMap::new(),
        }
    }

    /// 同步全局主动气泡最短间隔（最低 5 秒），避免底层 60s 硬冷却架空用户拖动条设置。
    pub fn set_min_ambient_interval(&mut self, secs: u64) {
        self.min_ambient_secs = secs.max(5);
    }

    /// 同步主动打扰程度档位（统一调节单事件冷却与概率倍率，静默档阻断主动气泡）。
    pub fn set_proactivity(&mut self, level: ProactivityLevel) {
        self.proactivity = level;
    }

    /// 从 JSON 字符串加载 L1 词库包（供单元测试、热重载与 `import_bubble_copy.bat` 配合使用）。
    pub fn load_pack_json(&mut self, json: &str) -> Result<(), serde_json::Error> {
        let trimmed = json.trim_start_matches('\u{feff}');
        let pack: BubbleCopyPack = serde_json::from_str(trimmed)?;
        self.pack = Some(pack);
        self.event_cooldowns.clear();
        Ok(())
    }

    /// 尝试从磁盘路径加载 L1 JSON 词库；文件不存在或格式非法时静默回退内置模板。
    pub fn load_from_path(&mut self, path: &Path) -> bool {
        let Ok(content) = std::fs::read_to_string(path) else {
            return false;
        };
        self.load_pack_json(&content).is_ok()
    }

    /// 若已加载外置词库且对应事件配置了 `tone`，返回其语义色调。
    pub fn pack_tone_for(&self, intent: &BubbleIntent) -> Option<BubbleTone> {
        self.pack
            .as_ref()?
            .events
            .get(intent.event_key())?
            .tone
            .as_deref()
            .and_then(BubbleTone::parse)
    }

    /// 依次尝试 L2 缓存池 -> L1 外置 JSON 词库 -> L1 内置槽位模板 -> 兜底文案，并记录至 LRU 冷却去重队列。
    pub fn resolve(
        &mut self,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        pool: Option<&mut dyn BubblePoolSource>,
    ) -> Option<String> {
        self.decide(intent, slots, pool, None, false)
    }

    /// 所有来源共用门控。静默不得通过原台词、缓存或实时模型绕过。
    pub fn decide(
        &mut self,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        pool: Option<&mut dyn BubblePoolSource>,
        persona: Option<&lumi_core::persona::Persona>,
        ambient: bool,
    ) -> Option<String> {
        self.decide_with_mood(intent, slots, pool, persona, ambient, None)
    }

    /// 情绪候选仍须经过概率、冷却、禁词和去重，用户指定台词优先。
    pub fn decide_with_mood(
        &mut self,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        pool: Option<&mut dyn BubblePoolSource>,
        persona: Option<&lumi_core::persona::Persona>,
        ambient: bool,
        mood_line: Option<&str>,
    ) -> Option<String> {
        if ambient && !self.proactivity.allow_ambient() {
            return None;
        }
        if ambient
            && self
                .last_ambient
                .is_some_and(|t| t.elapsed().as_secs() < self.min_ambient_secs)
        {
            return None;
        }
        let key = intent.event_key();
        let rule = persona.and_then(|p| p.events.get(key));
        let event = self.pack.as_ref().and_then(|p| p.events.get(key));
        let raw_cooldown = rule
            .and_then(|r| r.cooldown)
            .map(u64::from)
            .unwrap_or_else(|| event.map_or(0, |e| e.cooldown_sec));
        let cooldown = if ambient && rule.and_then(|r| r.cooldown).is_none() {
            ((raw_cooldown as f32) * self.proactivity.cooldown_scale()).round() as u64
        } else {
            raw_cooldown
        };
        let scale = persona.map_or(1.0, |p| {
            if ambient {
                p.initiative as f32 / 65.0
            } else {
                p.speech as f32 / 70.0
            }
        });
        let proactivity_prob = if ambient { self.proactivity.prob_scale() } else { 1.0 };
        let chance = rule
            .and_then(|r| r.probability)
            .map_or_else(
                || event.map_or(1.0, |e| e.speak_prob) * scale * proactivity_prob,
                |v| v as f32 / 100.0,
            )
            .clamp(0., 1.);
        if self
            .event_cooldowns
            .get(key)
            .is_some_and(|t| t.elapsed().as_secs() < cooldown)
            || chance < 1. && (self.next_rand() % 10000) as f32 >= chance * 10000.
        {
            return None;
        }
        let local = self.resolve_from_pack(intent, slots);
        let lines = rule.map(|r| r.lines.as_slice()).unwrap_or_default();
        let custom = if lines.is_empty() {
            None
        } else {
            let idx = self.next_rand() as usize % lines.len();
            (0..lines.len())
                .map(|i| &lines[(i + idx) % lines.len()])
                .find(|s| !self.is_recent(s))
                .or_else(|| lines.get(idx))
                .and_then(|l| sanitize_bubble_copy(l))
        };
        if custom.is_none() && local == Some(None) {
            return None;
        }
        let mut text = custom
            .or_else(|| mood_line.filter(|s| !self.is_recent(s) && persona.is_none_or(|p| p.allows(s))).map(str::to_owned))
            .or_else(|| {
                pool.and_then(|p| p.pop(key, slots.style))
                    .and_then(|s| sanitize_bubble_copy(&s))
                    .filter(|t| !self.is_recent(t) && persona.is_none_or(|p| p.allows(t)))
            })
            .or_else(|| local.flatten())
            .or_else(|| self.fallback(intent, slots))?;
        if let Some(p) = persona {
            if lines.is_empty() && !p.catchphrase.is_empty() && self.next_rand().is_multiple_of(5) {
                text =
                    sanitize_bubble_copy(&format!("{}，{}", p.catchphrase, text)).unwrap_or(text);
            }
            if !p.address.is_empty() && matches!(key, "time_greeting" | "lock_screen_reunion") {
                text = sanitize_bubble_copy(&format!("{}，{}", p.address, text)).unwrap_or(text);
            }
            if self.next_rand() % 100 >= p.emoji as u64 {
                text.retain(
                    |c| !matches!(c as u32,0x1f000..=0x1faff|0x2600..=0x27ff|0xfe0f|0x200d),
                );
            }
            if !p.allows(&text) {
                return None;
            }
        }
        let out = sanitize_bubble_copy(&text)?;
        let now = Instant::now();
        self.event_cooldowns.insert(key.into(), now);
        if ambient {
            self.last_ambient = Some(now);
        }
        self.remember(&out);
        Some(out)
    }
    fn fallback(&mut self, intent: &BubbleIntent, slots: &BubbleSlots) -> Option<String> {
        if let BubbleIntent::Custom { fallback, .. } = intent {
            let clean = sanitize_bubble_copy(fallback)?;

            return Some(clean);
        }

        let templates = templates_for(intent, slots.style);
        if templates.is_empty() {
            return None;
        }

        // 优先随机抽选不在最近 LRU 冷却窗口内的渲染结果；最多尝试 8 次。
        let mut chosen = None;
        let len = templates.len();
        let start = (self.next_rand() as usize) % len;
        for offset in 0..len.min(8) {
            let tpl = templates[(start + offset) % len];
            let rendered = self.render_template(tpl, slots);
            if let Some(clean) = sanitize_bubble_copy(&rendered) {
                if !self.is_recent(&clean) {
                    chosen = Some(clean);
                    break;
                }
                if chosen.is_none() {
                    chosen = Some(clean);
                }
            }
        }

        let result = chosen?;

        Some(result)
    }

    /// 尝试从外置 JSON 词库命中规则：
    /// - `None`：外置词库未覆盖该事件，交由内置模板兜底；
    /// - `Some(None)`：命中事件但被 `speak_prob` / `cooldown_sec` / `when` 门控抑制（本次静默）；
    /// - `Some(Some(text))`：命中并生成有效文案。
    fn resolve_from_pack(
        &mut self,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
    ) -> Option<Option<String>> {
        let key = intent.event_key().to_owned();
        let event = self.pack.as_ref()?.events.get(&key)?.clone();
        let shared = self.pack.as_ref()?.shared_slots.clone();

        let style_key = match slots.style {
            RobotCompanionStyle::Quiet => "quiet",
            RobotCompanionStyle::Balanced => "balanced",
            RobotCompanionStyle::Playful => "playful",
        };
        let hour = (slots.local_minute / 60) as u8;
        let matching: Vec<&BubbleRulePack> = event
            .rules
            .iter()
            .filter(|rule| {
                (rule.styles.is_empty()
                    || rule
                        .styles
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(style_key)))
                    && rule.when.as_ref().is_none_or(|w| {
                        (w.hours.is_empty() || w.hours.contains(&hour))
                            && w.min_streak_min
                                .is_none_or(|m| slots.streak_min.unwrap_or(0) >= m)
                            && w.min_fullscreen_min
                                .is_none_or(|m| slots.fullscreen_min.unwrap_or(0) >= m)
                            && w.min_cpu_pct
                                .is_none_or(|m| slots.cpu_pct.unwrap_or(0) >= m)
                    })
            })
            .collect();

        if matching.is_empty() {
            return Some(None);
        }

        let total_weight: u32 = matching.iter().map(|r| r.weight.max(1)).sum();
        let mut chosen = None;
        for _ in 0..8 {
            let mut pick_w = (self.next_rand() as u32) % total_weight.max(1);
            let mut selected = matching[0];
            for rule in &matching {
                let w = rule.weight.max(1);
                if pick_w < w {
                    selected = rule;
                    break;
                }
                pick_w -= w;
            }
            let rendered =
                self.render_pack_pattern(&selected.pattern, &event.local_slots, &shared, slots);
            if let Some(clean) = sanitize_bubble_copy(&rendered) {
                if !self.is_recent(&clean) {
                    chosen = Some(clean);
                    break;
                }
                if chosen.is_none() {
                    chosen = Some(clean);
                }
            }
        }

        Some(chosen)
    }

    fn render_pack_pattern(
        &mut self,
        pattern: &str,
        local_slots: &HashMap<String, Vec<String>>,
        shared_slots: &HashMap<String, Vec<String>>,
        slots: &BubbleSlots,
    ) -> String {
        let mut out = String::with_capacity(pattern.len() + 16);
        let mut rest = pattern;
        while let Some(open) = rest.find('[') {
            out.push_str(&rest[..open]);
            let after = &rest[open + 1..];
            if let Some(close) = after.find(']') {
                let name = &after[..close];
                if let Some(list) = local_slots.get(name).or_else(|| shared_slots.get(name))
                    && !list.is_empty()
                {
                    let idx = (self.next_rand() as usize) % list.len();
                    out.push_str(&list[idx]);
                }
                rest = &after[close + 1..];
            } else {
                out.push('[');
                rest = after;
            }
        }
        out.push_str(rest);
        self.render_template(&out, slots)
    }

    fn render_template(&mut self, template: &str, slots: &BubbleSlots) -> String {
        let mut out = template.to_owned();
        if out.contains("{soft_tail}") {
            let pick = self.pick(soft_tails(slots.style));
            out = out.replace("{soft_tail}", pick);
        }
        if out.contains("{care_action}") {
            let pick = self.pick(CARE_ACTIONS);
            out = out.replace("{care_action}", pick);
        }
        if out.contains("{greet_morning}") {
            let pick = self.pick(GREET_MORNING);
            out = out.replace("{greet_morning}", pick);
        }
        if out.contains("{greet_noon}") {
            let pick = self.pick(GREET_NOON);
            out = out.replace("{greet_noon}", pick);
        }
        if out.contains("{greet_evening}") {
            let pick = self.pick(GREET_EVENING);
            out = out.replace("{greet_evening}", pick);
        }
        if out.contains("{greet_late}") {
            let pick = self.pick(GREET_LATE);
            out = out.replace("{greet_late}", pick);
        }
        if out.contains("{period}") {
            out = out.replace("{period}", slots.period_label());
        }
        if out.contains("{streak_min}") {
            let mins = slots.streak_min.unwrap_or(45).max(1);
            out = out.replace("{streak_min}", &mins.to_string());
        }
        if out.contains("{cpu_pct}") {
            let pct = slots.cpu_pct.unwrap_or(85);
            out = out.replace("{cpu_pct}", &pct.to_string());
        }
        if out.contains("{fullscreen_min}") {
            let mins = slots.fullscreen_min.unwrap_or(10).max(1);
            out = out.replace("{fullscreen_min}", &mins.to_string());
        }
        if out.contains("{detail}") {
            let d = slots.detail.as_deref().unwrap_or("");
            out = out.replace("{detail}", d);
        }
        out
    }

    fn pick<'a>(&mut self, items: &'a [&'a str]) -> &'a str {
        if items.is_empty() {
            return "";
        }
        let idx = (self.next_rand() as usize) % items.len();
        items[idx]
    }

    fn next_rand(&mut self) -> u64 {
        let mut x = self.seed;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.seed = x;
        x
    }

    fn is_recent(&self, text: &str) -> bool {
        self.recent.iter().any(|item| item == text)
    }

    fn remember(&mut self, text: &str) {
        if self.recent.len() >= RECENT_CAPACITY {
            self.recent.pop_front();
        }
        self.recent.push_back(text.to_owned());
    }
}

/// 统一文案质检清洗器（同时服务 L1 输出与后续 L2 / L3 入池质检）。
pub fn sanitize_bubble_copy(raw: &str) -> Option<String> {
    let cleaned = raw
        .replace(['\r', '\n'], " ")
        .trim()
        .trim_matches(|c| matches!(c, '"' | '\'' | '“' | '”' | '「' | '」' | '•' | '-'))
        .trim()
        .to_owned();
    if cleaned.is_empty() {
        return None;
    }
    if cleaned.chars().count() > MAX_BUBBLE_CHARS {
        return None;
    }
    if cleaned.contains("主人") || cleaned.contains("作为AI") || cleaned.contains("作为 AI") {
        return None;
    }
    Some(cleaned)
}

const CARE_ACTIONS: &[&str] = &[
    "喝口温水",
    "眨眨眼",
    "伸个懒腰",
    "活动下脖子",
    "看看远处",
    "深呼吸一下",
];

const GREET_MORNING: &[&str] = &["早安", "早呀", "新的一天", "上午好"];
const GREET_NOON: &[&str] = &["中午好", "干饭时间", "午休一下"];
const GREET_EVENING: &[&str] = &["辛苦啦", "傍晚好", "准备收工"];
const GREET_LATE: &[&str] = &["夜深了", "还没睡呀", "熬夜选手"];

fn soft_tails(style: RobotCompanionStyle) -> &'static [&'static str] {
    match style {
        RobotCompanionStyle::Quiet => &["", "。"],
        RobotCompanionStyle::Balanced => &["~", "哦", "", "呀"],
        RobotCompanionStyle::Playful => &["~", "呀!", "诶~", "✨"],
    }
}

fn templates_for(intent: &BubbleIntent, style: RobotCompanionStyle) -> &'static [&'static str] {
    let playful = style == RobotCompanionStyle::Playful;
    match intent {
        BubbleIntent::TimeMorning => {
            if playful {
                &[
                    "{greet_morning}{soft_tail}",
                    "{greet_morning}，今天也要发光✨",
                    "{period}好，先{care_action}{soft_tail}",
                ]
            } else {
                &[
                    "{greet_morning}{soft_tail}",
                    "{period}好，记得{care_action}",
                    "新的一天开始啦",
                ]
            }
        }
        BubbleIntent::TimeNoon => {
            if playful {
                &[
                    "{greet_noon}! 吃点好的{soft_tail}",
                    "干饭人集合啦✨",
                    "中午啦，去补充能量吧",
                ]
            } else {
                &[
                    "{greet_noon}，记得按时吃饭",
                    "午间休息一下吧",
                    "该吃午饭啦{soft_tail}",
                ]
            }
        }
        BubbleIntent::TimeEvening => {
            if playful {
                &[
                    "{greet_evening}，今晚吃什么{soft_tail}",
                    "该吃晚饭啦✨",
                    "傍晚风很舒服，{care_action}",
                ]
            } else {
                &[
                    "{greet_evening}，记得吃晚饭",
                    "该吃晚饭啦{soft_tail}",
                    "忙完这阵休息下吧",
                ]
            }
        }
        BubbleIntent::TimeLateNight => {
            if playful {
                &[
                    "{greet_late}，快去睡觉啦!",
                    "熬夜加杯温水，早点歇着{soft_tail}",
                    "月亮都困了，你也歇会儿吧",
                ]
            } else {
                &[
                    "{greet_late}，早点休息哦",
                    "熬夜记得{care_action}",
                    "已经很晚啦，注意休息",
                ]
            }
        }
        BubbleIntent::TimeMonday => &[
            "周一加油，慢慢找回节奏{soft_tail}",
            "周一好困…先{care_action}",
            "新一周开始啦{soft_tail}",
        ],
        BubbleIntent::TimeOffWork => &[
            "快下班啦! 今天辛苦了",
            "准备收工，给自己点个赞✨",
            "下班倒计时开始{soft_tail}",
        ],
        BubbleIntent::FocusStreak => &[
            "专注 {streak_min} 分钟啦，{care_action}",
            "连续忙了 {streak_min} 分钟，歇会儿",
            "效率很高哦，顺便{care_action}",
        ],
        BubbleIntent::FullscreenReturn => {
            if playful {
                &[
                    "欢迎回来{soft_tail}",
                    "刚沉浸了 {fullscreen_min} 分钟呢!",
                    "回来啦，刚刚一切安好✨",
                    "终于出来透口气啦{soft_tail}",
                ]
            } else {
                &[
                    "欢迎回来{soft_tail}",
                    "回来啦，记得{care_action}",
                    "刚刚一切正常",
                ]
            }
        }
        BubbleIntent::Hold => &["放我下来呀"],
        BubbleIntent::Screenshot => &["抓拍成功"],
        BubbleIntent::Petting => {
            if playful {
                &[
                    "痒痒的{soft_tail}",
                    "在呢在呢✨",
                    "再摸要开心得冒星星啦",
                    "收到贴贴{soft_tail}",
                ]
            } else {
                &["在呢{soft_tail}", "随时待命", "收到啦"]
            }
        }
        BubbleIntent::ClipboardCopy => &[
            "收到，记在小本本里{soft_tail}",
            "已存好啦",
            "复制成功{soft_tail}",
        ],
        BubbleIntent::ClipboardBurst => {
            &["复制狂魔上线{soft_tail}", "手速好快呀!", "搬运工模式启动✨"]
        }
        BubbleIntent::NetworkOffline => {
            &["哎呀断网了!", "网络信号溜走了…", "暂时离线，检查下网络吧"]
        }
        BubbleIntent::NetworkRestored => &["网络满血复活{soft_tail}", "重新连上啦✨", "信号回来咯"],
        BubbleIntent::HighLoadWarm => &[
            "有点忙 ({cpu_pct}%)，加油撑住…",
            "CPU 在全力奔跑中 ({cpu_pct}%)",
            "负载偏高，稳住稳住",
        ],
        BubbleIntent::HighLoadHot => &[
            "好烫好烫 ({cpu_pct}%)!",
            "风扇起飞啦 ({cpu_pct}%)!",
            "满载冲刺中，注意散热哦",
        ],
        BubbleIntent::HighLoadCool => &[
            "终于凉快下来了{soft_tail}",
            "CPU 降回舒适区啦",
            "喘口气，顺滑回来咯",
        ],
        BubbleIntent::VolumeMuted => &["嘘——进入静音模式", "世界安静下来了", "已静音{soft_tail}"],
        BubbleIntent::VolumeLoud => &[
            "音量好大，保护耳朵哦",
            "声音有点震耳啦!",
            "注意护耳，稍微调低点吧",
        ],
        BubbleIntent::NotifyGentle => &[
            "有新消息敲门啦{soft_tail}",
            "叮咚，收到一条新消息",
            "有消息找你哦",
        ],
        BubbleIntent::NotifyFlood => &[
            "消息好多，别慌慢慢看",
            "叮咚个不停呀!",
            "消息刷屏啦，先处理要紧的",
        ],
        BubbleIntent::BackspaceRage => &[
            "删得好用力，深呼吸{soft_tail}",
            "推倒重来会更顺手哦",
            "别急，灵感马上就来",
        ],
        BubbleIntent::CapsLockShout => &["大写锁定开着呢!", "注意 CapsLock 亮着哦"],
        BubbleIntent::DragWallHit => &["哎呦撞到边啦!", "轻点放，撞墙咯{soft_tail}"],
        BubbleIntent::DragDizzy => &["转晕了转晕了~", "天旋地转啦…"],
        BubbleIntent::LockScreenReunion => &[
            "好久不见，欢迎回来{soft_tail}",
            "终于等到你啦✨",
            "{period}好，随时待命",
        ],
        BubbleIntent::RapidWindowSwitch => &["切窗好快，眼睛跟不上啦", "多线程切换大师{soft_tail}"],
        BubbleIntent::WindowShakeDizzy => &["别晃啦，天旋地转了~", "头好晕呀…"],
        BubbleIntent::RobotTease => {
            if playful {
                &[
                    "晃来晃去干嘛呀，头晕啦~",
                    "别拿鼠标逗我玩啦✨",
                    "眼睛跟不上你啦{soft_tail}",
                ]
            } else {
                &["别老晃鼠标逗我啦", "头有点晕咯{soft_tail}"]
            }
        }
        BubbleIntent::IdleWake => &[
            "回来啦，刚刚在偷看你呢{soft_tail}",
            "欢迎回桌，继续加油呀✨",
            "刚打了个盹，你回来咯",
        ],
        BubbleIntent::TypingFinish => &[
            "一口气敲了这么久，晃晃手腕呀",
            "这段写顺了吧，歇口气{soft_tail}",
            "打字好认真，给你点个赞✨",
        ],
        BubbleIntent::VideoSlacking => &[
            "抓到一只悄悄看视频的你{soft_tail}",
            "摸会儿鱼也没关系啦✨",
            "工作间隙充会儿电吧",
        ],
        BubbleIntent::IdleDaydream => &[
            "刚才在岛里发了会儿呆，忙啥呢~",
            "悄悄看你一眼，一切都顺吗✨",
            "{period}过得怎么样呀{soft_tail}",
            "我一直都在旁边陪着你呢",
        ],
        BubbleIntent::SceneSwitch => &[
            "切换节奏啦，{detail}",
            "换个窗口透透气也好呀{soft_tail}",
            "忙完一阵换换脑子吧✨",
        ],
        BubbleIntent::MeetingEnd => &[
            "麦克风关啦，会议终于结束咯✨",
            "开完会缓口气吧，{care_action}",
            "辛苦啦，刚刚开会没累着吧",
        ],
        BubbleIntent::MusicComment => &[
            "在听《{detail}》呀，挺有感觉✨",
            "切到《{detail}》啦，节奏不错",
            "陪你一起听《{detail}》{soft_tail}",
        ],
        BubbleIntent::Custom { .. } => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_length_matches_import_samples() {
        let samples: HashMap<String, String> =
            serde_json::from_str(include_str!("../tests/fixtures/bubble_copy_lengths.json"))
                .unwrap();
        for (id, text) in samples {
            assert_eq!(
                sanitize_bubble_copy(&text).is_some(),
                id.starts_with("accept_"),
                "{id}"
            );
        }
    }

    struct MockPool(Option<String>);
    impl BubblePoolSource for MockPool {
        fn pop(&mut self, _domain: &str, _style: RobotCompanionStyle) -> Option<String> {
            self.0.take()
        }
    }

    #[test]
    fn l1_fills_context_slots_and_avoids_immediate_repeats() {
        let mut engine = BubbleCopyEngine::with_seed(42);
        let slots = BubbleSlots {
            style: RobotCompanionStyle::Playful,
            local_minute: 23 * 60 + 30,
            streak_min: Some(60),
            cpu_pct: Some(92),
            fullscreen_min: Some(15),
            detail: None,
        };
        let first = engine
            .resolve(&BubbleIntent::FocusStreak, &slots, None)
            .expect("should resolve");
        assert!(first.contains("60"));
        assert!(first.chars().count() <= MAX_BUBBLE_CHARS);

        let second = engine
            .resolve(&BubbleIntent::FocusStreak, &slots, None)
            .expect("should resolve second");
        assert_ne!(first, second, "LRU cooldown should avoid immediate repeat");
    }

    #[test]
    fn l2_pool_takes_precedence_and_sanitizes_bad_copy() {
        let mut engine = BubbleCopyEngine::with_seed(7);
        let slots = BubbleSlots::default();

        // 合格 L2 进货文案优先消费
        let mut good_pool = MockPool(Some("「今晚风很轻，喝口水吧」".into()));
        let out = engine
            .resolve(&BubbleIntent::TimeLateNight, &slots, Some(&mut good_pool))
            .unwrap();
        assert_eq!(out, "今晚风很轻，喝口水吧");

        // 不合格（含“主人”或超长）L2 文案被质检丢弃，自动无缝降级 L1
        let mut bad_pool = MockPool(Some(
            "主人您好，作为AI助手我建议您现在立刻去休息一下".into(),
        ));
        let fallback = engine
            .resolve(&BubbleIntent::TimeLateNight, &slots, Some(&mut bad_pool))
            .unwrap();
        assert!(!fallback.contains("主人"));
        assert!(fallback.chars().count() <= MAX_BUBBLE_CHARS);
    }

    #[test]
    fn json_pack_parses_local_and_shared_slots_and_styles() {
        let json = r#"{
            "version": "1.1",
            "shared_slots": { "tail": ["~"] },
            "events": {
                "work_fatigue": {
                    "tone": "info",
                    "speak_prob": 1.0,
                    "cooldown_sec": 0,
                    "local_slots": { "lead": ["专注"] },
                    "rules": [
                        {
                            "id": "r1",
                            "styles": ["playful"],
                            "weight": 10,
                            "when": { "min_streak_min": 20 },
                            "pattern": "[lead]{streak_min}分钟啦[tail]"
                        }
                    ]
                }
            }
        }"#;
        let mut engine = BubbleCopyEngine::with_seed(9);
        engine.load_pack_json(json).expect("valid pack");
        let slots = BubbleSlots {
            style: RobotCompanionStyle::Playful,
            streak_min: Some(45),
            ..Default::default()
        };
        assert_eq!(
            engine.pack_tone_for(&BubbleIntent::FocusStreak),
            Some(BubbleTone::Info)
        );
        assert_eq!(
            engine
                .resolve(&BubbleIntent::FocusStreak, &slots, None)
                .as_deref(),
            Some("专注45分钟啦~")
        );
    }

    #[test]
    fn persona_gate_before_pool_and_cooldown() {
        let mut engine = BubbleCopyEngine::with_seed(2);
        engine
            .load_pack_json(include_str!("../../../../assets/bubble_copy_l1.json"))
            .unwrap();
        for k in lumi_core::persona::EVENTS {
            assert!(engine.pack.as_ref().unwrap().events.contains_key(k));
        }
        let mut p = lumi_core::persona::presets()["lumi"].clone();
        let rule = p.events.entry("long_press_hold".into()).or_default();
        rule.lines.clear();
        rule.probability = Some(0);
        let mut pool = MockPool(Some("松手啦".into()));
        let slots = BubbleSlots::default();
        assert_eq!(
            engine.decide(
                &BubbleIntent::Hold,
                &slots,
                Some(&mut pool),
                Some(&p),
                false
            ),
            None
        );
        assert!(pool.0.is_some());
        p.events.get_mut("long_press_hold").unwrap().probability = Some(100);
        assert!(
            engine
                .decide(
                    &BubbleIntent::Hold,
                    &slots,
                    Some(&mut pool),
                    Some(&p),
                    false
                )
                .is_some()
        );
        pool.0 = Some("第二条".into());
        assert!(
            engine
                .decide(
                    &BubbleIntent::Hold,
                    &slots,
                    Some(&mut pool),
                    Some(&p),
                    false
                )
                .is_none()
        );
        assert!(pool.0.is_some());
    }
    #[test]
    fn five_offline_voices() {
        let mut texts = std::collections::HashSet::new();
        for preset in lumi_core::persona::presets().values() {
            let mut p = preset.clone();
            p.events.get_mut("pet_head").unwrap().probability = Some(100);
            let mut engine = BubbleCopyEngine::with_seed(1);
            texts.insert(
                engine
                    .decide(
                        &BubbleIntent::Petting,
                        &BubbleSlots::default(),
                        None,
                        Some(&p),
                        false,
                    )
                    .unwrap(),
            );
        }
        assert_eq!(texts.len(), 5);
    }
}
