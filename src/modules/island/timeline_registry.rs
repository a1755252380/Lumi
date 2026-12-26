//! 灵动岛统一表情事件线注册中心（对齐 `docs/features/TIMELINE_SPEC.md`）。
//!
//! 所有遵循 [`IslandTimeline`] 契约的新增/更新事件线模块（含 `.timeline.json` 声明式事件线），
//! 均可由 `build/import_emoji_script.bat` 自动注册到 [`TimelineRegistry::build_default`]，
//! 由 `Scene` 统一喂入 [`TimelineContext`] 并按优先级仲裁，无需每次手动修改 `scene.rs`。

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};

pub(crate) use lumi_core::{config::RobotCompanionStyle, expressions::Expression};
pub(crate) use lumi_island::{Gesture, GestureOverride, ReactionPriority, RobotFx, RobotMood};

/// 侧边窗口靠近方向（用于 `window_avoidance` / `FacingPolicy`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AvoidanceSide {
    #[default]
    None,
    Left,
    Right,
    Both,
}

impl AvoidanceSide {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Left => "left",
            Self::Right => "right",
            Self::Both => "both",
        }
    }
}

/// 通知来源分类（单 tick 脉冲）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NotifyChannel {
    Work,
    Social,
    Other,
}

impl NotifyChannel {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Work => "work",
            Self::Social => "social",
            Self::Other => "other",
        }
    }
}

/// 剪贴板更新类型（单 tick 脉冲）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClipboardKind {
    Image,
    Text,
}

impl ClipboardKind {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Text => "text",
        }
    }
}

/// 音量越限脉冲（单 tick 脉冲）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VolumeEdge {
    Muted,
    TooLoud,
}

impl VolumeEdge {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Muted => "muted",
            Self::TooLoud => "too_loud",
        }
    }
}

/// 表情与动作的左右镜像朝向策略（默认绘制朝向为右，`mirror_x = false`）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FacingPolicy {
    #[default]
    None,
    Left,
    Right,
    TowardObstacle,
    AwayFromObstacle,
    TowardCursor,
}

impl FacingPolicy {
    /// 根据当前上下文解析最终水平镜像标记（文字气泡严禁镜像）。
    pub(crate) fn resolve_mirror_x(self, ctx: &TimelineContext) -> bool {
        match self {
            Self::None | Self::Right => false,
            Self::Left => true,
            Self::TowardObstacle => ctx.avoidance_side == AvoidanceSide::Left,
            Self::AwayFromObstacle => ctx.avoidance_side == AvoidanceSide::Right,
            Self::TowardCursor => ctx.cursor_rel.is_some_and(|(x, _)| x < 0.0),
        }
    }
}

/// 喂给所有已注册事件线的统一只读上下文快照（对齐 `docs/features/TIMELINE_SPEC.md` 第 1 节）。
#[allow(dead_code)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct TimelineContext {
    pub bubbles_enabled: bool,
    // 1.1 已有信号（保持兼容）
    pub companion_style: RobotCompanionStyle,
    pub video_playing: bool,
    pub music_playing: bool,
    pub in_work_hours: bool,
    pub avoidance_near: bool,
    pub avoidance_shifted: bool,
    pub avoidance_covered: bool,
    pub foreground_fullscreen: bool,
    pub foreground_maximized: bool,
    pub auth_status: Option<super::system_auth::SystemAuthStatus>,
    pub camera_on: bool,
    pub mic_on: bool,

    // 1.2 扩展信号 — 全局门控与空间
    pub dnd_enabled: bool,
    pub avoidance_side: AvoidanceSide,
    // 1.2 扩展信号 — 时间与节律
    pub local_minute: u16,
    pub weekday: u8,
    pub idle_secs: u32,
    pub active_streak_secs: u32,
    pub typing_streak_secs: u32,
    // 1.2 扩展信号 — 指针与手势
    pub cursor_rel: Option<(f32, f32)>,
    pub cursor_speed_px_s: f32,
    pub pointer_held_on_robot_ms: u32,
    pub robot_hold_released: bool,
    pub robot_petted: bool,
    pub poke_triggered: bool,
    pub drag_hovering: bool,
    // 1.2 扩展信号 — 媒体与系统状态（持续状态）
    pub audio_energy: f32,
    pub weather_expression: Option<Expression>,
    pub network_online: bool,
    pub cpu_load_pct: u8,
    pub current_expression: Option<Expression>,
    // 1.2 扩展信号 — 系统脉冲（单 tick 有效，读完即清）
    pub notify_channel: Option<NotifyChannel>,
    pub notify_burst_5s: u8,
    pub clipboard_event: Option<ClipboardKind>,
    pub clipboard_text_burst_4s: u8,
    pub volume_edge: Option<VolumeEdge>,
    pub last_fullscreen_secs: Option<u32>,
    // 1.2 扩展信号 — 会话与电源（单 tick 脉冲，本轮 tick 后清零）
    pub last_lock_away_secs: Option<u32>,
    pub session_resumed_from_sleep: bool,
    // 1.2 扩展信号 — 键盘微习惯（滑动窗口 / 持续状态）
    pub backspace_burst_2s: u8,
    pub backspace_hold_ms: u32,
    pub caps_lock_on: bool,
    pub caps_alpha_burst_5s: u8,
    // 1.2 扩展信号 — 窗口与拖岛物理
    pub foreground_switch_burst_3s: u8,
    pub window_shake_active: bool,
    pub island_dragging: bool,
    pub island_drag_vx: f32,
    pub island_drag_reversals_1500ms: u8,
    pub island_drag_wall_hit: bool,
}

impl Default for TimelineContext {
    fn default() -> Self {
        Self {
            bubbles_enabled: false,
            companion_style: RobotCompanionStyle::Playful,
            video_playing: false,
            music_playing: false,
            in_work_hours: false,
            avoidance_near: false,
            avoidance_shifted: false,
            avoidance_covered: false,
            foreground_fullscreen: false,
            foreground_maximized: false,
            auth_status: None,
            camera_on: false,
            mic_on: false,
            dnd_enabled: false,
            avoidance_side: AvoidanceSide::None,
            local_minute: 0,
            weekday: 1,
            idle_secs: 0,
            active_streak_secs: 0,
            typing_streak_secs: 0,
            cursor_rel: None,
            cursor_speed_px_s: 0.0,
            pointer_held_on_robot_ms: 0,
            robot_hold_released: false,
            robot_petted: false,
            poke_triggered: false,
            drag_hovering: false,
            audio_energy: 0.0,
            weather_expression: None,
            network_online: true,
            cpu_load_pct: 0,
            current_expression: None,
            notify_channel: None,
            notify_burst_5s: 0,
            clipboard_event: None,
            clipboard_text_burst_4s: 0,
            volume_edge: None,
            last_fullscreen_secs: None,
            last_lock_away_secs: None,
            session_resumed_from_sleep: false,
            backspace_burst_2s: 0,
            backspace_hold_ms: 0,
            caps_lock_on: false,
            caps_alpha_burst_5s: 0,
            foreground_switch_burst_3s: 0,
            window_shake_active: false,
            island_dragging: false,
            island_drag_vx: 0.0,
            island_drag_reversals_1500ms: 0,
            island_drag_wall_hit: false,
        }
    }
}

/// 统一事件线单次 tick 产出的表情指令（同步承载手势、微特效、左右镜像与轻量气泡）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TimelineDirective {
    pub expression: Expression,
    pub priority: ReactionPriority,
    /// `Some(secs)` 表示临时反应；`None` 表示作为常驻心情持续至条件结束。
    pub duration_secs: Option<f32>,
    /// 手势三态覆写策略（默认 `GestureOverride::Auto`）。
    pub gesture: GestureOverride,
    /// 表情旁轻量微特效；`None` 表示无特效。
    pub fx: Option<RobotFx>,
    /// 朝向/镜像策略；由 `TimelineRegistry` 解析为最终 `mirror_x` 下发给渲染层。
    pub facing: FacingPolicy,
    /// 轻量气泡文案（`Cow<'static, str>` 同时支持零分配静态文案与运行时 JSON 文案）。
    pub bubble: Option<TimelineBubble>,
}

#[allow(dead_code)]
impl TimelineDirective {
    pub(crate) fn mood(expression: Expression, priority: ReactionPriority) -> Self {
        Self {
            expression,
            priority,
            duration_secs: None,
            gesture: GestureOverride::Auto,
            fx: None,
            facing: FacingPolicy::None,
            bubble: None,
        }
    }

    pub(crate) fn reaction(
        expression: Expression,
        duration_secs: f32,
        priority: ReactionPriority,
    ) -> Self {
        Self {
            expression,
            priority,
            duration_secs: Some(duration_secs),
            gesture: GestureOverride::Auto,
            fx: None,
            facing: FacingPolicy::None,
            bubble: None,
        }
    }

    /// 将脚本导入事件线的字符串阶段配置映射为统一 [`TimelineDirective`]。
    /// `duration_ms == None` 时映射为常驻心情，否则映射为临时反应。
    pub(crate) fn from_stage(
        expression: &str,
        priority: &str,
        duration_ms: Option<u64>,
    ) -> Self {
        let expr = parse_expression(expression);
        let prio = parse_priority(priority);
        match duration_ms {
            Some(ms) => Self::reaction(expr, ms as f32 / 1000.0, prio),
            None => Self::mood(expr, prio),
        }
    }

    pub(crate) fn with_gesture_str(mut self, gesture: Option<&str>) -> Self {
        self.gesture = parse_gesture_override(gesture);
        self
    }

    pub(crate) fn with_gesture(mut self, gesture: GestureOverride) -> Self {
        self.gesture = gesture;
        self
    }

    pub(crate) fn with_fx_str(mut self, fx: Option<&str>) -> Self {
        self.fx = fx.and_then(parse_fx);
        self
    }

    pub(crate) fn with_fx(mut self, fx: Option<RobotFx>) -> Self {
        self.fx = fx;
        self
    }

    pub(crate) fn with_facing_str(mut self, facing: Option<&str>) -> Self {
        self.facing = facing.map(parse_facing).unwrap_or_default();
        self
    }

    pub(crate) fn with_facing(mut self, facing: FacingPolicy) -> Self {
        self.facing = facing;
        self
    }

    pub(crate) fn with_intent(
        mut self,
        intent: lumi_island::BubbleIntent,
        text: &'static str,
    ) -> Self {
        self.bubble = Some(TimelineBubble(Some(intent), Cow::Borrowed(text)));
        self
    }
    pub(crate) fn with_bubble(mut self, bubble: impl Into<Cow<'static, str>>) -> Self {
        self.bubble = Some(TimelineBubble(None, bubble.into()));
        self
    }
}

/// 显式传递语义。旧声明式扩展仍可只提供原文。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TimelineBubble(pub Option<lumi_island::BubbleIntent>, pub Cow<'static, str>);
impl std::ops::Deref for TimelineBubble {
    type Target = str;
    fn deref(&self) -> &str {
        &self.1
    }
}

/// 仲裁后的常驻心情输出。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResolvedMood {
    pub mood: RobotMood,
    pub gesture: GestureOverride,
    pub fx: Option<RobotFx>,
    pub mirror_x: bool,
}

/// 仲裁后的瞬时反应输出。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResolvedReaction {
    pub source_id: &'static str,
    pub expression: Expression,
    pub duration_secs: f32,
    pub priority: ReactionPriority,
    pub gesture: GestureOverride,
    pub fx: Option<RobotFx>,
    pub mirror_x: bool,
    pub bubble: Option<TimelineBubble>,
}

impl ResolvedReaction {
    /// 将事件线产出的台词转换为统一气泡请求，供现有及后续新导入事件线直接接入无缝话泡系统。
    pub(crate) fn to_bubble_request(&self) -> Option<lumi_island::BubbleRequest> {
        let text = self.bubble.as_deref()?.trim();
        if text.is_empty() {
            return None;
        }
        let tone = match self.priority {
            ReactionPriority::Alert => lumi_island::BubbleTone::Warning,
            ReactionPriority::Interactive => lumi_island::BubbleTone::Accent,
            _ => match self.expression {
                Expression::Happy | Expression::Love => lumi_island::BubbleTone::Success,
                Expression::Shocked | Expression::Angry | Expression::Dizzy => {
                    lumi_island::BubbleTone::Warning
                }
                _ => lumi_island::BubbleTone::Info,
            },
        };
        let (channel, tag) = if self.priority == ReactionPriority::Ambient {
            (lumi_island::BubbleChannel::Ambient, None)
        } else {
            match self.source_id {
                "network_state" | "volume_extreme" | "clipboard_reaction" => {
                    (lumi_island::BubbleChannel::System, Some("系统"))
                }
                "notify_reaction" => (lumi_island::BubbleChannel::Plugin, Some("消息")),
                _ => (lumi_island::BubbleChannel::Companion, None),
            }
        };
        let mut req = lumi_island::BubbleRequest::companion(text)
            .with_channel(channel)
            .with_tone(tone)
            .with_priority(self.priority)
            .with_duration_secs(self.duration_secs)
            .with_source_id(self.source_id);
        if let Some(t) = tag {
            req = req.with_tag(t);
        }
        Some(req)
    }
}

pub(crate) fn parse_priority(name: &str) -> ReactionPriority {
    match name.trim().to_ascii_lowercase().as_str() {
        "alert" => ReactionPriority::Alert,
        "interactive" => ReactionPriority::Interactive,
        "ambient" => ReactionPriority::Ambient,
        _ => ReactionPriority::Event,
    }
}

pub(crate) fn parse_facing(name: &str) -> FacingPolicy {
    match name.trim().to_ascii_lowercase().as_str() {
        "left" => FacingPolicy::Left,
        "right" => FacingPolicy::Right,
        "toward_obstacle" | "towardobstacle" => FacingPolicy::TowardObstacle,
        "away_from_obstacle" | "awayfromobstacle" => FacingPolicy::AwayFromObstacle,
        "toward_cursor" | "towardcursor" => FacingPolicy::TowardCursor,
        _ => FacingPolicy::None,
    }
}

pub(crate) fn parse_gesture_override(name: Option<&str>) -> GestureOverride {
    let Some(raw) = name.map(str::trim).filter(|s| !s.is_empty()) else {
        return GestureOverride::Auto;
    };
    match raw.to_ascii_lowercase().as_str() {
        "none" => GestureOverride::Suppress,
        "wave" => GestureOverride::Explicit(Gesture::Wave),
        "peace" => GestureOverride::Explicit(Gesture::Peace),
        "thumbs_up" | "thumbsup" => GestureOverride::Explicit(Gesture::ThumbsUp),
        "heart" => GestureOverride::Explicit(Gesture::Heart),
        "clap" => GestureOverride::Explicit(Gesture::Clap),
        "cover" => GestureOverride::Explicit(Gesture::Cover),
        "chin_rest" | "chinrest" => GestureOverride::Explicit(Gesture::ChinRest),
        "raise" => GestureOverride::Explicit(Gesture::Raise),
        "beat" => GestureOverride::Explicit(Gesture::Beat),
        "typing" => GestureOverride::Explicit(Gesture::Typing),
        "beckon" => GestureOverride::Explicit(Gesture::Beckon),
        "push" => GestureOverride::Explicit(Gesture::Push),
        "wipe" => GestureOverride::Explicit(Gesture::Wipe),
        "shrug" => GestureOverride::Explicit(Gesture::Shrug),
        "stretch" => GestureOverride::Explicit(Gesture::Stretch),
        _ => GestureOverride::Auto,
    }
}

pub(crate) fn parse_fx(name: &str) -> Option<RobotFx> {
    match name.trim().to_ascii_lowercase().as_str() {
        "" | "none" => None,
        "question" => Some(RobotFx::Question),
        "sweat" => Some(RobotFx::Sweat),
        "sparkle" | "spark" => Some(RobotFx::Sparkle),
        "anger" => Some(RobotFx::Anger),
        "sigh" => Some(RobotFx::Sigh),
        "zzz" => Some(RobotFx::Zzz),
        "steam" => Some(RobotFx::Steam),
        "dot_green" => Some(RobotFx::DotGreen),
        "dot_orange" => Some(RobotFx::DotOrange),
        "dot_green_orange" => Some(RobotFx::DotGreenOrange),
        "alert_blue" => Some(RobotFx::AlertBlue),
        "scan_line" => Some(RobotFx::ScanLine),
        "check_green" => Some(RobotFx::CheckGreen),
        "error_red" => Some(RobotFx::ErrorRed),
        _ => None,
    }
}

pub(crate) fn parse_expression(name: &str) -> Expression {
    match name.trim().to_ascii_lowercase().as_str() {
        "idle" => Expression::Idle,
        "happy" => Expression::Happy,
        "shy" => Expression::Shy,
        "sleepy" => Expression::Sleepy,
        "peek" => Expression::Peek,
        "sad" => Expression::Sad,
        "dizzy" => Expression::Dizzy,
        "angry" => Expression::Angry,
        "vibing" => Expression::Vibing,
        "singing" => Expression::Singing,
        "thinking" => Expression::Thinking,
        "working" => Expression::Working,
        "done" => Expression::Done,
        "error" => Expression::Error,
        "money" => Expression::Money,
        "slacking" => Expression::Slacking,
        "offwork" => Expression::Offwork,
        "sunny" => Expression::Sunny,
        "rainy" => Expression::Rainy,
        "cold" => Expression::Cold,
        "charging" => Expression::Charging,
        "lowalert" | "low_alert" => Expression::LowAlert,
        "dropready" | "drop_ready" => Expression::DropReady,
        "notify" => Expression::Notify,
        "yawn" => Expression::Yawn,
        "watching" => Expression::Watching,
        "stretch" => Expression::Stretch,
        "daydream" => Expression::Daydream,
        "wink" => Expression::Wink,
        "love" => Expression::Love,
        "shocked" => Expression::Shocked,
        "smug" => Expression::Smug,
        "surprised" => Expression::Surprised,
        "annoyed" => Expression::Annoyed,
        "rock" => Expression::Rock,
        "chill" => Expression::Chill,
        "dj" => Expression::DJ,
        "musicsad" | "music_sad" => Expression::MusicSad,
        "muted" => Expression::Muted,
        "bass" => Expression::Bass,
        "idea" => Expression::Idea,
        "praise" => Expression::Praise,
        "confused" => Expression::Confused,
        "listening" => Expression::Listening,
        "scanning" => Expression::Scanning,
        "proud" => Expression::Proud,
        "boss" => Expression::Boss,
        "overtime" => Expression::Overtime,
        "coffee" => Expression::Coffee,
        "overloaded" => Expression::Overloaded,
        "thunder" => Expression::Thunder,
        "snow" => Expression::Snow,
        "hot" => Expression::Hot,
        "wind" => Expression::Wind,
        "night" => Expression::Night,
        "chewing" => Expression::Chewing,
        "offline" => Expression::Offline,
        "shield" => Expression::Shield,
        "wary" => Expression::Wary,
        "yielding" => Expression::Yielding,
        "squeezed" => Expression::Squeezed,
        "relieved" => Expression::Relieved,
        "pushing" => Expression::Pushing,
        "gamefocus" | "game_focus" => Expression::GameFocus,
        "gamewin" | "game_win" => Expression::GameWin,
        "gamelost" | "game_lost" => Expression::GameLost,
        "gamemvp" | "game_mvp" => Expression::GameMvp,
        "gamelag" | "game_lag" => Expression::GameLag,
        "cat" => Expression::Cat,
        "ghost" => Expression::Ghost,
        "alien" => Expression::Alien,
        "angel" => Expression::Angel,
        _ => Expression::Idle,
    }
}

pub(crate) fn expression_to_snake(expr: Expression) -> &'static str {
    match expr {
        Expression::Idle => "idle",
        Expression::Happy => "happy",
        Expression::Shy => "shy",
        Expression::Sleepy => "sleepy",
        Expression::Peek => "peek",
        Expression::Sad => "sad",
        Expression::Dizzy => "dizzy",
        Expression::Angry => "angry",
        Expression::Vibing => "vibing",
        Expression::Singing => "singing",
        Expression::Thinking => "thinking",
        Expression::Working => "working",
        Expression::Done => "done",
        Expression::Error => "error",
        Expression::Money => "money",
        Expression::Slacking => "slacking",
        Expression::Offwork => "offwork",
        Expression::Sunny => "sunny",
        Expression::Rainy => "rainy",
        Expression::Cold => "cold",
        Expression::Charging => "charging",
        Expression::LowAlert => "low_alert",
        Expression::DropReady => "drop_ready",
        Expression::Notify => "notify",
        Expression::Yawn => "yawn",
        Expression::Watching => "watching",
        Expression::Stretch => "stretch",
        Expression::Daydream => "daydream",
        Expression::Wink => "wink",
        Expression::Love => "love",
        Expression::Shocked => "shocked",
        Expression::Smug => "smug",
        Expression::Surprised => "surprised",
        Expression::Annoyed => "annoyed",
        Expression::Rock => "rock",
        Expression::Chill => "chill",
        Expression::DJ => "dj",
        Expression::MusicSad => "music_sad",
        Expression::Muted => "muted",
        Expression::Bass => "bass",
        Expression::Idea => "idea",
        Expression::Praise => "praise",
        Expression::Confused => "confused",
        Expression::Listening => "listening",
        Expression::Scanning => "scanning",
        Expression::Proud => "proud",
        Expression::Boss => "boss",
        Expression::Overtime => "overtime",
        Expression::Coffee => "coffee",
        Expression::Overloaded => "overloaded",
        Expression::Thunder => "thunder",
        Expression::Snow => "snow",
        Expression::Hot => "hot",
        Expression::Wind => "wind",
        Expression::Night => "night",
        Expression::Chewing => "chewing",
        Expression::Offline => "offline",
        Expression::Shield => "shield",
        Expression::Wary => "wary",
        Expression::Yielding => "yielding",
        Expression::Squeezed => "squeezed",
        Expression::Relieved => "relieved",
        Expression::Pushing => "pushing",
        Expression::GameFocus => "game_focus",
        Expression::GameWin => "game_win",
        Expression::GameLost => "game_lost",
        Expression::GameMvp => "game_mvp",
        Expression::GameLag => "game_lag",
        Expression::Cat => "cat",
        Expression::Ghost => "ghost",
        Expression::Alien => "alien",
        Expression::Angel => "angel",
    }
}

/// 统一事件线模块接口：实现该 trait 后即可由导入脚本自动注册接管。
#[allow(dead_code)]
pub(crate) trait IslandTimeline {
    /// 全局唯一事件线 ID（如 `"privacy_auth"`、`"window_avoidance"`）。
    fn id(&self) -> &'static str;

    /// 触发域标识，用于同名/异名冲突检测与按域接管（如 `"window_avoidance"`、`"privacy_auth"`、`"daydream_pool"`）。
    fn trigger_domain(&self) -> &'static str;

    /// 是否允许参与自动随机事件线调度（`false` 表示仅由明确事件/状态触发）。
    fn auto_random(&self) -> bool {
        false
    }

    /// 本事件线处于激活态时，额外抑制的其他 `trigger_domain` 列表。
    fn suppress_domains(&self) -> &'static [&'static str] {
        &[]
    }

    /// 动态声明式事件线使用的额外抑制域列表（供 `DeclarativeTimeline` 使用）。
    fn suppress_domains_dyn(&self) -> &[String] {
        &[]
    }

    /// 每次轮询推进状态机，若当前应展示表情则返回 [`TimelineDirective`]。
    fn tick(&mut self, dt_ms: u64, ctx: &TimelineContext) -> Option<TimelineDirective>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ReactionSignature {
    expression: Expression,
    priority: ReactionPriority,
    duration_ms: u32,
    gesture: GestureOverride,
    fx: Option<RobotFx>,
    mirror_x: bool,
}

/// 统一事件线注册中心：持有所有自动注册的事件线，并在每个轮询周期按规范第 2 节仲裁。
#[derive(Default)]
pub(crate) struct TimelineRegistry {
    timelines: Vec<Box<dyn IslandTimeline>>,
    /// 按事件线 ID 记录上一次发射的瞬时反应签名，用于跨 tick 边沿去重。
    last_reaction_sig: HashMap<&'static str, ReactionSignature>,
}

impl TimelineRegistry {
    /// 构建默认注册表。`AUTO_TIMELINES_*` 标记区域由 `build/import_emoji_script.bat` 自动维护。
    pub(crate) fn build_default() -> Self {
        #[allow(unused_mut)]
        let mut registry = Self::default();
        // <AUTO_TIMELINES_START>
        registry.register(Box::new(super::system_auth::SystemAuthController::default()));
        registry.register(Box::new(super::hardware_privacy::HardwarePrivacyController::default()));
        registry.register(Box::new(super::window_avoidance::WindowAvoidanceController::default()));
        registry.register(Box::new(super::volume_extreme::VolumeExtremeController::default()));
        registry.register(Box::new(super::time_rituals::TimeRitualsController::default()));
        registry.register(Box::new(super::petting_and_hold::PettingAndHoldController::default()));
        registry.register(Box::new(super::notify_reaction::NotifyReactionController::default()));
        registry.register(Box::new(super::network_state::NetworkStateController::default()));
        registry.register(Box::new(super::high_load_cheer::HighLoadCheerController::default()));
        registry.register(Box::new(super::fullscreen_return::FullscreenReturnController::default()));
        registry.register(Box::new(super::clipboard_reaction::ClipboardReactionController::default()));
        registry.register(Box::new(super::backspace_rage::BackspaceRageTimeline::default()));
        registry.register(Box::new(super::caps_lock_shout::CapsLockShoutTimeline::default()));
        registry.register(Box::new(super::island_drag_physics::IslandDragPhysicsTimeline::default()));
        registry.register(Box::new(super::lock_screen_reunion::LockScreenReunionTimeline::default()));
        registry.register(Box::new(super::rapid_window_switch::RapidWindowSwitchTimeline::default()));
        registry.register(Box::new(super::window_shake_dizzy::WindowShakeDizzyTimeline::default()));
        // <AUTO_TIMELINES_END>
        registry
    }

    #[allow(dead_code)]
    pub(crate) fn register(&mut self, timeline: Box<dyn IslandTimeline>) {
        let id = timeline.id();
        if let Some(slot) = self.timelines.iter_mut().find(|item| item.id() == id) {
            *slot = timeline;
        } else {
            self.timelines.push(timeline);
        }
    }

    /// 检查某个触发域是否已由注册模块接管（用于抑制旧硬编码重复触发）。
    #[allow(dead_code)]
    pub(crate) fn has_domain(&self, domain: &str) -> bool {
        self.timelines
            .iter()
            .any(|item| item.trigger_domain().eq_ignore_ascii_case(domain))
    }

    /// 推进所有已注册事件线，按规范第 2 节执行门控、抑制与去重，返回最高优先级心情与瞬时反应。
    pub(crate) fn tick(
        &mut self,
        dt_ms: u64,
        ctx: &TimelineContext,
    ) -> (Option<ResolvedMood>, Option<ResolvedReaction>) {
        if self.timelines.is_empty() {
            return (None, None);
        }

        let quiet_gate =
            ctx.companion_style == RobotCompanionStyle::Quiet || ctx.dnd_enabled;

        struct Candidate {
            id: &'static str,
            domain: &'static str,
            dir: TimelineDirective,
            mirror_x: bool,
            suppress: Vec<String>,
        }

        let mut candidates = Vec::new();
        let mut has_alert = false;

        // 两次独立松手可能落在相邻帧，表情相同也各自只响应一次。
        if ctx.robot_hold_released {
            self.last_reaction_sig.remove("petting_and_hold");
        }

        for timeline in &mut self.timelines {
            let id = timeline.id();
            let Some(dir) = timeline.tick(dt_ms, ctx) else {
                self.last_reaction_sig.remove(id);
                continue;
            };
            if dir.duration_secs.is_none() {
                self.last_reaction_sig.remove(id);
            }
            // 全局静默门控：Quiet 或免打扰开启时跳过所有 Event / Ambient 级输出，保留 Alert 与 Interactive。
            if quiet_gate && dir.priority < ReactionPriority::Interactive {
                continue;
            }
            if dir.priority == ReactionPriority::Alert {
                has_alert = true;
            }
            let mirror_x = dir.facing.resolve_mirror_x(ctx);
            let mut suppress: Vec<String> = timeline
                .suppress_domains()
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect();
            suppress.extend(
                timeline
                    .suppress_domains_dyn()
                    .iter()
                    .map(|s| s.to_ascii_lowercase()),
            );
            candidates.push(Candidate {
                id,
                domain: timeline.trigger_domain(),
                dir,
                mirror_x,
                suppress,
            });
        }

        // 存在 Alert 级接管时，自动过滤掉所有 Event 与 Ambient 候选。
        if has_alert {
            candidates.retain(|c| c.dir.priority >= ReactionPriority::Interactive);
        }

        // 收集所有激活候选声明的 suppress_domains（跨模块抑制）。
        let mut suppressed_domains: HashSet<String> = HashSet::new();
        for c in &candidates {
            for dom in &c.suppress {
                suppressed_domains.insert(dom.clone());
            }
        }
        if !suppressed_domains.is_empty() {
            candidates.retain(|c| {
                let dom_lower = c.domain.to_ascii_lowercase();
                !suppressed_domains.contains(&dom_lower)
                    || c.suppress.contains(&dom_lower)
            });
        }

        let mut best_mood: Option<(ReactionPriority, ResolvedMood)> = None;
        let mut best_reaction: Option<ResolvedReaction> = None;
        let mut best_reaction_sig: Option<ReactionSignature> = None;

        for c in candidates {
            if let Some(secs) = c.dir.duration_secs {
                let sig = ReactionSignature {
                    expression: c.dir.expression,
                    priority: c.dir.priority,
                    duration_ms: (secs * 1000.0).round().max(0.0) as u32,
                    gesture: c.dir.gesture,
                    fx: c.dir.fx,
                    mirror_x: c.mirror_x,
                };
                if self.last_reaction_sig.get(c.id) == Some(&sig) {
                    continue;
                }

                if best_reaction
                    .as_ref()
                    .is_none_or(|cur| c.dir.priority > cur.priority)
                {
                    best_reaction_sig = Some(sig);
                    best_reaction = Some(ResolvedReaction {
                        source_id: c.id,
                        expression: c.dir.expression,
                        duration_secs: secs,
                        priority: c.dir.priority,
                        gesture: c.dir.gesture,
                        fx: c.dir.fx,
                        mirror_x: c.mirror_x,
                        bubble: c.dir.bubble,
                    });
                }
            } else if best_mood.is_none_or(|(prio, _)| c.dir.priority > prio) {
                best_mood = Some((
                    c.dir.priority,
                    ResolvedMood {
                        mood: RobotMood::Face(c.dir.expression),
                        gesture: c.dir.gesture,
                        fx: c.dir.fx,
                        mirror_x: c.mirror_x,
                    },
                ));
            }
        }

        // 仅记录最终胜出反应的去重签名，避免低优先级反应败选后在下一 tick 被误吞。
        if let (Some(winner), Some(sig)) = (&best_reaction, best_reaction_sig) {
            self.last_reaction_sig.insert(winner.source_id, sig);
        }

        (best_mood.map(|(_, mood)| mood), best_reaction)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyTimeline {
        id: &'static str,
        domain: &'static str,
        dir: Option<TimelineDirective>,
    }

    impl IslandTimeline for DummyTimeline {
        fn id(&self) -> &'static str {
            self.id
        }
        fn trigger_domain(&self) -> &'static str {
            self.domain
        }
        fn tick(&mut self, _dt_ms: u64, _ctx: &TimelineContext) -> Option<TimelineDirective> {
            self.dir.clone()
        }
    }

    #[test]
    fn registry_arbitrates_by_priority_and_deduplicates_reaction() {
        let mut reg = TimelineRegistry::default();
        reg.register(Box::new(DummyTimeline {
            id: "a",
            domain: "demo",
            dir: Some(TimelineDirective::reaction(
                Expression::Happy,
                1.0,
                ReactionPriority::Event,
            )),
        }));
        reg.register(Box::new(DummyTimeline {
            id: "b",
            domain: "alert",
            dir: Some(
                TimelineDirective::reaction(Expression::LowAlert, 2.0, ReactionPriority::Alert)
                    .with_facing(FacingPolicy::Left),
            ),
        }));
        let ctx = TimelineContext::default();
        assert!(reg.has_domain("demo"));
        let (_, reaction) = reg.tick(500, &ctx);
        let r = reaction.expect("first tick emits alert reaction");
        assert_eq!(r.expression, Expression::LowAlert);
        assert_eq!(r.priority, ReactionPriority::Alert);
        assert!(r.mirror_x);

        // 连续第二个 tick 相同反应签名应被去重，避免重触发果冻切换与重置气泡计时器。
        let (_, second) = reg.tick(500, &ctx);
        assert!(second.is_none());
    }

    #[test]
    fn losing_reaction_is_not_suppressed_on_next_tick() {
        struct ToggleTimeline {
            id: &'static str,
            domain: &'static str,
            dir: Option<TimelineDirective>,
            ticks: usize,
            active_ticks: usize,
        }
        impl IslandTimeline for ToggleTimeline {
            fn id(&self) -> &'static str {
                self.id
            }
            fn trigger_domain(&self) -> &'static str {
                self.domain
            }
            fn tick(&mut self, _dt_ms: u64, _ctx: &TimelineContext) -> Option<TimelineDirective> {
                self.ticks += 1;
                (self.ticks <= self.active_ticks).then(|| self.dir.clone()).flatten()
            }
        }

        let mut reg = TimelineRegistry::default();
        reg.register(Box::new(ToggleTimeline {
            id: "low",
            domain: "low_domain",
            dir: Some(TimelineDirective::reaction(
                Expression::Happy,
                1.0,
                ReactionPriority::Event,
            )),
            ticks: 0,
            active_ticks: 2,
        }));
        reg.register(Box::new(ToggleTimeline {
            id: "high",
            domain: "high_domain",
            dir: Some(TimelineDirective::reaction(
                Expression::Shocked,
                1.0,
                ReactionPriority::Interactive,
            )),
            ticks: 0,
            active_ticks: 1,
        }));

        let ctx = TimelineContext::default();
        let (_, first) = reg.tick(500, &ctx);
        assert_eq!(first.map(|r| r.source_id), Some("high"));

        // 高优先级结束后，上一 tick 败选的低优先级反应应当仍可正常触发一次。
        let (_, second) = reg.tick(500, &ctx);
        assert_eq!(second.map(|r| r.source_id), Some("low"));
    }

    #[test]
    fn quiet_mode_keeps_alert_and_interactive_but_skips_event_and_ambient() {
        let mut reg = TimelineRegistry::default();
        reg.register(Box::new(DummyTimeline {
            id: "ambient_demo",
            domain: "ambient_demo",
            dir: Some(TimelineDirective::mood(
                Expression::Daydream,
                ReactionPriority::Ambient,
            )),
        }));
        reg.register(Box::new(DummyTimeline {
            id: "alert_demo",
            domain: "alert_demo",
            dir: Some(TimelineDirective::mood(
                Expression::Offline,
                ReactionPriority::Alert,
            )),
        }));
        let ctx = TimelineContext {
            companion_style: RobotCompanionStyle::Quiet,
            ..TimelineContext::default()
        };
        let (mood, _) = reg.tick(500, &ctx);
        assert_eq!(mood.map(|m| m.mood), Some(RobotMood::Face(Expression::Offline)));
    }

    #[test]
    fn facing_policy_resolves_obstacle_and_cursor_correctly() {
        let mut ctx = TimelineContext {
            avoidance_side: AvoidanceSide::Left,
            ..Default::default()
        };
        assert!(FacingPolicy::TowardObstacle.resolve_mirror_x(&ctx));
        assert!(!FacingPolicy::AwayFromObstacle.resolve_mirror_x(&ctx));

        ctx.avoidance_side = AvoidanceSide::Right;
        assert!(!FacingPolicy::TowardObstacle.resolve_mirror_x(&ctx));
        assert!(FacingPolicy::AwayFromObstacle.resolve_mirror_x(&ctx));

        ctx.avoidance_side = AvoidanceSide::Both;
        assert!(!FacingPolicy::TowardObstacle.resolve_mirror_x(&ctx));
        assert!(!FacingPolicy::AwayFromObstacle.resolve_mirror_x(&ctx));

        ctx.cursor_rel = Some((-0.4, 0.1));
        assert!(FacingPolicy::TowardCursor.resolve_mirror_x(&ctx));
        ctx.cursor_rel = Some((0.4, 0.1));
        assert!(!FacingPolicy::TowardCursor.resolve_mirror_x(&ctx));
    }
}
