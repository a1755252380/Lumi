use std::time::{Duration, Instant};

use lumi_core::{
    display::to_pixels,
    spring::JellySpring,
};
use lumi_render::canvas::{BubbleTail, Canvas};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
    },
    core::Result,
};

use crate::{DockEdge, ReactionPriority};

/// 气泡默认展示时长（严格遵循 AGENTS.md 第 8 条：1.6s ~ 3.0s，默认 2.4s）。
pub const DEFAULT_BUBBLE_DURATION_SECS: f32 = 2.4;
pub const MIN_BUBBLE_DURATION_SECS: f32 = 1.6;
pub const MAX_BUBBLE_DURATION_SECS: f32 = 3.0;
const EXIT_DURATION_SECS: f32 = 0.16;
const RESUME_MIN: Duration = Duration::from_millis(450);

const SHADOW_PAD_X: f32 = 20.0;
const SHADOW_PAD_TOP: f32 = 18.0;
const SHADOW_PAD_BOTTOM: f32 = 24.0;
const MAX_TEXT_WIDTH: f32 = 236.0;
const BUBBLE_PAD_X: f32 = 13.0;
const BUBBLE_PAD_Y: f32 = 8.0;
const BUBBLE_RADIUS: f32 = 16.0;
const DOT_DIAMETER: f32 = 5.5;
const DOT_GAP: f32 = 7.5;

/// 气泡来源通道：供「智能双轨」按场景自动匹配最合适的气泡形态。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleChannel {
    /// 拟人陪伴互动（表情台词、摸头、退格吐槽、久坐/熬夜）-> 方案 2 无缝对话泡。
    Companion,
    /// 瞬时系统/硬件状态反馈（复制、切音频、插拔外设、断网重连）-> 方案 1 侧翼共生胶囊。
    System,
    /// 外部应用/工具通知（消息预览、天气突变、额度预警）-> 方案 3 Linear 极简流光条。
    Plugin,
    /// 极低打扰氛围轻语（专注/全屏/低优环境台词，鼠标穿透）-> 方案 4 空气感隐形弹幕。
    Ambient,
}

impl BubbleChannel {
    /// 同优先级下的信息价值权重：系统反馈 > 插件通知 > 陪伴互动 > 氛围轻语。
    pub const fn rank(self) -> u8 {
        match self {
            Self::System => 3,
            Self::Plugin => 2,
            Self::Companion => 1,
            Self::Ambient => 0,
        }
    }
}

/// 4 种气泡视觉形态（与 Demo 实验室保持一致，无边框纯阴影体系）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BubbleStyle {
    /// 1. 侧翼共生胶囊：贴合岛体左右侧翼，零纵向遮挡，单行瞬时状态。
    SidePill,
    /// 2. Telegram 无缝对话泡：圆角主体 + 零接缝贝塞尔弧尾，1-2 行拟人互动。
    #[default]
    Seamless,
    /// 3. Linear 极简流光条：左侧语义径向辉光 + 微图标 + 主文案 + 右侧来源副标签。
    LinearBar,
    /// 4. 空气感隐形弹幕：无底框、柔和椭圆雾底 + 星芒 + 点击穿透。
    AirMist,
}

/// 用户气泡方案设置：支持「智能双轨」按场景自动选择，或固定某一种风格。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BubbleStyleMode {
    #[default]
    Auto,
    Fixed(BubbleStyle),
}

impl BubbleStyleMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "side_pill" | "s1" => Self::Fixed(BubbleStyle::SidePill),
            "seamless" | "s2" => Self::Fixed(BubbleStyle::Seamless),
            "linear_bar" | "s3" => Self::Fixed(BubbleStyle::LinearBar),
            "air_mist" | "s4" => Self::Fixed(BubbleStyle::AirMist),
            _ => Self::Auto,
        }
    }

    /// 智能双轨场景路由：按事件通道、优先级与安静/专注上下文选择最贴合的气泡形态。
    pub fn resolve(
        self,
        channel: BubbleChannel,
        priority: ReactionPriority,
        quiet_or_focus: bool,
    ) -> BubbleStyle {
        match self {
            Self::Fixed(style) => style,
            Self::Auto => match channel {
                BubbleChannel::Ambient => BubbleStyle::AirMist,
                BubbleChannel::System => BubbleStyle::SidePill,
                BubbleChannel::Plugin => BubbleStyle::LinearBar,
                BubbleChannel::Companion => {
                    if quiet_or_focus && priority == ReactionPriority::Ambient {
                        BubbleStyle::AirMist
                    } else {
                        BubbleStyle::Seamless
                    }
                }
            },
        }
    }
}

/// 气泡语义色调：决定左侧极简光点颜色，保持克制且去 IM 化。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BubbleTone {
    #[default]
    Neutral,
    Info,
    Success,
    Warning,
    Accent,
}

impl BubbleTone {
    /// 供声明式 `.timeline.json` 与配置解析使用。
    pub fn parse(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "neutral" | "default" | "none" => Some(Self::Neutral),
            "info" | "blue" | "sky" => Some(Self::Info),
            "success" | "ok" | "green" => Some(Self::Success),
            "warning" | "warn" | "amber" | "orange" => Some(Self::Warning),
            "accent" | "purple" | "companion" => Some(Self::Accent),
            _ => None,
        }
    }

    fn dot_color(self, light_mode: bool) -> Option<D2D1_COLOR_F> {
        match self {
            Self::Neutral => None,
            Self::Info => Some(if light_mode {
                rgba(0x0e, 0xa5, 0xe9, 0.92)
            } else {
                rgba(0x38, 0xbd, 0xf8, 0.95)
            }),
            Self::Success => Some(if light_mode {
                rgba(0x16, 0xa3, 0x4a, 0.92)
            } else {
                rgba(0x22, 0xc5, 0x5e, 0.95)
            }),
            Self::Warning => Some(if light_mode {
                rgba(0xd9, 0x77, 0x06, 0.94)
            } else {
                rgba(0xf5, 0x9e, 0x0b, 0.96)
            }),
            Self::Accent => Some(if light_mode {
                rgba(0x93, 0x33, 0xea, 0.88)
            } else {
                rgba(0xc0, 0x84, 0xfc, 0.94)
            }),
        }
    }
}

/// 气泡停靠方向策略（对应设置项 `island.robot_bubble_position`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BubbleAnchorMode {
    /// 自动跟随灵动岛停靠边（顶部刘海/胶囊默认下方左指表情，右避让自动镜像）。
    #[default]
    Auto,
    /// 侧翼齐平（贴合岛体左右侧弹出，零纵向遮挡）。
    Side,
}

impl BubbleAnchorMode {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "side" => Self::Side,
            _ => Self::Auto,
        }
    }
}

/// 统一气泡发射请求契约：供 `TimelineRegistry`、系统反馈及后续新事件线直接构造提交。
#[derive(Debug, Clone, PartialEq)]
pub struct BubbleRequest {
    pub text: String,
    pub channel: BubbleChannel,
    pub tone: BubbleTone,
    pub priority: ReactionPriority,
    /// 自动消失时长（秒）；提交后自动钳制在 `1.6s ~ 3.0s`。
    pub duration_secs: Option<f32>,
    /// 左键点击时复制的文本；为 `None` 时默认复制 `text`。
    pub copy_text: Option<String>,
    /// 可选来源副标签（如 `"微信"` / `"天气"` / `"系统"`，用于方案 3 Linear 流光条）。
    pub tag: Option<String>,
    /// 可选显式指定形态（用于预览模拟或特定场景覆写）。
    pub style_override: Option<BubbleStyle>,
    /// 可选来源标识，便于后续事件线去重或追踪。
    pub source_id: Option<String>,
}

impl BubbleRequest {
    pub fn companion(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            channel: BubbleChannel::Companion,
            tone: BubbleTone::Info,
            priority: ReactionPriority::Event,
            duration_secs: None,
            copy_text: None,
            tag: None,
            style_override: None,
            source_id: None,
        }
    }

    pub fn system(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            channel: BubbleChannel::System,
            tone: BubbleTone::Success,
            priority: ReactionPriority::Event,
            duration_secs: None,
            copy_text: None,
            tag: Some("系统".into()),
            style_override: None,
            source_id: None,
        }
    }

    pub fn plugin(text: impl Into<String>, tag: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            channel: BubbleChannel::Plugin,
            tone: BubbleTone::Info,
            priority: ReactionPriority::Event,
            duration_secs: None,
            copy_text: None,
            tag: Some(tag.into()),
            style_override: None,
            source_id: None,
        }
    }

    pub fn ambient(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            channel: BubbleChannel::Ambient,
            tone: BubbleTone::Accent,
            priority: ReactionPriority::Ambient,
            duration_secs: None,
            copy_text: None,
            tag: None,
            style_override: None,
            source_id: None,
        }
    }

    pub fn with_channel(mut self, channel: BubbleChannel) -> Self {
        self.channel = channel;
        self
    }

    pub fn with_tone(mut self, tone: BubbleTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn with_priority(mut self, priority: ReactionPriority) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_duration_secs(mut self, secs: f32) -> Self {
        self.duration_secs = Some(secs);
        self
    }

    pub fn with_copy_text(mut self, copy_text: impl Into<String>) -> Self {
        self.copy_text = Some(copy_text.into());
        self
    }

    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    pub fn with_style(mut self, style: BubbleStyle) -> Self {
        self.style_override = Some(style);
        self
    }

    pub fn with_source_id(mut self, source_id: impl Into<String>) -> Self {
        self.source_id = Some(source_id.into());
        self
    }
}

#[derive(Debug, Clone)]
struct ActiveBubble {
    text: String,
    channel: BubbleChannel,
    tone: BubbleTone,
    priority: ReactionPriority,
    copy_text: Option<String>,
    tag: Option<String>,
    style_override: Option<BubbleStyle>,
    // 静态气泡会停帧，阅读时间和首秒保护不能按动画帧累计。
    expires_at: Instant,
    protected_until: Instant,
}

#[derive(Clone, Copy)]
struct BubblePose {
    alpha: f32,
    scale: f32,
    travel: f32,
}

impl BubblePose {
    const START: Self = Self {
        alpha: 0.0,
        scale: 0.86,
        travel: 7.0,
    };
}

/// 无缝话泡状态机：管理优先级仲裁、弹簧入场、悬停冻结、自动消失与干脆退场。
pub struct BubbleState {
    active: Option<ActiveBubble>,
    origin: BubblePose,
    appear: JellySpring,
    exiting: bool,
    exit_progress: f32,
    hovered_at: Option<Instant>,
    pause_alpha: f32,
    emit_pulse: f32,
}

impl Default for BubbleState {
    fn default() -> Self {
        Self {
            active: None,
            origin: BubblePose::START,
            appear: JellySpring::new(0.0, 22.0, 0.72, 0.002),
            exiting: false,
            exit_progress: 0.0,
            hovered_at: None,
            pause_alpha: 0.0,
            emit_pulse: 0.0,
        }
    }
}

impl BubbleState {
    // 入场与退场都从切换前的可见帧插值。退场采用二次缓动，不能用线性进度倒推透明度。
    fn pose(&self) -> BubblePose {
        let p = self.appear.position();
        let remaining = 1.0 - p.clamp(0.0, 1.0);
        let mut pose = BubblePose {
            alpha: self.origin.alpha + (1.0 - self.origin.alpha) * p.clamp(0.0, 1.0),
            scale: (self.origin.scale + (1.0 - self.origin.scale) * p).clamp(0.84, 1.06),
            travel: self.origin.travel * remaining,
        };
        if self.exiting {
            let fade = (1.0 - self.exit_progress).powi(2);
            pose.alpha *= fade;
            pose.scale -= (pose.scale - 0.93).max(0.0) * (1.0 - fade);
        }
        pose
    }

    /// 提交气泡请求：遵循优先级与信息价值仲裁，支持悬停保护、同内容平滑续期及退场打断无缝反向回弹。
    pub fn show(&mut self, request: BubbleRequest) -> bool {
        self.show_at(request, Instant::now())
    }

    fn show_at(&mut self, request: BubbleRequest, now: Instant) -> bool {
        let trimmed = request.text.trim();
        if trimmed.is_empty() {
            return false;
        }
        let duration = request
            .duration_secs
            .filter(|secs| secs.is_finite())
            .unwrap_or(DEFAULT_BUBBLE_DURATION_SECS)
            .clamp(MIN_BUBBLE_DURATION_SECS, MAX_BUBBLE_DURATION_SECS);
        let expires_at = now + Duration::from_millis((duration * 1000.0).round() as u64);
        if !self.exiting
            && let Some(current) = &mut self.active
            && (self.hovered_at.is_some() || now < current.expires_at)
        {
            if current.priority > request.priority {
                return false;
            }
            // 用户正在悬停阅读时，仅严格更高优先级消息可打断，避免同级消息抢走视线。
            if self.hovered_at.is_some() && request.priority <= current.priority {
                return false;
            }
            // 同优先级下，刚展示不足 1 秒的高价值消息（如系统/插件）不被低价值通道覆写。
            if request.priority == current.priority
                && current.channel.rank() > request.channel.rank()
                && now < current.protected_until
            {
                return false;
            }
            // 相同内容重复到达时仅平滑续期，不重新弹跳闪烁。
            if current.text == trimmed && current.channel == request.channel {
                current.expires_at = expires_at;
                current.tone = request.tone;
                current.priority = request.priority;
                current.copy_text = request.copy_text;
                current.tag = request.tag;
                current.style_override = request.style_override;
                return true;
            }
        }
        // 若正在退场或替换活跃气泡，从当前可见比例无缝反向回弹，避免归零跳闪。
        let replacing = self.active.is_some();
        self.origin = if replacing {
            self.pose()
        } else {
            BubblePose::START
        };
        self.active = Some(ActiveBubble {
            text: trimmed.to_owned(),
            channel: request.channel,
            tone: request.tone,
            priority: request.priority,
            copy_text: request.copy_text,
            tag: request.tag,
            style_override: request.style_override,
            expires_at,
            protected_until: now + Duration::from_secs(1),
        });
        self.exiting = false;
        self.exit_progress = 0.0;
        self.hovered_at = None;
        self.pause_alpha = 0.0;
        self.appear = JellySpring::new(0.0, 22.0, 0.72, 0.002);
        self.appear.target(1.0);
        self.appear.impulse(if replacing { 1.4 } else { 2.8 });
        self.emit_pulse = 1.0;
        true
    }

    /// 关闭当前气泡：`immediate = true` 时立即清除，否则播放 160ms 干脆退场。
    pub fn dismiss(&mut self, immediate: bool) -> bool {
        if self.active.is_none() {
            return false;
        }
        if immediate {
            self.active = None;
            self.exiting = false;
            self.exit_progress = 0.0;
            self.hovered_at = None;
            self.pause_alpha = 0.0;
            self.emit_pulse = 0.0;
            return true;
        }
        if self.exiting {
            return false;
        }
        self.exiting = true;
        self.exit_progress = 0.0;
        self.hovered_at = None;
        true
    }

    /// 鼠标悬停时冻结倒计时并亮起底部细提示条；移开后恢复倒计时（至少留 0.45s 缓冲）。
    pub fn set_hovered(&mut self, hovered: bool) -> bool {
        self.set_hovered_at(hovered, Instant::now())
    }

    fn set_hovered_at(&mut self, hovered: bool, now: Instant) -> bool {
        let Some(active) = &mut self.active else {
            return false;
        };
        if self.exiting || self.hovered_at.is_some() == hovered {
            return false;
        }
        if hovered {
            if now >= active.expires_at {
                return false;
            }
            self.hovered_at = Some(now);
        } else if let Some(start) = self.hovered_at.take() {
            // 只冻结悬停区间，停帧期间已经读过的时间不再补回。
            let paused = now.saturating_duration_since(start);
            active.expires_at = (active.expires_at + paused).max(now + RESUME_MIN);
            active.protected_until += paused;
        }
        true
    }

    /// 推进动效与倒计时；返回本帧是否产生视觉变化。
    pub fn advance(&mut self, dt: Duration) -> bool {
        if self.active.is_none() {
            return false;
        }
        let dt_secs = dt.as_secs_f32().clamp(0.0, 0.08);
        let mut changed = false;

        if self.emit_pulse > 0.0 {
            self.emit_pulse = (self.emit_pulse - dt_secs * 4.2).max(0.0);
            changed = true;
        }

        if self.exiting {
            self.exit_progress = (self.exit_progress + dt_secs / EXIT_DURATION_SECS).min(1.0);
            changed = true;
            if self.exit_progress >= 1.0 {
                self.active = None;
                self.exiting = false;
                self.exit_progress = 0.0;
                self.hovered_at = None;
                self.pause_alpha = 0.0;
            }
            return changed;
        }

        let prev_appear = self.appear.position();
        self.appear.advance(dt);
        if (self.appear.position() - prev_appear).abs() > 0.0005 || self.appear.is_active() {
            changed = true;
        }

        let target_pause = if self.hovered_at.is_some() { 1.0 } else { 0.0 };
        if (self.pause_alpha - target_pause).abs() > 0.005 {
            let step = (dt_secs * 6.5).min(1.0);
            self.pause_alpha += (target_pause - self.pause_alpha) * step;
            if (self.pause_alpha - target_pause).abs() <= 0.005 {
                self.pause_alpha = target_pause;
            }
            changed = true;
        }

        self.expire_if_due() || changed
    }

    /// 定时器到期触发退场（用于静态等待期间零帧率唤醒）。
    pub fn expire_if_due(&mut self) -> bool {
        self.expire_at(Instant::now())
    }

    fn expire_at(&mut self, now: Instant) -> bool {
        self.hovered_at.is_none()
            && self.active.as_ref().is_some_and(|a| now >= a.expires_at)
            && self.dismiss(false)
    }

    pub fn is_visible(&self) -> bool {
        self.active.is_some()
    }

    /// 仅在入场、退场或悬停指示条过渡时请求高帧率；静态展示期间依赖单次定时器，零空转。
    pub fn is_animating(&self) -> bool {
        if self.active.is_none() {
            return false;
        }
        let target_pause = if self.hovered_at.is_some() { 1.0 } else { 0.0 };
        self.exiting
            || self.appear.is_active()
            || self.emit_pulse > 0.0
            || (self.pause_alpha - target_pause).abs() > 0.005
    }

    /// 返回静态倒计时剩余毫秒数（用于挂载单次 Win32 定时器）；悬停或退场中返回 `None`。
    pub fn pending_timeout_ms(&self) -> Option<u32> {
        self.pending_timeout_ms_at(Instant::now())
    }

    fn pending_timeout_ms_at(&self, now: Instant) -> Option<u32> {
        let active = self.active.as_ref()?;
        if self.exiting || self.hovered_at.is_some() {
            return None;
        }
        let remaining = active.expires_at.saturating_duration_since(now);
        Some(remaining.as_nanos().div_ceil(1_000_000).max(16) as u32)
    }

    pub fn active_text(&self) -> Option<&str> {
        self.active.as_ref().map(|a| a.text.as_str())
    }

    pub fn active_copy_text(&self) -> Option<&str> {
        self.active
            .as_ref()
            .map(|a| a.copy_text.as_deref().unwrap_or(a.text.as_str()))
    }

    pub fn active_channel(&self) -> Option<BubbleChannel> {
        self.active.as_ref().map(|a| a.channel)
    }

    pub fn resolve_style(&self, mode: BubbleStyleMode, quiet_or_focus: bool) -> BubbleStyle {
        let Some(active) = &self.active else {
            return BubbleStyle::Seamless;
        };
        active
            .style_override
            .unwrap_or_else(|| mode.resolve(active.channel, active.priority, quiet_or_focus))
    }

    /// 根据当前气泡弹出方向给出轻量眼神偏移，让 Lumi 视线自然看向话泡。
    pub fn active_gaze(&self, tail: BubbleTail) -> Option<[f32; 2]> {
        if self.active.is_none() || self.exiting {
            return None;
        }
        Some(match tail {
            BubbleTail::TopLeft => [0.22, 0.36],
            BubbleTail::TopRight => [-0.22, 0.36],
            BubbleTail::BottomLeft => [0.22, -0.36],
            BubbleTail::BottomRight => [-0.22, -0.36],
            BubbleTail::SideLeft => [0.46, 0.0],
            BubbleTail::SideRight => [-0.46, 0.0],
            BubbleTail::None => [0.0, 0.25],
        })
    }
}

/// 气泡窗口在屏幕上的锚定与尺寸规划。
#[derive(Debug, Clone, Copy)]
pub struct BubbleWindowPlan {
    pub bounds: RECT,
    pub tail: BubbleTail,
    pub style: BubbleStyle,
    pub max_body_width: f32,
}

/// 根据灵动岛真实实体矩形、显示器边界、停靠边、气泡风格与用户位置偏好，计算气泡窗口位置与弧尾方向。
#[allow(clippy::too_many_arguments)]
pub fn plan_bubble_window(
    island_hit: RECT,
    screen: RECT,
    edge: DockEdge,
    notch: bool,
    style: BubbleStyle,
    anchor_mode: BubbleAnchorMode,
    dpi: u32,
    text: &str,
    font_size: f32,
) -> BubbleWindowPlan {
    let screen_w = (screen.right - screen.left).max(1);
    let island_cx = (island_hit.left + island_hit.right) / 2;
    let near_right = island_cx - screen.left > (screen_w * 72) / 100;
    let near_left = island_cx - screen.left < (screen_w * 28) / 100;

    let (est_text_w, est_lines) = match style {
        BubbleStyle::SidePill => (estimate_text_box(text, font_size, 240.0).0, 1),
        BubbleStyle::LinearBar => (estimate_text_box(text, font_size, 220.0).0 + 58.0, 1),
        BubbleStyle::AirMist => (estimate_text_box(text, font_size, 260.0).0 + 26.0, 1),
        BubbleStyle::Seamless => estimate_text_box(text, font_size, MAX_TEXT_WIDTH),
    };
    let est_body_w = match style {
        BubbleStyle::SidePill => (est_text_w + 38.0).clamp(76.0, 286.0),
        BubbleStyle::LinearBar => (est_text_w + 46.0).clamp(132.0, 324.0),
        BubbleStyle::AirMist => (est_text_w + 38.0).clamp(84.0, 310.0),
        BubbleStyle::Seamless => (est_text_w + BUBBLE_PAD_X * 2.0 + DOT_DIAMETER + DOT_GAP + 14.0)
            .clamp(72.0, MAX_TEXT_WIDTH + BUBBLE_PAD_X * 2.0 + DOT_DIAMETER + DOT_GAP + 8.0),
    };
    let line_h = font_size * 1.48;
    let est_body_h = match style {
        BubbleStyle::SidePill => 32.0,
        BubbleStyle::LinearBar => 36.0,
        BubbleStyle::AirMist => 32.0,
        BubbleStyle::Seamless => (est_lines as f32 * line_h + BUBBLE_PAD_Y * 2.0 + 6.0).clamp(34.0, 120.0),
    };

    let win_w_dips = est_body_w + SHADOW_PAD_X * 2.0;
    let win_h_dips = est_body_h + SHADOW_PAD_TOP + SHADOW_PAD_BOTTOM;
    let win_w_px = to_pixels(win_w_dips, dpi);
    let win_h_px = to_pixels(win_h_dips, dpi);
    let pad_x_px = to_pixels(SHADOW_PAD_X, dpi);
    let pad_top_px = to_pixels(SHADOW_PAD_TOP, dpi);

    let side_gap_dips = if notch { 18.0 } else { 10.0 };
    let side_gap_px = to_pixels(side_gap_dips, dpi);
    let vert_gap_px = to_pixels(10.0, dpi);

    let room_right = screen.right - island_hit.right - side_gap_px - to_pixels(12.0, dpi);
    let prefer_side_left = near_right || room_right < to_pixels(est_body_w, dpi);

    let effective_anchor = match style {
        BubbleStyle::SidePill => BubbleAnchorMode::Side,
        BubbleStyle::LinearBar | BubbleStyle::AirMist => BubbleAnchorMode::Auto,
        BubbleStyle::Seamless => anchor_mode,
    };

    let (tail, mut left, mut top) = match (style, edge, effective_anchor) {
        (BubbleStyle::LinearBar | BubbleStyle::AirMist, DockEdge::Bottom, _) => {
            let body_h_px = to_pixels(est_body_h, dpi);
            let x = if near_left {
                island_hit.left - pad_x_px
            } else if near_right {
                island_hit.right - win_w_px + pad_x_px
            } else {
                island_cx - win_w_px / 2
            };
            (BubbleTail::None, x, island_hit.top - vert_gap_px - body_h_px - pad_top_px)
        }
        (BubbleStyle::LinearBar | BubbleStyle::AirMist, DockEdge::Top, _) => {
            let x = if near_left {
                island_hit.left - pad_x_px
            } else if near_right {
                island_hit.right - win_w_px + pad_x_px
            } else {
                island_cx - win_w_px / 2
            };
            (BubbleTail::None, x, island_hit.bottom + vert_gap_px - pad_top_px)
        }
        (_, DockEdge::Left, _) => (
            BubbleTail::SideLeft,
            island_hit.right + side_gap_px - pad_x_px,
            (island_hit.top + island_hit.bottom) / 2 - win_h_px / 2,
        ),
        (_, DockEdge::Right, _) => (
            BubbleTail::SideRight,
            island_hit.left - side_gap_px - win_w_px + pad_x_px,
            (island_hit.top + island_hit.bottom) / 2 - win_h_px / 2,
        ),
        (_, DockEdge::Top | DockEdge::Bottom, BubbleAnchorMode::Side) => {
            if prefer_side_left {
                (
                    BubbleTail::SideRight,
                    island_hit.left - side_gap_px - win_w_px + pad_x_px,
                    (island_hit.top + island_hit.bottom) / 2 - win_h_px / 2,
                )
            } else {
                (
                    BubbleTail::SideLeft,
                    island_hit.right + side_gap_px - pad_x_px,
                    (island_hit.top + island_hit.bottom) / 2 - win_h_px / 2,
                )
            }
        }
        (_, DockEdge::Top, BubbleAnchorMode::Auto) => {
            if near_right {
                (
                    BubbleTail::TopRight,
                    island_hit.right - to_pixels(26.0, dpi) - win_w_px + pad_x_px,
                    island_hit.bottom + vert_gap_px - pad_top_px,
                )
            } else {
                (
                    BubbleTail::TopLeft,
                    island_hit.left + to_pixels(26.0, dpi) - pad_x_px,
                    island_hit.bottom + vert_gap_px - pad_top_px,
                )
            }
        }
        (_, DockEdge::Bottom, BubbleAnchorMode::Auto) => {
            let body_h_px = to_pixels(est_body_h, dpi);
            if near_right {
                (
                    BubbleTail::BottomRight,
                    island_hit.right - to_pixels(26.0, dpi) - win_w_px + pad_x_px,
                    island_hit.top - vert_gap_px - body_h_px - pad_top_px,
                )
            } else {
                (
                    BubbleTail::BottomLeft,
                    island_hit.left + to_pixels(26.0, dpi) - pad_x_px,
                    island_hit.top - vert_gap_px - body_h_px - pad_top_px,
                )
            }
        }
    };

    let margin_px = to_pixels(6.0, dpi);
    left = left.clamp(
        screen.left + margin_px - pad_x_px,
        (screen.right - margin_px - win_w_px + pad_x_px).max(screen.left),
    );
    top = top.clamp(
        screen.top + margin_px - pad_top_px,
        (screen.bottom - margin_px - win_h_px + pad_top_px).max(screen.top),
    );

    BubbleWindowPlan {
        bounds: RECT {
            left,
            top,
            right: left + win_w_px,
            bottom: top + win_h_px,
        },
        tail,
        style,
        max_body_width: est_body_w,
    }
}

/// 在伴生浮层画布上渲染 4 种无边框纯阴影气泡，并返回气泡主体在画布坐标系下的 DIP 矩形。
/// 注意：方案 4（空气感隐形弹幕）返回 `Ok(None)`，保持鼠标完全穿透。
#[allow(clippy::too_many_arguments)]
pub fn draw_bubble(
    canvas: &Canvas,
    width: f32,
    height: f32,
    state: &BubbleState,
    style: BubbleStyle,
    tail: BubbleTail,
    light_mode: bool,
    font_size: f32,
    font_family: Option<&str>,
) -> Result<Option<D2D_RECT_F>> {
    let Some(active) = &state.active else {
        return Ok(None);
    };
    let accent = active
        .tone
        .dot_color(light_mode)
        .unwrap_or_else(|| if light_mode { rgba(0x0e, 0xa5, 0xe9, 0.92) } else { rgba(0x38, 0xbd, 0xf8, 0.95) });

    let BubblePose {
        alpha,
        scale,
        travel,
    } = state.pose();
    let (offset_x, offset_y) = match (style, tail) {
        (BubbleStyle::AirMist, _) => (0.0, travel * 0.6),
        (_, BubbleTail::TopLeft | BubbleTail::TopRight | BubbleTail::None) => (0.0, -travel),
        (_, BubbleTail::BottomLeft | BubbleTail::BottomRight) => (0.0, travel),
        (_, BubbleTail::SideLeft) => (-travel, 0.0),
        (_, BubbleTail::SideRight) => (travel, 0.0),
    };

    let fill = if light_mode {
        rgba(0xff, 0xff, 0xff, 0.97)
    } else {
        rgba(0x15, 0x17, 0x1c, 0.95)
    };
    let shadow = if light_mode {
        rgba(0x0f, 0x17, 0x2a, 0.18)
    } else {
        rgba(0x00, 0x00, 0x00, 0.44)
    };
    let ink = if light_mode {
        rgba(0x11, 0x13, 0x18, 0.96)
    } else {
        rgba(0xf5, 0xf6, 0xf8, 0.96)
    };
    let full_bounds = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: width,
        bottom: height,
    };

    match style {
        // ---------- 方案 1：侧翼共生胶囊 ----------
        BubbleStyle::SidePill => {
            let text_w = canvas
                .with_font_family(font_family, || canvas.label_width(&active.text, font_size))?
                .min(220.0);
            let body_w = (text_w + 13.0 * 2.0 + 6.0 + 7.5).clamp(72.0, (width - SHADOW_PAD_X * 2.0).max(72.0));
            let body_h = 32.0;
            let body_left = if tail == BubbleTail::SideRight {
                (width - SHADOW_PAD_X - body_w).max(SHADOW_PAD_X)
            } else {
                SHADOW_PAD_X
            };
            let body_top = ((height - body_h) * 0.5).max(SHADOW_PAD_TOP * 0.5);
            let body = D2D_RECT_F {
                left: body_left,
                top: body_top,
                right: body_left + body_w,
                bottom: body_top + body_h,
            };
            let pivot_x = if tail == BubbleTail::SideRight { body.right } else { body.left };
            let pivot_y = (body.top + body.bottom) * 0.5;
            canvas.with_opacity(full_bounds, alpha, || {
                canvas.with_translation(offset_x, offset_y, || {
                    canvas.with_jelly_transform(pivot_x, pivot_y, scale, scale, 0.0, 0.0, || {
                        canvas.fill_seamless_bubble(body, body_h * 0.5, BubbleTail::None, fill, shadow)?;
                        canvas.fill_circle(
                            D2D_POINT_2F {
                                x: body.left + 13.0 + 3.0,
                                y: pivot_y,
                            },
                            3.0,
                            accent,
                        )?;
                        let text_rect = D2D_RECT_F {
                            left: body.left + 13.0 + 6.0 + 7.5,
                            top: body.top,
                            right: body.right - 12.0,
                            bottom: body.bottom,
                        };
                        canvas.with_font_family(font_family, || {
                            canvas.label_left(&active.text, text_rect, font_size - 0.5, ink)
                        })?;
                        draw_pause_bar(canvas, body, state.pause_alpha)?;
                        Ok(())
                    })
                })
            })?;
            Ok(Some(body))
        }

        // ---------- 方案 3：Linear 极简流光条 ----------
        BubbleStyle::LinearBar => {
            let tag = active.tag.as_deref().unwrap_or("通知");
            let (main_w, tag_w) = canvas.with_font_family(font_family, || {
                Ok((
                    canvas.label_width(&active.text, font_size)?.min(200.0),
                    canvas.label_width(tag, (font_size - 2.0).max(9.5))?.min(64.0),
                ))
            })?;
            let body_w = (10.0 + 20.0 + 9.0 + main_w + 8.0 + tag_w + 13.0)
                .clamp(124.0, (width - SHADOW_PAD_X * 2.0).max(124.0));
            let body_h = 36.0;
            let body_left = ((width - body_w) * 0.5).max(SHADOW_PAD_X);
            let body_top = SHADOW_PAD_TOP;
            let body = D2D_RECT_F {
                left: body_left,
                top: body_top,
                right: body_left + body_w,
                bottom: body_top + body_h,
            };
            let pivot_x = (body.left + body.right) * 0.5;
            let pivot_y = body.top;
            canvas.with_opacity(full_bounds, alpha, || {
                canvas.with_translation(offset_x, offset_y, || {
                    canvas.with_jelly_transform(pivot_x, pivot_y, scale, scale, 0.0, 0.0, || {
                        canvas.fill_seamless_bubble(body, 11.0, BubbleTail::None, fill, shadow)?;
                        // 左侧柔和语义径向辉光（严格裁剪在流光条圆角内）
                        let glow_center = D2D_POINT_2F {
                            x: body.left + 16.0,
                            y: (body.top + body.bottom) * 0.5,
                        };
                        let glow_inner = D2D1_COLOR_F { a: 0.22, ..accent };
                        let glow_outer = D2D1_COLOR_F { a: 0.0, ..accent };
                        canvas.with_clip(body, || {
                            canvas.radial_ellipse(glow_center, 32.0, 26.0, glow_inner, glow_outer)
                        })?;
                        // 20x20 语义圆角微徽章 + 核心光点
                        let badge = D2D_RECT_F {
                            left: body.left + 10.0,
                            top: (body.top + body.bottom) * 0.5 - 10.0,
                            right: body.left + 30.0,
                            bottom: (body.top + body.bottom) * 0.5 + 10.0,
                        };
                        canvas.solid_round_rect(
                            windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                                rect: badge,
                                radiusX: 6.0,
                                radiusY: 6.0,
                            },
                            D2D1_COLOR_F { a: 0.16, ..accent },
                        )?;
                        canvas.fill_circle(
                            D2D_POINT_2F {
                                x: (badge.left + badge.right) * 0.5,
                                y: (badge.top + badge.bottom) * 0.5,
                            },
                            3.2,
                            accent,
                        )?;
                        let text_left = badge.right + 9.0;
                        let tag_left = (body.right - 13.0 - tag_w).max(text_left + 36.0);
                        let main_rect = D2D_RECT_F {
                            left: text_left,
                            top: body.top,
                            right: (tag_left - 6.0).max(text_left + 20.0),
                            bottom: body.bottom,
                        };
                        let tag_rect = D2D_RECT_F {
                            left: tag_left,
                            top: body.top,
                            right: body.right - 12.0,
                            bottom: body.bottom,
                        };
                        let tag_ink = D2D1_COLOR_F {
                            a: if light_mode { 0.64 } else { 0.48 },
                            ..ink
                        };
                        canvas.with_font_family(font_family, || {
                            canvas.label_left(&active.text, main_rect, font_size, ink)?;
                            canvas.label_right(tag, tag_rect, (font_size - 2.0).max(9.5), tag_ink)
                        })?;
                        draw_pause_bar(canvas, body, state.pause_alpha)?;
                        Ok(())
                    })
                })
            })?;
            Ok(Some(body))
        }

        // ---------- 方案 4：空气感隐形弹幕（无实心底框 + 鼠标穿透） ----------
        BubbleStyle::AirMist => {
            let line = format!("✦  {}", active.text);
            let text_w = canvas
                .with_font_family(font_family, || canvas.label_width(&line, font_size - 0.5))?
                .min(268.0);
            let body_w = (text_w + 36.0).clamp(84.0, (width - 12.0).max(84.0));
            let body_h = 30.0;
            let body_left = ((width - body_w) * 0.5).max(6.0);
            let body_top = SHADOW_PAD_TOP;
            let body = D2D_RECT_F {
                left: body_left,
                top: body_top,
                right: body_left + body_w,
                bottom: body_top + body_h,
            };
            let mist_center = D2D_POINT_2F {
                x: (body.left + body.right) * 0.5,
                y: (body.top + body.bottom) * 0.5,
            };
            let mist_inner = if light_mode {
                rgba(0xff, 0xff, 0xff, 0.78)
            } else {
                rgba(0x0c, 0x0e, 0x14, 0.58)
            };
            let mist_outer = if light_mode {
                rgba(0xff, 0xff, 0xff, 0.0)
            } else {
                rgba(0x0c, 0x0e, 0x14, 0.0)
            };
            let mist_ink = if light_mode {
                rgba(0x0f, 0x17, 0x2a, 0.88)
            } else {
                rgba(0xf8, 0xfa, 0xfc, 0.94)
            };
            canvas.with_opacity(full_bounds, alpha, || {
                canvas.with_translation(offset_x, offset_y, || {
                    canvas.radial_ellipse(
                        mist_center,
                        body_w * 0.56,
                        body_h * 0.72,
                        mist_inner,
                        mist_outer,
                    )?;
                    canvas.with_font_family(font_family, || {
                        canvas.label_regular(&line, body, font_size - 0.5, mist_ink)
                    })
                })
            })?;
            // 方案 4 点击穿透：不注册鼠标命中区
            Ok(None)
        }

        // ---------- 方案 2：Telegram 无缝对话泡 ----------
        BubbleStyle::Seamless => {
            let dot = active.tone.dot_color(light_mode);
            let dot_space = if dot.is_some() {
                DOT_DIAMETER + DOT_GAP
            } else {
                0.0
            };
            let inner_max_w = (width - SHADOW_PAD_X * 2.0 - BUBBLE_PAD_X * 2.0 - dot_space)
                .clamp(40.0, MAX_TEXT_WIDTH);

            let (measured_w, measured_h) = canvas.with_font_family(font_family, || {
                canvas.measure_paragraph(&active.text, inner_max_w, font_size)
            })?;

            let body_w = (measured_w.ceil() + BUBBLE_PAD_X * 2.0 + dot_space)
                .clamp(56.0, (width - SHADOW_PAD_X * 2.0).max(56.0));
            let body_h = (measured_h.ceil() + BUBBLE_PAD_Y * 2.0)
                .clamp(34.0, (height - SHADOW_PAD_TOP - SHADOW_PAD_BOTTOM).max(34.0));

            let body_left = match tail {
                BubbleTail::TopRight | BubbleTail::BottomRight | BubbleTail::SideRight => {
                    (width - SHADOW_PAD_X - body_w).max(SHADOW_PAD_X)
                }
                _ => SHADOW_PAD_X,
            };
            let body_top = match tail {
                BubbleTail::BottomLeft | BubbleTail::BottomRight => {
                    (height - SHADOW_PAD_BOTTOM - body_h).max(SHADOW_PAD_TOP)
                }
                BubbleTail::SideLeft | BubbleTail::SideRight => ((height - body_h) * 0.5).max(SHADOW_PAD_TOP),
                _ => SHADOW_PAD_TOP,
            };
            let body = D2D_RECT_F {
                left: body_left,
                top: body_top,
                right: body_left + body_w,
                bottom: body_top + body_h,
            };

            let (pivot_x, pivot_y) = match tail {
                BubbleTail::TopLeft => (body.left + 8.0, body.top),
                BubbleTail::TopRight => (body.right - 8.0, body.top),
                BubbleTail::BottomLeft => (body.left + 8.0, body.bottom),
                BubbleTail::BottomRight => (body.right - 8.0, body.bottom),
                BubbleTail::SideLeft => (body.left, body.bottom - 10.0),
                BubbleTail::SideRight => (body.right, body.bottom - 10.0),
                BubbleTail::None => ((body.left + body.right) * 0.5, body.top),
            };

            canvas.with_opacity(full_bounds, alpha, || {
                canvas.with_translation(offset_x, offset_y, || {
                    canvas.with_jelly_transform(pivot_x, pivot_y, scale, scale, 0.0, 0.0, || {
                        canvas.fill_seamless_bubble(body, BUBBLE_RADIUS, tail, fill, shadow)?;

                        if let Some(dot_color) = dot {
                            let cx = body.left + BUBBLE_PAD_X + DOT_DIAMETER * 0.5;
                            let cy = (body.top + body.bottom) * 0.5;
                            canvas.fill_circle(
                                D2D_POINT_2F { x: cx, y: cy },
                                DOT_DIAMETER * 0.5,
                                dot_color,
                            )?;
                        }

                        let text_rect = D2D_RECT_F {
                            left: body.left + BUBBLE_PAD_X + dot_space,
                            top: body.top + ((body_h - measured_h) * 0.5).max(BUBBLE_PAD_Y * 0.5),
                            right: body.right - BUBBLE_PAD_X + 2.0,
                            bottom: body.bottom - BUBBLE_PAD_Y * 0.5,
                        };
                        canvas.with_font_family(font_family, || {
                            canvas.paragraph(&active.text, text_rect, font_size, ink)
                        })?;

                        draw_pause_bar(canvas, body, state.pause_alpha)?;
                        Ok(())
                    })
                })
            })?;

            Ok(Some(body))
        }
    }
}

fn draw_pause_bar(canvas: &Canvas, body: D2D_RECT_F, pause_alpha: f32) -> Result<()> {
    if pause_alpha <= 0.01 {
        return Ok(());
    }
    let bar = D2D_RECT_F {
        left: body.left + 14.0,
        top: body.bottom - 3.5,
        right: (body.right - 14.0).max(body.left + 22.0),
        bottom: body.bottom - 2.0,
    };
    let pause_color = rgba(0x38, 0xbd, 0xf8, 0.85 * pause_alpha);
    canvas.solid_round_rect(
        windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
            rect: bar,
            radiusX: 0.75,
            radiusY: 0.75,
        },
        pause_color,
    )
}

fn estimate_text_box(text: &str, font_size: f32, max_width: f32) -> (f32, usize) {
    let mut total_w = 0.0_f32;
    for ch in text.chars() {
        let w = if ch.is_ascii() {
            font_size * 0.62
        } else {
            font_size * 1.05
        };
        total_w += w;
    }
    let lines = ((total_w / max_width).ceil() as usize).clamp(1, 4);
    let width = total_w.min(max_width).max(font_size * 2.0);
    (width, lines)
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interrupted_bubble_keeps_visible_pixels_until_next_frame() {
        let surface = lumi_render::offscreen::OffscreenSurface::new(240, 96).unwrap();
        let render = |state: &BubbleState, style| {
            let mut pixels = vec![0; 240 * 96 * 4];
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    draw_bubble(
                        canvas,
                        240.0,
                        96.0,
                        state,
                        style,
                        BubbleTail::TopLeft,
                        false,
                        12.5,
                        None,
                    )
                    .map(|_| ())
                })
                .unwrap();
            pixels
        };
        for style in [
            BubbleStyle::Seamless,
            BubbleStyle::LinearBar,
            BubbleStyle::SidePill,
            BubbleStyle::AirMist,
        ] {
            let mut state = BubbleState::default();
            state.show(BubbleRequest::system("蓝牙已连接"));
            state.advance(Duration::from_millis(32));
            let entering = render(&state, style);
            assert!(entering.iter().any(|&v| v > 0));
            assert!(state.dismiss(false));
            assert!(entering == render(&state, style), "关闭首帧发生跳变");
            state.advance(Duration::from_millis(80));
            let exiting = render(&state, style);
            assert!(state.show(BubbleRequest::system("蓝牙已连接")));
            assert!(exiting == render(&state, style), "反向首帧发生跳变");
        }
    }

    #[test]
    fn idle_hover_resumes_only_unread_time() {
        let mut state = BubbleState::default();
        let start = Instant::now();
        state.show_at(BubbleRequest::system("A"), start);
        let hover = start + Duration::from_millis(1584);
        let resume = hover + Duration::from_secs(5);
        assert!(state.set_hovered_at(true, hover));
        assert!(!state.expire_at(resume));
        assert!(state.set_hovered_at(false, resume));
        assert_eq!(state.pending_timeout_ms_at(resume), Some(816));
        let late = resume + Duration::from_millis(800);
        assert!(state.set_hovered_at(true, late));
        assert!(state.set_hovered_at(false, late));
        assert_eq!(state.pending_timeout_ms_at(late), Some(450));
    }

    #[test]
    fn idle_protection_expires_without_frames() {
        for ms in [999, 1000, 1001] {
            let mut state = BubbleState::default();
            let start = Instant::now();
            state.show_at(BubbleRequest::system("A"), start);
            let now = start + Duration::from_millis(ms);
            assert_eq!(
                state.show_at(BubbleRequest::companion("B"), now),
                ms >= 1000
            );
        }
    }

    #[test]
    fn renewal_replaces_payload_and_ignores_early_timer() {
        let mut state = BubbleState::default();
        let start = Instant::now();
        state.show_at(BubbleRequest::system("A").with_copy_text("old"), start);
        let renewed = start + Duration::from_secs(1);
        let request = BubbleRequest::system("A")
            .with_copy_text("new")
            .with_tag("new tag")
            .with_style(BubbleStyle::Seamless);
        assert!(state.show_at(request, renewed));
        assert_eq!(state.active_copy_text(), Some("new"));
        let active = state.active.as_ref().unwrap();
        assert_eq!(active.tag.as_deref(), Some("new tag"));
        assert_eq!(active.style_override, Some(BubbleStyle::Seamless));
        let old_deadline = start + Duration::from_millis(2400);
        assert!(!state.expire_at(old_deadline));
        assert_eq!(state.pending_timeout_ms_at(old_deadline), Some(1000));
        assert!(state.expire_at(renewed + Duration::from_millis(2400)));
    }

    #[test]
    fn bubble_respects_priority_and_clamps_duration() {
        let mut state = BubbleState::default();
        let now = Instant::now();
        assert!(
            state.show_at(
                BubbleRequest::companion("喝口水")
                    .with_priority(ReactionPriority::Ambient)
                    .with_duration_secs(10.0),
                now
            )
        );
        assert_eq!(state.pending_timeout_ms_at(now), Some(3000));

        // 高优可打断低优
        assert!(
            state.show_at(
                BubbleRequest::system("断网了!")
                    .with_priority(ReactionPriority::Alert)
                    .with_duration_secs(0.5),
                now
            )
        );
        assert_eq!(state.active_text(), Some("断网了!"));
        assert_eq!(state.pending_timeout_ms_at(now), Some(1600));

        // 低优不覆盖活跃高优
        assert!(
            !state.show(
                BubbleRequest::companion("低优闲聊").with_priority(ReactionPriority::Ambient)
            )
        );
        assert_eq!(state.active_text(), Some("断网了!"));
    }

    #[test]
    fn hover_freezes_countdown_and_resumes_with_buffer() {
        let mut state = BubbleState::default();
        state.show(BubbleRequest::companion("悬停测试").with_duration_secs(1.6));
        assert!(state.set_hovered(true));
        assert_eq!(state.pending_timeout_ms(), None);

        // 悬停期间推进时间不应过期
        for _ in 0..40 {
            state.advance(Duration::from_millis(50));
        }
        assert!(state.is_visible());

        assert!(state.set_hovered(false));
        assert!(state.pending_timeout_ms().unwrap_or(0) >= 450);
    }

    #[test]
    fn dismiss_exits_cleanly() {
        let mut state = BubbleState::default();
        state.show(BubbleRequest::system("已复制"));
        assert!(state.dismiss(false));
        for _ in 0..10 {
            state.advance(Duration::from_millis(30));
        }
        assert!(!state.is_visible());
    }

    #[test]
    fn arbitration_protects_hovered_and_higher_value_channel_and_reverses_exit_smoothly() {
        let mut state = BubbleState::default();
        // 1. 同优先级下，刚展示的 System 消息不被 Companion 顶掉
        let start = Instant::now();
        assert!(state.show_at(BubbleRequest::system("蓝牙已连接"), start));
        assert!(!state.show_at(BubbleRequest::companion("喝口水吧"), start));
        assert_eq!(state.active_text(), Some("蓝牙已连接"));

        // 超过 1 秒阅读保护期后允许同级更新
        let now = start + Duration::from_millis(1100);
        assert!(state.show_at(BubbleRequest::companion("喝口水吧"), now));
        assert_eq!(state.active_text(), Some("喝口水吧"));

        // 2. 悬停阅读期间，同级不打断，严格更高优先级可打断
        assert!(state.set_hovered_at(true, now));
        assert!(!state.show_at(BubbleRequest::system("同级不抢焦点"), now));
        assert_eq!(state.active_text(), Some("喝口水吧"));
        assert!(state.show_at(
            BubbleRequest::system("电量不足").with_priority(ReactionPriority::Alert),
            now
        ));
        assert_eq!(state.active_text(), Some("电量不足"));

        // 3. 退场中途被打断时从当前可见度无缝反向回弹，不归零跳闪
        for _ in 0..30 {
            state.advance(Duration::from_millis(16));
        }
        assert!(state.dismiss(false));
        state.advance(Duration::from_millis(80));
        let before = state.pose();
        assert!((before.alpha - 0.25).abs() < 0.001);
        assert!(state.show_at(BubbleRequest::system("已恢复充电"), now));
        assert_eq!(state.pose().alpha, before.alpha);
        assert_eq!(state.pose().scale, before.scale);
    }
}
