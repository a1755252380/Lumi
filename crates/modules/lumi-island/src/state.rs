use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
    time::{Duration, Instant},
};

pub(crate) const NOTCH_EAR: f32 = 14.0;
/// 展开态刘海左右反弧边角尺寸（平滑从缩略态 `14px` 放大至 `24px`，增强顶部贴边刘海层次感）。
pub(crate) const EXPANDED_NOTCH_EAR: f32 = 24.0;

pub(crate) const IDLE_SIZE: (f32, f32) = (104.0, 36.0);
pub(crate) const PEEK_SIZE: (f32, f32) = (348.0, 36.0);

pub(crate) const SIDE_BADGE_GAP: f32 = 8.0;
pub(crate) const SIDE_BADGE_SIZE: f32 = 28.0;
pub(crate) const SIDE_BADGE_STEP: f32 = 34.0;

pub(crate) const JELLY_PAD_MAIN: f32 = 40.0;
pub(crate) const JELLY_PAD_CROSS: f32 = 18.0;

use lumi_audio::AudioEndpoint;
use lumi_core::{
    config::{Devices, Island, Quota, RobotCompanionStyle, StandbyIcon, Weather},
    display::to_pixels,
    event::{AudioFlow, DeviceAlertKind, MailboxPreview, MediaProgress, MediaSessionInfo, OtpAlert, PluginIslandCard, QuotaSnapshot, QuotaStatus, WeatherSnapshot, WirelessDevice},
    expressions::Expression,
    spring::{JellySpring, SpringSolver},
};
use lumi_sdk::slots::{PublishedSlot, SalarySnapshot, SlotContent, SlotKey};
use windows::Win32::Foundation::RECT;

use crate::{
    lyrics::{LyricQuery, LyricTimeline, TrackKey},
    mailbox::{MailBody, MailDetail, MailFilter, MailboxState},
    robot::{ReactionPriority, RobotAnimator, RobotMood},
    salary_fx::{SalaryCelebration, SalaryFx},
    slots::SlotScheduler,
    view::IslandHit,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum IslandMode {
    Hidden,
    #[default]
    Idle,
    Peek,
    Expanded,
}

pub use lumi_core::config::IslandPanelSlot as IslandPage;

pub(crate) const MONITOR_PAGE_SIZE: usize = 4;

#[derive(Debug, Clone)]
pub struct IslandToast {
    pub title: String,
    pub detail: String,
    pub expires_at: Instant,
}

pub(crate) enum PanelDetail {
    Notice(IslandToast),
    Mail(MailDetail),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DockEdge {
    Top,
    Bottom,
    Left,
    Right,
}

impl DockEdge {
    pub fn parse(edge: &str) -> Self {
        match edge {
            "bottom" => Self::Bottom,
            "left" => Self::Left,
            "right" => Self::Right,
            _ => Self::Top,
        }
    }
}

/// Frequency for a critically damped spring to reach roughly 98% of its target.
pub fn angular_frequency_for_duration_ms(duration_ms: u32) -> f32 {
    5.83 / (duration_ms.clamp(80, 1000) as f32 / 1000.0)
}

pub(crate) enum StandbyStatus<'a> {
    Empty,
    PluginQuota(f32),
    Device(&'a WirelessDevice),
    Quota(&'a QuotaSnapshot),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PluginTab {
    pub plugin_id: String,
    pub group: String,
    pub title: String,
}

pub struct IslandState {
    mode: IslandMode,
    pub assistant_timer: Option<String>,
    pub(crate) compact_source: IslandMode,
    width: SpringSolver,
    height: SpringSolver,
    expanded_dimensions: [u32; 2],
    expanded_limit: [f32; 2],
    edge: DockEdge,
    notch: bool,
    anchor: JellySpring,
    jelly_skew: JellySpring,
    jelly_stretch: JellySpring,
    jelly_dragging: bool,
    pub robot: RobotAnimator,
    pub(crate) presentation: crate::motion::Presentation,
    companion_mood: Option<RobotMood>,
    pub gaze: [f32; 2],
    pub audio_energy: f32,
    music_pulse: f32,
    pub media: Option<MediaSessionInfo>,
    pub(crate) previous_lyric: Option<String>,
    pub audio_shortcuts: [String; 2],
    pub render_devices: Vec<AudioEndpoint>,
    pub capture_devices: Vec<AudioEndpoint>,
    pub toast: Option<IslandToast>,
    pub(crate) slot_icons: BTreeMap<SlotKey, Arc<lumi_core::event::ArtworkBitmap>>,
    pub(crate) badge_phase: f32,
    pub(crate) recent_toasts: std::collections::VecDeque<IslandToast>,
    pub(crate) wireless_devices: Vec<WirelessDevice>,
    pub(crate) otp: Option<(OtpAlert, Instant)>,
    pub weather_enabled: bool,
    pub weather_daily_tab: bool,
    weather_page: usize,
    weather_page_offset: SpringSolver,
    weather_seg_pos: SpringSolver,
    quota_seg_pos: SpringSolver,
    local_drag_dx: f32,
    pub weather_fahrenheit: bool,
    pub weather_wind_kmh: bool,
    pub weather_show_aqi: bool,
    pub(crate) salary: Option<SalarySnapshot>,
    salary_generation: Option<u64>,
    pub(crate) salary_fx: SalaryFx,
    pub(crate) show_weather_tab: bool,
    pub weather: Option<WeatherSnapshot>,
    last_weather_face: Option<Expression>,
    show_extensions_tab: bool,
    expanded_slots: Vec<IslandPage>,
    pub slots: SlotScheduler,
    pub blank_slot_preview: bool,
    last_slot_reaction: Option<Expression>,
    pub show_lyric_controls: bool,
    pub(crate) quota: Vec<QuotaSnapshot>,
    pub(crate) quota_page: usize,
    remembered_quota_account: Option<(String, String)>,
    pub wireless_panel: bool,
    pub workspace_clipboard: bool,
    pub workspace: lumi_core::event::WorkspacePreview,
    pub(crate) shelf_drop_reaction: bool,
    pub show_quota_tab: bool,
    pub(crate) compare_quota_windows: bool,
    pub(crate) companion_shelf: bool,
    pub(crate) island_icon_nav: bool,
    quick_music_controls: bool,
    pub quota_show_remaining: bool,
    pub show_device_tab: bool,
    pub show_standby_devices: bool,
    standby_icons: [Vec<StandbyIcon>; 2],
    pub(crate) compact_font_size: u32,
    pub(crate) robot_padding_left: u32,
    pub(crate) robot_padding_right: u32,
    pub quota_enabled: bool,
    pub devices_enabled: bool,
    pub device_show_offline: bool,
    pub device_show_earbuds_detail: bool,
    pub device_order: Vec<String>,
    pub(crate) device_page: usize,
    pub(crate) device_filter: usize,
    pub(crate) plugin_cards: Vec<PluginIslandCard>,
    pub(crate) plugin_page: usize,
    pub hovered_hit: Option<IslandHit>,
    pub mini_bars: [f32; 8],
    pub(crate) wave_bars: [f32; 5],
    wave_phase: f32,
    wave_peak: f32,
    prev_media_accent: Option<[u8; 3]>,
    media_accent_blend: f32,
    last_music_paused_at: Option<Instant>,
    pub light_mode: bool,
    theme_sweep: Option<(bool, f32)>,
    pub show_peek_lyrics: bool,
    pub show_panel_lyrics: bool,
    switch_to_music_when_expanded: bool,
    lyrics_enabled: bool,
    lyric_offset_ms: i32,
    lyric_sample: Option<lumi_core::lyrics::LyricSample>,
    pub progress: Option<MediaProgress>,
    seek_preview: Option<f32>,
    pending_seek: Option<MediaProgress>,
    use_local_seek_position: bool,
    local_elapsed: Duration,
    local_started_at: Option<Instant>,
    timeline: Option<Arc<LyricTimeline>>,
    active_lyric: Option<String>,
    active_prev_lyric: Option<String>,
    outgoing_lyric: Option<String>,
    outgoing_prev_lyric: Option<String>,
    lyric_anim: SpringSolver,
    hover_allowed: bool,
    edge_reveal: bool,
    peek_blocked: bool,
    click_expanded: bool,
    panel_page: usize,
    plugin_tabs: Vec<PluginTab>,
    pub(crate) plugin_tab_row: usize,
    pub(crate) panel_detail: Option<PanelDetail>,
    pub(crate) mailbox: MailboxState,
    page_offset: SpringSolver,
    dock_indicator: SpringSolver,
    dock_bounce: f32,
    panel_enter_progress: f32,
    panel_enter_dir: f32,
    page_swiping: bool,
    music_ambient_alpha: f32,
    last_wheel_switch: Option<Instant>,
    slide_source: Option<usize>,
    show_idle: bool,
    pointer_inside: bool,
    hover_deadline: Option<Instant>,
    leave_grace: Duration,
    pages: [usize; 2],
    companion_style: RobotCompanionStyle,
    chorus_energy_secs: f32,
    music_cadence_secs: f32,
    music_cadence_step: usize,
    track_change_step: usize,
    last_singing_at: Option<Instant>,
    track_skip_times: VecDeque<Instant>,
    salary_milestone: Option<u64>,
    salary_offwork_pending: bool,
    salary_reactions: bool,
    pub(crate) salary_title: String,
    pub(crate) companion_device_limit: usize,
    pub face_skin: String,
    fullscreen_since: Option<Instant>,
    last_clipboard_top: Option<String>,
    last_volume_pct: Option<u8>,
}

impl IslandState {
    pub fn new(config: &Island) -> Self {
        let edge = DockEdge::parse(&config.edge);
        let notch = config.style == "notch";
        let ear = if notch && edge == DockEdge::Top && config.show_idle {
            2.0 * NOTCH_EAR
        } else {
            0.0
        };
        let idle_width = 76.0 + config.robot_padding_left as f32 + config.robot_padding_right as f32;
        let (width, height) = if config.show_idle {
            (idle_width + ear, IDLE_SIZE.1)
        } else {
            (60.0, 3.5)
        };
        let quota = Quota::default();
        let devices = Devices::default();
        let mut state = Self {
            mode: IslandMode::Idle,
            assistant_timer: None,
            compact_source: IslandMode::Idle,
            width: SpringSolver::new(width, 23.0, 8.0),
            height: SpringSolver::new(height, 23.0, 8.0),
            expanded_dimensions: config.expanded_dimensions(),
            expanded_limit: [f32::INFINITY; 2],
            edge,
            notch,
            anchor: JellySpring::new(0.5, 20.0, 0.72, 0.0004),
            jelly_skew: JellySpring::new(0.0, 21.0, 0.46, 0.001),
            jelly_stretch: JellySpring::new(0.0, 23.0, 0.48, 0.001),
            jelly_dragging: false,
            robot: RobotAnimator::default(),
            presentation: Default::default(),
            companion_mood: None,
            gaze: [0.0; 2],
            audio_energy: 0.0,
            music_pulse: 0.0,
            media: None,
            previous_lyric: None,
            audio_shortcuts: ["Alt+1".into(), "Alt+2".into()],
            render_devices: Vec::new(),
            capture_devices: Vec::new(),
            toast: None,
            slot_icons: BTreeMap::new(),
            badge_phase: 0.0,
            recent_toasts: std::collections::VecDeque::new(),
            wireless_devices: Vec::new(),
            otp: None,
            weather_enabled: true,
            weather_daily_tab: false,
            weather_page: 0,
            weather_page_offset: SpringSolver::new(0.0, 22.0, 0.004),
            weather_seg_pos: SpringSolver::new(0.0, 24.0, 0.003),
            quota_seg_pos: SpringSolver::new(0.0, 24.0, 0.003),
            local_drag_dx: 0.0,
            weather_fahrenheit: false,
            weather_wind_kmh: false,
            weather_show_aqi: true,
            salary: None,
            salary_generation: None,
            salary_fx: SalaryFx::default(),
            show_weather_tab: config.show_overview_tab,
            weather: None,
            last_weather_face: None,
            show_extensions_tab: config.show_overview_tab,
            expanded_slots: config.expanded_slot_order(),
            slots: SlotScheduler::default(),
            blank_slot_preview: false,
            last_slot_reaction: None,
            show_lyric_controls: false,
            quota: Vec::new(),
            quota_page: 0,
            remembered_quota_account: load_remembered_quota(),
            wireless_panel: false,
            workspace_clipboard: false,
            shelf_drop_reaction: false,
            workspace: Default::default(),
            show_quota_tab: config.show_quota_tab,
            compare_quota_windows: config.compare_quota_windows,
            companion_shelf: config.companion_shelf,
            island_icon_nav: config.island_icon_nav,
            quick_music_controls: config.quick_music_controls,
            quota_show_remaining: true,
            show_device_tab: config.show_device_tab,
            show_standby_devices: config.show_standby_devices,
            standby_icons: config.standby_icons.clone(),
            compact_font_size: config.compact_font_size,
            robot_padding_left: config.robot_padding_left,
            robot_padding_right: config.robot_padding_right,
            quota_enabled: quota.enabled,
            devices_enabled: devices.enabled,
            device_show_offline: devices.show_offline_devices,
            device_show_earbuds_detail: devices.show_earbuds_detail,
            device_order: devices.device_order.clone(),
            device_page: 0,
            device_filter: usize::from(!devices.show_offline_devices),
            plugin_cards: Vec::new(),
            plugin_page: 0,
            hovered_hit: None,
            mini_bars: [0.0; 8],
            wave_bars: [0.0; 5],
            wave_phase: 0.0,
            wave_peak: 0.28,
            prev_media_accent: None,
            media_accent_blend: 1.0,
            last_music_paused_at: None,
            light_mode: false,
            theme_sweep: None,
            show_peek_lyrics: true,
            show_panel_lyrics: true,
            switch_to_music_when_expanded: config.switch_to_music_when_expanded,
            lyrics_enabled: config.show_lyrics,
            lyric_offset_ms: 0,
            lyric_sample: None,
            progress: None,
            seek_preview: None,
            pending_seek: None,
            use_local_seek_position: false,
            local_elapsed: Duration::ZERO,
            local_started_at: None,
            timeline: None,
            active_lyric: None,
            active_prev_lyric: None,
            outgoing_lyric: None,
            outgoing_prev_lyric: None,
            lyric_anim: Self::lyric_spring(1.0),
            hover_allowed: true,
            edge_reveal: false,
            peek_blocked: false,
            click_expanded: false,
            panel_page: 0,
            plugin_tabs: Vec::new(),
            plugin_tab_row: 0,
            panel_detail: None,
            mailbox: MailboxState::default(),
            slide_source: None,
            page_offset: SpringSolver::new(0.0, 20.0, 0.004),
            dock_indicator: SpringSolver::new(0.0, 22.0, 0.003),
            dock_bounce: 1.0,
            panel_enter_progress: 1.0,
            panel_enter_dir: 1.0,
            page_swiping: false,
            music_ambient_alpha: 0.0,
            last_wheel_switch: None,
            show_idle: config.show_idle,
            pointer_inside: false,
            hover_deadline: None,
            leave_grace: Duration::ZERO,
            pages: [0; 2],
            companion_style: config.companion_style(),
            chorus_energy_secs: 0.0,
            music_cadence_secs: 0.0,
            music_cadence_step: 0,
            track_change_step: 0,
            last_singing_at: None,
            track_skip_times: VecDeque::new(),
            salary_milestone: None,
            salary_offwork_pending: false,
            salary_reactions: config.salary_reactions,
            salary_title: String::new(),
            companion_device_limit: config.companion_device_limit.clamp(1, 4) as usize,
            face_skin: config.face_skin.clone(),
            fullscreen_since: None,
            last_clipboard_top: None,
            last_volume_pct: None,
        };
        state.apply_timing(config);
        state
    }

    pub fn apply_timing(&mut self, config: &Island) {
        self.switch_to_music_when_expanded = config.switch_to_music_when_expanded;
        self.compare_quota_windows = config.compare_quota_windows;
        self.companion_shelf = config.companion_shelf;
        self.island_icon_nav = config.island_icon_nav;
        if self.quick_music_controls != config.quick_music_controls {
            self.quick_music_controls = config.quick_music_controls;
            if self.mode == IslandMode::Peek {
                self.pointer_inside = false;
                self.hover_deadline = None;
                self.update_ambient_mode();
            }
        }
        self.companion_device_limit = config.companion_device_limit.clamp(1, 4) as usize;
        self.face_skin = config.face_skin.clone();
        if self.salary_reactions != config.salary_reactions || self.companion_style != config.companion_style() {
            self.salary_milestone = None;
            self.salary_offwork_pending = false;
        }
        self.salary_reactions = config.salary_reactions;
        self.companion_style = config.companion_style();
        self.robot.configure(config);
        if !config.robot_expressions || !config.robot_companionship || self.companion_style == RobotCompanionStyle::Quiet {
            self.companion_mood = None;
        }
        let frequency = angular_frequency_for_duration_ms(config.expand_duration_ms);
        self.width.set_angular_frequency(frequency);
        self.height.set_angular_frequency(frequency);
        self.page_offset.set_angular_frequency(frequency);
        self.weather_page_offset.set_angular_frequency(frequency);
        let grace = Duration::from_millis(u64::from(config.leave_grace_ms));
        if !self.pointer_inside && self.mode == IslandMode::Expanded
            && let Some(deadline) = self.hover_deadline
        {
            self.hover_deadline = deadline.checked_sub(self.leave_grace).map(|left| left + grace);
        }
        self.leave_grace = grace;
        if self.show_idle != config.show_idle {
            self.show_idle = config.show_idle;
            self.retarget_size();
        }
    }

    pub fn apply_hover_dwell(&mut self, previous_ms: u32, current_ms: u32) {
        if self.pointer_inside && self.mode != IslandMode::Expanded
            && let Some(deadline) = self.hover_deadline
        {
            let previous = Duration::from_millis(u64::from(previous_ms));
            let current = Duration::from_millis(u64::from(current_ms));
            self.hover_deadline = deadline.checked_sub(previous).map(|entered| entered + current);
        }
    }

    pub fn mode(&self) -> IslandMode {
        self.mode
    }

    pub fn edge(&self) -> DockEdge {
        self.edge
    }

    pub(crate) fn has_top_notch(&self) -> bool {
        self.notch && self.edge == DockEdge::Top
    }

    pub fn set_dock(&mut self, edge: DockEdge, style: &str) {
        let notch = style == "notch";
        if self.edge == edge && self.notch == notch {
            return;
        }
        self.edge = edge;
        self.notch = notch;
        self.set_mode(self.mode);
    }

    pub fn edge_anchor(&self) -> f32 {
        self.anchor.position().clamp(0.0, 1.0)
    }

    pub fn reset_edge_anchor(&mut self) {
        self.anchor.snap(0.5);
    }

    pub fn begin_drag(&mut self) {
        self.jelly_dragging = true;
        self.hover_deadline = None;
        self.hovered_hit = None;
        self.jelly_stretch.impulse(-0.40);
    }

    pub fn drag_move(
        &mut self,
        edge: DockEdge,
        style: &str,
        target_anchor: f32,
        v_tan_dips: f32,
        snap_anchor: bool,
    ) {
        let edge_changed = self.edge != edge || self.notch != (style == "notch");
        if edge_changed {
            self.set_dock(edge, style);
        }
        let clamped = target_anchor.clamp(0.0, 1.0);
        if snap_anchor || edge_changed {
            self.anchor.snap(clamped);
        } else {
            self.anchor.target(clamped);
        }
        let target_skew = -0.15 * (v_tan_dips / 780.0).tanh();
        let target_stretch = 0.095 * (v_tan_dips.abs() / 960.0).tanh();
        self.jelly_skew.target(target_skew);
        self.jelly_stretch.target(target_stretch);
    }

    pub fn bounce_edge_wall(&mut self, direction: f32, speed_dips: f32) {
        let stretch_hit = (speed_dips / 600.0).clamp(0.15, 0.95) * 1.0;
        let skew_hit = (speed_dips / 720.0).clamp(0.12, 0.85) * 0.95;
        self.jelly_stretch.impulse(-stretch_hit);
        self.jelly_skew.impulse(direction.signum() * skew_hit);
    }

    pub fn end_drag(
        &mut self,
        edge: DockEdge,
        style: &str,
        final_anchor: f32,
        release_v_tan_dips: f32,
        edge_span_dips: f32,
    ) {
        self.jelly_dragging = false;
        let edge_changed = self.edge != edge || self.notch != (style == "notch");
        if edge_changed {
            self.set_dock(edge, style);
        }
        let inertia = (release_v_tan_dips * 0.036) / edge_span_dips.max(200.0);
        let mut target = (final_anchor + inertia).clamp(0.0, 1.0);
        if (target - 0.5).abs() < 0.012 && release_v_tan_dips.abs() < 450.0 {
            target = 0.5;
        }
        if edge_changed {
            self.anchor.snap(target);
        } else {
            self.anchor.target(target);
        }
        self.jelly_skew.target(0.0);
        self.jelly_stretch.target(0.0);
        let speed_factor = (release_v_tan_dips / 780.0).clamp(-1.2, 1.2);
        self.jelly_skew.impulse(speed_factor * 1.45);
        let squash = (release_v_tan_dips.abs() / 780.0).clamp(0.20, 1.1) * 1.2;
        self.jelly_stretch.impulse(-squash);
    }

    pub fn cancel_drag(&mut self) {
        self.jelly_dragging = false;
        self.jelly_skew.target(0.0);
        self.jelly_stretch.target(0.0);
    }

    pub fn is_jelly_active(&self) -> bool {
        self.jelly_dragging
            || self.jelly_skew.is_active()
            || self.jelly_stretch.is_active()
            || self.anchor.is_active()
    }

    pub(crate) fn surface_padding_dips(&self) -> (f32, f32, f32, f32) {
        // The base surface includes the soft shadow. The dragged surface also
        // accommodates the wider jelly deformation.
        let attached = if self.notch { 0.0 } else { 10.0 };
        if self.is_jelly_active() {
            return match self.edge {
                DockEdge::Top => (JELLY_PAD_MAIN, attached, JELLY_PAD_MAIN, 26.0),
                DockEdge::Bottom => (JELLY_PAD_MAIN, JELLY_PAD_CROSS, JELLY_PAD_MAIN, attached),
                DockEdge::Left => (attached, JELLY_PAD_MAIN, JELLY_PAD_CROSS, JELLY_PAD_MAIN),
                DockEdge::Right => (JELLY_PAD_CROSS, JELLY_PAD_MAIN, attached, JELLY_PAD_MAIN),
            };
        }
        match self.edge {
            DockEdge::Top => (10.0, attached, 10.0, 20.0),
            DockEdge::Bottom => (10.0, 10.0, 10.0, attached),
            DockEdge::Left => (attached, 10.0, 10.0, 20.0),
            DockEdge::Right => (10.0, 10.0, attached, 20.0),
        }
    }

    pub(crate) fn jelly_transform_params(
        &self,
        width: f32,
        height: f32,
    ) -> Option<(f32, f32, f32, f32, f32, f32)> {
        let raw_skew = self.jelly_skew.position().clamp(-0.18, 0.18);
        let stretch = self.jelly_stretch.position().clamp(-0.09, 0.12);
        if raw_skew.abs() < 1e-4 && stretch.abs() < 1e-4 {
            return None;
        }
        let main_scale = 1.0 + stretch;
        let cross_scale = (1.0 / main_scale.sqrt()).clamp(0.90, 1.10);
        Some(match self.edge {
            DockEdge::Top => {
                let skew = raw_skew * (40.0 / height.max(29.0)).clamp(0.32, 1.0);
                (width / 2.0, 0.0, main_scale, cross_scale, skew, 0.0)
            }
            DockEdge::Bottom => {
                let skew = -raw_skew * (40.0 / height.max(29.0)).clamp(0.32, 1.0);
                (width / 2.0, height, main_scale, cross_scale, skew, 0.0)
            }
            DockEdge::Left => {
                let skew = raw_skew * (40.0 / width.max(29.0)).clamp(0.32, 1.0);
                (0.0, height / 2.0, cross_scale, main_scale, 0.0, skew)
            }
            DockEdge::Right => {
                let skew = -raw_skew * (40.0 / width.max(29.0)).clamp(0.32, 1.0);
                (width, height / 2.0, cross_scale, main_scale, 0.0, skew)
            }
        })
    }

    pub fn set_mode(&mut self, mode: IslandMode) {
        if self.mode != mode {
            if matches!(mode, IslandMode::Idle | IslandMode::Peek) {
                self.compact_source = mode;
            } else if matches!(self.mode, IslandMode::Idle | IslandMode::Peek) {
                self.compact_source = self.mode;
            }
            self.mode = mode;
            self.hovered_hit = None;
            if mode == IslandMode::Expanded {
                self.snap_quota_seg();
                self.weather_seg_pos
                    .snap(if self.weather_daily_tab { 1.0 } else { 0.0 });
                if self.current_page() == IslandPage::Companion && self.salary.is_some() {
                    self.salary_fx.trigger_shimmer();
                    self.salary_fx.odometer.trigger_pop();
                }
            }
        }
        if mode != IslandMode::Expanded {
            self.close_panel_detail();
            self.click_expanded = false;
            self.shelf_drop_reaction = false;
            self.cancel_seek();
            self.page_offset.snap(self.panel_page as f32);
        }
        self.retarget_size();
    }

    fn retarget_size(&mut self) {
        let (width, height) = self.target_size_dips();
        self.width.target(width);
        self.height.target(height);
    }

    pub fn panel_page(&self) -> usize {
        self.panel_page
    }

    fn lyric_spring(progress: f32) -> SpringSolver {
        SpringSolver::new(progress, 18.0, 0.005)
    }

    fn reset_lyric_transition(&mut self) {
        self.active_lyric = None;
        self.active_prev_lyric = None;
        self.outgoing_lyric = None;
        self.outgoing_prev_lyric = None;
        self.lyric_anim = Self::lyric_spring(1.0);
    }

    pub fn sync_lyric_transition(&mut self, config: &Island) -> bool {
        if !config.show_lyrics {
            if self.active_lyric.is_some() || self.outgoing_lyric.is_some() {
                self.reset_lyric_transition();
            }
            return false;
        }
        let (prev, current, _) = self.panel_lyrics();
        let next_cur = current.map(str::to_owned);
        let next_prev = prev.map(str::to_owned);
        if self.active_lyric == next_cur {
            self.active_prev_lyric = next_prev;
            return false;
        }
        let prev_cur = std::mem::replace(&mut self.active_lyric, next_cur);
        let prev_top = std::mem::replace(&mut self.active_prev_lyric, next_prev);
        if self.is_scrubbing() || prev_cur.is_none() || self.active_lyric.is_none() {
            self.outgoing_lyric = None;
            self.outgoing_prev_lyric = None;
            self.lyric_anim = Self::lyric_spring(1.0);
            return false;
        }
        self.outgoing_lyric = prev_cur;
        self.outgoing_prev_lyric = prev_top;
        self.lyric_anim = Self::lyric_spring(0.0);
        self.lyric_anim.target(1.0);
        true
    }

    pub(crate) fn lyric_transition(&self) -> (f32, Option<&str>, Option<&str>) {
        (
            self.lyric_anim.position().clamp(0.0, 1.0),
            self.outgoing_lyric.as_deref(),
            self.outgoing_prev_lyric.as_deref(),
        )
    }

    pub fn sync_monitor_settings(
        &mut self, island: &Island, quota: &Quota, devices: &Devices, weather: &Weather,
    ) {
        let slots = island.expanded_slot_order();
        let show_weather = island.show_overview_tab && weather.show_in_island;
        let tabs_changed = self.show_quota_tab != island.show_quota_tab
            || self.show_weather_tab != show_weather
            || self.show_extensions_tab != island.show_overview_tab
            || self.expanded_slots != slots;
        let selected = self.current_page();
        let plugin_tab = self.plugin_tab(self.panel_page).cloned();
        self.expanded_slots = slots;
        self.weather_enabled = weather.enabled;
        self.weather_fahrenheit = weather.uses_fahrenheit();
        self.weather_wind_kmh = weather.uses_kmh();
        self.weather_show_aqi = weather.enable_aqi;
        self.show_weather_tab = show_weather;
        if !weather.enabled {
            self.weather = None;
        }
        self.show_extensions_tab = island.show_overview_tab;
        self.update_ambient_mode();
        self.show_quota_tab = island.show_quota_tab;
        self.show_device_tab = island.show_device_tab;
        self.show_standby_devices = island.show_standby_devices;
        self.standby_icons.clone_from(&island.standby_icons);
        self.compact_font_size = island.compact_font_size;
        self.robot_padding_left = island.robot_padding_left;
        self.robot_padding_right = island.robot_padding_right;
        self.quota_enabled = quota.enabled;
        self.quota_show_remaining = quota.show_remaining;
        self.devices_enabled = devices.enabled;
        self.device_show_earbuds_detail = devices.show_earbuds_detail;
        if self.device_order != devices.device_order {
            self.device_order.clone_from(&devices.device_order);
            lumi_core::config::sort_wireless_devices_by_order(
                &mut self.wireless_devices,
                &self.device_order,
            );
        }
        if self.device_show_offline != devices.show_offline_devices {
            self.device_show_offline = devices.show_offline_devices;
            self.set_device_filter(usize::from(!devices.show_offline_devices));
        }
        if tabs_changed {
            self.restore_tab(selected, plugin_tab.as_ref());
        }
        self.hovered_hit = None;
        self.retarget_size();
    }

    pub fn update_weather(&mut self, snapshot: WeatherSnapshot) -> bool {
        if !self.weather_enabled || self.weather.as_ref() == Some(&snapshot) {
            return false;
        }
        let next_face = weather_expression(&snapshot);
        let face_changed = next_face.is_some() && next_face != self.last_weather_face;
        self.weather = Some(snapshot);
        if let Some(expr) = next_face {
            self.last_weather_face = Some(expr);
            if face_changed && self.companion_style != RobotCompanionStyle::Quiet {
                self.robot.react_with_priority(expr, 2.8, ReactionPriority::Ambient);
            }
        }
        self.mode == IslandMode::Expanded && self.current_page() == IslandPage::Weather
    }

    pub fn current_weather_expression(&self) -> Option<Expression> {
        self.weather.as_ref().and_then(weather_expression)
    }

    pub fn compact_slot(&self) -> Option<&lumi_sdk::slots::PublishedSlot> {
        if self.otp.is_some() || self.toast.is_some()
            || self.media.as_ref().is_some_and(|media| media.is_playing)
        {
            return None;
        }
        self.slots.compact_item()
    }

    pub fn replace_slot_icons(&mut self, icons: BTreeMap<SlotKey, Arc<lumi_core::event::ArtworkBitmap>>) -> bool {
        if self.slot_icons == icons {
            return false;
        }
        self.slot_icons = icons;
        true
    }

    pub(crate) fn side_badges(&self) -> impl Iterator<Item = &PublishedSlot> {
        self.slots.on_surface(lumi_sdk::SlotSurface::NotchSide).filter(|item| {
            self.edge == DockEdge::Top && self.mode != IslandMode::Hidden
                && self.presentation.squeeze.is_none() && matches!(item.content, SlotContent::Badge(_))
        })
    }

    fn badge_pulsing(&self) -> bool {
        self.robot.motion_enabled() && self.side_badges().any(|item| {
            matches!(&item.content, SlotContent::Badge(badge) if badge.pulse)
        })
    }

    pub fn replace_slots(&mut self, mut items: Vec<PublishedSlot>, now: Instant) -> bool {
        let mut salary = None;
        let mut title = String::new();
        items.retain(|item| {
            if item.key.plugin_id == "salary" && item.key.address.slot_id == "summary"
                && item.key.address.item_id == "salary"
            {
                let snapshot = match &item.content {
                    SlotContent::Salary(snapshot) => Some(snapshot.clone()),
                    SlotContent::Metric(metric) => Some(SalarySnapshot {
                        amount: metric.value,
                        rate: metric.rate.as_ref().map_or(0.0, |rate| rate.value),
                        progress: metric.progress.unwrap_or(0.0),
                        status: metric.detail.clone(),
                        per_minute: metric.rate.as_ref().is_some_and(|rate| rate.interval_seconds == 60),
                        show_compact: metric.show_compact,
                        config_revision: metric.revision,
                    }),
                    _ => None,
                };
                if let Some(snapshot) = snapshot {
                    title = item.content.title().to_owned();
                    salary = Some((item.key.generation, snapshot));
                    return false;
                }
            }
            true
        });
        let title_changed = self.salary_title != title;
        self.salary_title = title;
        let salary_changed = self.update_salary(salary) || title_changed;
        let changed = self.slots.replace(items, now);
        if changed {
            self.update_plugin_tabs();
            let reaction = self.slots.ambient_reaction();
            let next = self.current_slot_expression();
            if let Some(expr) = next
                && self.last_slot_reaction != next
                && self.companion_style != RobotCompanionStyle::Quiet
            {
                let (duration, priority) = match reaction {
                    Some(lumi_sdk::slots::AmbientReaction::Boss) => (1.8, ReactionPriority::Alert),
                    Some(lumi_sdk::slots::AmbientReaction::Wary) => (2.4, ReactionPriority::Event),
                    Some(lumi_sdk::slots::AmbientReaction::Working) => (4.5, ReactionPriority::Event),
                    Some(lumi_sdk::slots::AmbientReaction::Relieved) => (2.6, ReactionPriority::Event),
                    _ => (2.8, ReactionPriority::Ambient),
                };
                self.robot.react_with_priority(expr, duration, priority);
            }
            self.last_slot_reaction = next;
            self.update_ambient_mode();
        }
        changed || salary_changed
    }

    pub fn current_slot_expression(&self) -> Option<Expression> {
        use lumi_sdk::slots::AmbientReaction;
        let reaction = self.slots.ambient_reaction()?;
        if self.mode != IslandMode::Expanded && !reaction.allows_compact_reaction() {
            return None;
        }
        Some(match reaction {
            AmbientReaction::Thunder => Expression::Thunder,
            AmbientReaction::Snow => Expression::Snow,
            AmbientReaction::Hot => Expression::Hot,
            AmbientReaction::Cold => Expression::Cold,
            AmbientReaction::Rainy => Expression::Rainy,
            AmbientReaction::Night => Expression::Night,
            AmbientReaction::Sunny => Expression::Sunny,
            AmbientReaction::Watching => Expression::Watching,
            AmbientReaction::Slacking => Expression::Slacking,
            AmbientReaction::Wary => Expression::Wary,
            AmbientReaction::Boss => Expression::Boss,
            AmbientReaction::Working => Expression::Working,
            AmbientReaction::Relieved => Expression::Relieved,
            AmbientReaction::Sleepy => Expression::Sleepy,
        })
    }

    pub fn tick_slots(&mut self, now: Instant) {
        self.slots.tick(now);
        self.update_plugin_tabs();
        self.update_ambient_mode();
    }

    pub fn visible_pages(&self) -> Vec<IslandPage> {
        self.pages_iter().chain(self.plugin_tabs.iter().map(|_| IslandPage::Extensions)).collect()
    }

    pub(crate) fn plugin_tab(&self, page: usize) -> Option<&PluginTab> {
        self.plugin_tabs.get(page.checked_sub(self.pages_iter().count())?)
    }

    pub(crate) fn plugin_tab_items(&self, page: usize) -> impl Iterator<Item = &PublishedSlot> {
        let tab = self.plugin_tab(page);
        self.slots.on_surface(lumi_sdk::SlotSurface::PanelTab).filter(move |item| {
            item.spec.surface.is_some() && tab.is_some_and(|tab| {
                item.key.plugin_id == tab.plugin_id && item.spec.group == tab.group
            })
        })
    }

    fn update_plugin_tabs(&mut self) {
        let mut seen = std::collections::BTreeSet::new();
        let next: Vec<_> = self.slots.on_surface(lumi_sdk::SlotSurface::PanelTab)
            .filter(|item| item.spec.surface.is_some())
            .filter(|item| seen.insert((&item.key.plugin_id, &item.spec.group)))
            .map(|item| PluginTab {
                plugin_id: item.key.plugin_id.clone(),
                group: item.spec.group.clone(),
                title: item.spec.tab_title.clone().unwrap_or_else(|| item.spec.group.clone()),
            })
            .collect();
        if self.plugin_tabs != next {
            let selected = self.current_page();
            let plugin_tab = self.plugin_tab(self.panel_page).cloned();
            self.slots.launcher_tabs = next.len();
            self.plugin_tabs = next;
            self.restore_tab(selected, plugin_tab.as_ref());
        }
    }

    fn restore_tab(&mut self, page: IslandPage, selected: Option<&PluginTab>) {
        let dynamic = selected.and_then(|selected| {
            self.plugin_tabs.iter().position(|tab| tab.plugin_id == selected.plugin_id && tab.group == selected.group)
        });
        let builtin = self.pages_iter().position(|visible| visible == page);
        self.panel_page = dynamic.map(|index| self.pages_iter().count() + index)
            .or(builtin).unwrap_or(0);
        self.page_offset.snap(self.panel_page as f32);
        self.dock_indicator.snap(self.panel_page as f32);
        self.snap_quota_seg();
    }

    fn pages_iter(&self) -> impl Iterator<Item = IslandPage> {
        self.expanded_slots.iter().copied().filter(|page| match page {
            IslandPage::Weather => self.show_weather_tab,
            IslandPage::Quota => self.show_quota_tab,
            IslandPage::Extensions => self.show_extensions_tab,
            _ => true,
        })
    }

    pub fn page_count(&self) -> usize {
        self.pages_iter().count() + self.plugin_tabs.len()
    }

    pub fn current_page(&self) -> IslandPage {
        if self.plugin_tab(self.panel_page).is_some() {
            IslandPage::Extensions
        } else {
            self.pages_iter().nth(self.panel_page).unwrap_or(IslandPage::Mail)
        }
    }

    pub fn select_page(&mut self, page: IslandPage) {
        // 搭子文件摘要直达置物架，普通页签切换仍记住剪贴板子页。
        if page == IslandPage::Workspace && self.current_page() == IslandPage::Companion {
            self.workspace_clipboard = false;
        }
        let index = self.pages_iter().position(|visible| visible == page);
        if let Some(index) = index {
            self.select_panel_page(index);
        }
    }

    pub fn page_offset(&self) -> f32 {
        self.page_offset.position().clamp(0.0, (self.page_count() - 1) as f32)
    }

    /// 底部 Dock 滑动高亮胶囊的连续目标位置。
    pub(crate) fn dock_indicator_pos(&self) -> f32 {
        self.dock_indicator.position()
    }

    /// 底部 Dock 激活图标回弹进度（`0.0..=1.0`，`1.0` 为静止）。
    pub(crate) fn dock_bounce_progress(&self) -> f32 {
        self.dock_bounce
    }

    /// 展开面板内容切换时的水平位移淡入进度与方向（`+1.0` 向右进入，`-1.0` 向左进入）。
    pub(crate) fn panel_enter_transition(&self) -> (f32, f32) {
        (self.panel_enter_progress, self.panel_enter_dir)
    }

    pub(crate) fn is_page_swiping(&self) -> bool {
        self.page_swiping
    }

    /// 音乐板块全岛氛围光当前不透明度（`0.0..=1.0`）。
    pub(crate) fn music_ambient_alpha(&self) -> f32 {
        self.music_ambient_alpha
    }

    /// 带 `250ms` 防抖冷却的滚轮/横滑切板块入口，避免连续滚动跳过多页或干扰列表滚动。
    pub fn try_wheel_switch_panel(&mut self, forward: bool, now: Instant) -> bool {
        const COOLDOWN: Duration = Duration::from_millis(250);
        if self
            .last_wheel_switch
            .is_some_and(|prev| now.saturating_duration_since(prev) < COOLDOWN)
        {
            return false;
        }
        self.last_wheel_switch = Some(now);
        self.set_panel_page(forward);
        true
    }

    pub fn weather_page(&self) -> usize {
        self.weather_page.min(1)
    }

    pub fn weather_page_offset(&self) -> f32 {
        self.weather_page_offset.position().clamp(0.0, 1.0)
    }

    pub fn set_weather_page(&mut self, page: usize) {
        let target = page.min(1);
        self.weather_page = target;
        self.weather_page_offset.target(target as f32);
        self.hovered_hit = None;
    }

    pub(crate) fn weather_seg_pos(&self) -> f32 {
        self.weather_seg_pos.position()
    }

    pub(crate) fn quota_seg_pos(&self) -> f32 {
        self.quota_seg_pos.position()
    }

    pub(crate) fn is_quota_seg_animating(&self) -> bool {
        self.quota_seg_pos.is_active()
    }

    fn snap_quota_seg(&mut self) {
        let accounts = self.unique_quota_account_indices();
        let slot = self.current_quota_account_slot(&accounts);
        self.quota_seg_pos.snap((slot % 4) as f32);
    }

    fn sync_quota_seg_transition(&mut self, old_page_group: usize) {
        let accounts = self.unique_quota_account_indices();
        let slot = self.current_quota_account_slot(&accounts);
        if slot / 4 == old_page_group {
            self.quota_seg_pos.target((slot % 4) as f32);
        } else {
            self.quota_seg_pos.snap((slot % 4) as f32);
        }
    }

    fn remember_current_quota(&mut self) {
        let Some(item) = self.quota.get(self.quota_page) else {
            return;
        };
        let next = (item.provider.clone(), item.source_account.clone());
        if self.remembered_quota_account.as_ref() != Some(&next) {
            self.remembered_quota_account = Some(next.clone());
            save_remembered_quota(next.0, next.1);
        }
    }

    pub(crate) fn local_drag_dx(&self) -> f32 {
        self.local_drag_dx
    }

    /// 更新局部拖动换页的跟手位移（边缘按 0.24 阻尼系数橡皮筋回弹）。
    pub fn scrub_local_drag(&mut self, raw_dx: f32, tier: crate::view::LayoutTier) {
        let (can_prev, can_next) = self.local_drag_bounds(tier);
        self.local_drag_dx = if (raw_dx > 0.0 && !can_prev) || (raw_dx < 0.0 && !can_next) {
            raw_dx * 0.24
        } else {
            raw_dx
        };
    }

    /// 松手结算局部拖动换页：超过 `48px` 阈值则翻页，否则弹回原位。
    pub fn settle_local_drag(&mut self, raw_dx: f32, tier: crate::view::LayoutTier) {
        let (can_prev, can_next) = self.local_drag_bounds(tier);
        self.local_drag_dx = 0.0;
        if raw_dx < -48.0 && can_next {
            self.step_local_pager(true, tier);
        } else if raw_dx > 48.0 && can_prev {
            self.step_local_pager(false, tier);
        }
    }

    pub fn cancel_local_drag(&mut self) {
        self.local_drag_dx = 0.0;
    }

    fn local_drag_bounds(&self, tier: crate::view::LayoutTier) -> (bool, bool) {
        match self.current_page() {
            IslandPage::Weather => match tier {
                crate::view::LayoutTier::Standard => (self.weather_page() > 0, self.weather_page() < 1),
                crate::view::LayoutTier::Large => (self.weather_daily_tab, !self.weather_daily_tab),
                crate::view::LayoutTier::ExtraLarge => (false, false),
            },
            IslandPage::Quota => {
                if tier == crate::view::LayoutTier::ExtraLarge {
                    return (false, false);
                }
                let accounts = self.unique_quota_account_indices();
                let cur = self.current_quota_account_slot(&accounts);
                (cur > 0, cur + 1 < accounts.len())
            }
            _ => (false, false),
        }
    }

    fn step_local_pager(&mut self, forward: bool, tier: crate::view::LayoutTier) {
        match self.current_page() {
            IslandPage::Weather => match tier {
                crate::view::LayoutTier::Standard => {
                    self.set_weather_page(usize::from(forward));
                }
                crate::view::LayoutTier::Large => {
                    self.weather_daily_tab = forward;
                    self.weather_seg_pos.target(if forward { 1.0 } else { 0.0 });
                }
                crate::view::LayoutTier::ExtraLarge => {}
            },
            IslandPage::Quota => {
                let accounts = self.unique_quota_account_indices();
                if accounts.len() <= 1 {
                    return;
                }
                let cur = self.current_quota_account_slot(&accounts);
                let next = if forward {
                    (cur + 1).min(accounts.len() - 1)
                } else {
                    cur.saturating_sub(1)
                };
                if let Some(&idx) = accounts.get(next) {
                    let old_page_group = cur / 4;
                    self.quota_page = idx;
                    self.remember_current_quota();
                    self.sync_quota_seg_transition(old_page_group);
                }
            }
            _ => {}
        }
        self.hovered_hit = None;
    }

    pub(crate) fn unique_quota_account_indices(&self) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, item) in self.quota.iter().enumerate() {
            let exists = out.iter().any(|&idx: &usize| {
                let other = &self.quota[idx];
                other.provider == item.provider && other.source_account == item.source_account
            });
            if !exists {
                out.push(i);
            }
        }
        out
    }

    pub(crate) fn current_quota_account_slot(&self, accounts: &[usize]) -> usize {
        let Some(selected) = self.quota.get(self.quota_page) else {
            return 0;
        };
        accounts
            .iter()
            .position(|&idx| {
                let item = &self.quota[idx];
                item.provider == selected.provider && item.source_account == selected.source_account
            })
            .unwrap_or(0)
    }

    pub fn sync_seg_targets(&mut self) {
        self.weather_seg_pos
            .target(if self.weather_daily_tab { 1.0 } else { 0.0 });
        let accounts = self.unique_quota_account_indices();
        let slot = self.current_quota_account_slot(&accounts);
        self.quota_seg_pos.target((slot % 4) as f32);
    }

    pub fn switch_panel_page(&mut self) {
        self.set_panel_page(true);
    }

    pub fn set_panel_page(&mut self, forward: bool) {
        let count = self.page_count();
        let delta = if forward { 1 } else { count - 1 };
        let target = (self.panel_page + delta) % count;
        let dir = if forward { 1.0 } else { -1.0 };
        self.select_panel_page_with_dir(target, Some(dir));
    }

    pub fn select_panel_page(&mut self, page: usize) {
        self.select_panel_page_with_dir(page, None);
    }

    fn select_panel_page_with_dir(&mut self, page: usize, forced_dir: Option<f32>) {
        self.close_panel_detail();
        self.plugin_tab_row = 0;
        let target = page.min(self.page_count() - 1);
        if target != self.panel_page {
            self.panel_enter_dir = forced_dir.unwrap_or(if target > self.panel_page {
                1.0
            } else {
                -1.0
            });
            self.panel_enter_progress = 0.0;
            self.dock_bounce = 0.0;
            // 跨页点击只滑动一个视口。连续点击时从当前占比最大的页面继续。
            let offset = self.page_offset();
            let source = self.slide_page(offset.round() as usize);
            let interrupted = self.slide_source.take().is_some();
            if self.island_icon_nav && (interrupted || (offset - target as f32).abs() > 1.0) {
                if source == target {
                    self.page_offset.snap(target as f32);
                } else {
                    self.slide_source = Some(source);
                    let direction = (source as f32 - target as f32).signum();
                    self.page_offset.snap(target as f32 + direction);
                }
            }
            self.panel_page = target;
            self.dock_indicator.target(target as f32);
            match self.current_page() {
                IslandPage::Quota => self.snap_quota_seg(),
                IslandPage::Weather => {
                    self.weather_seg_pos
                        .snap(if self.weather_daily_tab { 1.0 } else { 0.0 });
                }
                _ => {}
            }
        }
        self.page_swiping = false;
        self.cancel_page_swipe();
        self.retarget_size();
    }

    pub fn open_notice_detail(&mut self, index: usize) {
        if self.mode == IslandMode::Expanded
            && self.current_page() == IslandPage::Companion
            && let Some(notice) = self.recent_toasts.get(index)
        {
            self.panel_detail = Some(PanelDetail::Notice(notice.clone()));
            self.hovered_hit = None;
        }
    }

    pub fn close_panel_detail(&mut self) {
        if self.panel_detail.take().is_some() {
            self.hovered_hit = None;
        }
    }

    pub fn sync_mailbox_visibility(&mut self, window_visible: bool, now: Instant) -> Option<usize> {
        self.mailbox.on_visibility(
            window_visible && self.mode == IslandMode::Expanded && self.current_page() == IslandPage::Mail,
            now,
        )
    }

    pub fn refresh_mailbox(&mut self, next_account: bool) -> Option<usize> {
        let snapshot = &self.mailbox.snapshot;
        let account = if next_account {
            (snapshot.account_index + 1) % snapshot.accounts.len().max(1)
        } else {
            snapshot.account_index
        };
        self.mailbox.refresh(account)
    }

    pub fn update_mailbox(&mut self, snapshot: MailboxPreview, now: Instant) -> bool {
        if matches!(&self.panel_detail, Some(PanelDetail::Mail(detail))
            if snapshot.account_index != self.mailbox.snapshot.account_index
                || snapshot.accounts != self.mailbox.snapshot.accounts
                || !snapshot.entries.iter().any(|entry| entry.key == detail.summary.key))
        {
            self.close_panel_detail();
        }
        self.mailbox.update(snapshot, now);
        self.current_page() == IslandPage::Mail && self.mode == IslandMode::Expanded
    }

    pub fn select_mail_filter(&mut self, filter: MailFilter) {
        if self.mailbox.filter != filter {
            self.close_panel_detail();
        }
        self.mailbox.select_filter(filter);
    }

    pub fn select_mail_list_page(&mut self, page: usize) {
        self.close_panel_detail();
        self.mailbox.page = page;
    }

    pub fn open_mail(&mut self, key: &str) -> bool {
        if self.mode != IslandMode::Expanded || self.current_page() != IslandPage::Mail
            || self.mailbox.loading
        {
            return false;
        }
        let Some(summary) = self.mailbox.snapshot.entries.iter().find(|entry| entry.key == key) else {
            return false;
        };
        self.panel_detail = Some(PanelDetail::Mail(MailDetail {
            summary: summary.clone(),
            body: MailBody::Loading,
        }));
        self.hovered_hit = None;
        true
    }

    pub fn update_mail_detail(&mut self, key: &str, body: Option<String>) -> bool {
        if let Some(PanelDetail::Mail(detail)) = &mut self.panel_detail
            && detail.summary.key == key
        {
            detail.body = body.map_or(MailBody::Unavailable, MailBody::Text);
            return true;
        }
        false
    }

    pub fn cancel_page_swipe(&mut self) {
        self.page_swiping = false;
        self.page_offset.target(self.panel_page as f32);
        self.hovered_hit = None;
    }

    // 仅绘制时把相邻位置映射回原页，手势和插件始终使用真实索引。
    pub(crate) fn slide_page(&self, position: usize) -> usize {
        if position != self.panel_page {
            self.slide_source.unwrap_or(position)
        } else {
            position
        }
    }

    pub fn scrub_page(&mut self, offset: f32) {
        self.page_swiping = true;
        self.slide_source = None;
        self.page_offset.snap(offset.clamp(0.0, (self.page_count() - 1) as f32));
        self.hovered_hit = None;
    }

    pub fn settle_page(&mut self, delta: f32) {
        let page = if delta.abs() >= 0.18 {
            (self.panel_page as i32 + delta.signum() as i32).clamp(0, (self.page_count() - 1) as i32) as usize
        } else {
            self.page_offset().round() as usize
        };
        if page == self.panel_page {
            self.cancel_page_swipe();
        } else {
            self.select_panel_page(page);
        }
    }

    pub(crate) fn expanded_size_dips(&self) -> (f32, f32) {
        let ear = if self.has_top_notch() { 2.0 * EXPANDED_NOTCH_EAR } else { 0.0 };
        let [width, height] = self.expanded_dimensions.map(|value| value as f32);
        let [standard_width, standard_height] = Island::STANDARD_EXPANDED_SIZE.map(|value| value as f32);
        (
            (width + ear).min(self.expanded_limit[0].max(standard_width + ear)),
            height.min(self.expanded_limit[1].max(standard_height)),
        )
    }

    pub fn set_expanded_dimensions(&mut self, config: &Island) {
        let size = config.expanded_dimensions();
        if self.expanded_dimensions != size {
            self.expanded_dimensions = size;
            self.retarget_size();
        }
    }

    pub fn fit_expanded_to_monitor(&mut self, monitor: RECT, dpi: u32) {
        let before = self.expanded_size_dips();
        let to_dips = 96.0 / dpi as f32;
        self.expanded_limit = [
            (monitor.right - monitor.left) as f32 * to_dips,
            (monitor.bottom - monitor.top) as f32 * to_dips,
        ];
        if self.expanded_size_dips() != before {
            self.retarget_size();
        }
    }

    pub fn standby_bar(&self) -> bool {
        self.mode == IslandMode::Idle && self.idle_uses_standby_bar()
    }

    fn idle_uses_standby_bar(&self) -> bool {
        !self.show_idle && !self.pointer_inside && self.hover_deadline.is_none()
    }

    pub fn standby_on_hover(&self) -> bool {
        !self.show_idle
    }

    pub fn update_plugin_cards(&mut self, cards: Vec<PluginIslandCard>) -> bool {
        if self.plugin_cards == cards {
            return false;
        }
        self.plugin_cards = cards;
        self.plugin_page = self.plugin_page.min(self.plugin_cards.len().div_ceil(2).saturating_sub(1));
        if self.mode == IslandMode::Expanded {
            return true;
        }
        false
    }

    pub fn next_plugin_page(&mut self) {
        self.plugin_page = (self.plugin_page + 1) % self.plugin_cards.len().div_ceil(2).max(1);
    }

    pub fn update_quota(&mut self, quota: Vec<QuotaSnapshot>) -> bool {
        if self.quota == quota {
            return false;
        }
        if quota.is_empty() {
            self.quota = quota;
            self.quota_page = 0;
            self.quota_seg_pos.snap(0.0);
            self.retarget_size();
            return self.mode == IslandMode::Expanded
                || (self.mode == IslandMode::Idle
                    && self
                        .standby_icons
                        .iter()
                        .flatten()
                        .any(|icon| *icon == StandbyIcon::Quota));
        }
        let selected = self.quota.get(self.quota_page);
        let next_page = if let Some((ref prov, ref acc)) = self.remembered_quota_account {
            selected
                .filter(|sel| sel.provider == *prov && sel.source_account == *acc)
                .and_then(|sel| {
                    quota
                        .iter()
                        .position(|item| crate::quota_windows::same_group(item, sel))
                })
                .or_else(|| {
                    quota
                        .iter()
                        .position(|item| item.provider == *prov && item.source_account == *acc)
                })
        } else {
            None
        };
        self.quota_page = next_page
            .or_else(|| {
                quota
                    .iter()
                    .position(|item| !matches!(item.status, QuotaStatus::Error(_)))
            })
            .unwrap_or(0);
        self.quota = quota;
        self.snap_quota_seg();
        let has_error = self.quota.iter().any(|item| matches!(item.status, QuotaStatus::Error(_)));
        let low_quota = self.quota.iter().any(|item| {
            item.limit > 0.0
                && !matches!(item.status, QuotaStatus::Error(_))
                && ((item.limit - item.used) / item.limit) < 0.10
        });
        if has_error {
            self.robot.react_with_priority(Expression::Error, 1.8, ReactionPriority::Event);
        } else if low_quota {
            self.robot.react_with_priority(Expression::LowAlert, 1.8, ReactionPriority::Alert);
        } else {
            self.robot.think();
        }
        self.retarget_size();
        self.mode == IslandMode::Expanded
            || (self.mode == IslandMode::Idle && self.standby_icons.iter().flatten().any(|icon| *icon == StandbyIcon::Quota))
    }

    pub(crate) fn quota_comparison(&self, selected: &QuotaSnapshot) -> Vec<&QuotaSnapshot> {
        if self.compare_quota_windows {
            crate::quota_windows::comparison(&self.quota, selected)
        } else {
            Vec::new()
        }
    }

    // 导航与渲染使用相同分组，避免切换后仍显示同一组环。
    fn same_quota_page(&self, a: &QuotaSnapshot, b: &QuotaSnapshot) -> bool {
        crate::quota_windows::same_group(a, b)
            || (a.provider == b.provider && a.source_account == b.source_account
                && self.quota_comparison(a).iter().any(|row| std::ptr::eq(*row, b)))
    }

    pub fn step_quota(&mut self, forward: bool) {
        let groups = self.quota_groups();
        if let Some(selected) = self.quota.get(self.quota_page)
            && let Some(current) = groups.iter().position(|&index| {
                self.same_quota_page(&self.quota[index], selected)
            })
        {
            let old_page_group =
                self.current_quota_account_slot(&self.unique_quota_account_indices()) / 4;
            let count = groups.len();
            self.quota_page = groups[(current + if forward { 1 } else { count - 1 }) % count];
            self.remember_current_quota();
            self.sync_quota_seg_transition(old_page_group);
        }
    }

    pub(crate) fn quota_groups(&self) -> Vec<usize> {
        let mut groups = Vec::new();
        for (index, item) in self.quota.iter().enumerate() {
            if !groups.iter().any(|&index| self.same_quota_page(&self.quota[index], item)) {
                groups.push(index);
            }
        }
        groups
    }

    fn update_salary(&mut self, update: Option<(u64, SalarySnapshot)>) -> bool {
        let (generation, next) = match update {
            Some((generation, snapshot)) => (Some(generation), Some(snapshot)),
            None => (None, None),
        };
        if self.salary == next && self.salary_generation == generation {
            return false;
        }

        let was_visible = self.salary_visible();
        let was_compact = self.compact_salary_active();
        let revision = |salary: &Option<SalarySnapshot>| salary.as_ref().map(|value| value.config_revision);
        if self.salary_generation != generation || revision(&self.salary) != revision(&next) {
            self.salary_fx.reset_tracking();
            self.salary_milestone = None;
            self.salary_offwork_pending = false;
        } else if let (Some(before), Some(after)) = (&self.salary, &next) {
            // 只有本班次确实从进行中进入结束才庆祝，重连、下班后启动不补播。
            if after.progress < 1.0 {
                self.salary_offwork_pending = false;
            } else if before.progress < 1.0 && (before.progress > 0.0 || before.rate > 0.0) {
                self.salary_offwork_pending = true;
            }
        }
        self.salary = next;
        self.salary_generation = generation;
        if self.salary.is_none() {
            self.salary_fx.clear_salary_effects();
            if matches!(
                self.hovered_hit,
                Some(IslandHit::OpenSalarySettings | IslandHit::SalaryCoinRain)
            ) {
                self.hovered_hit = None;
            }
        }
        self.sync_salary_fx();
        if was_compact != self.compact_salary_active() {
            self.retarget_size();
        }
        was_visible || self.salary_visible()
    }

    pub fn compact_salary_active(&self) -> bool {
        self.mode == IslandMode::Idle
            && !self.standby_bar()
            && self.salary.as_ref().is_some_and(|salary| salary.show_compact)
    }

    pub(crate) fn hovered_dashboard_targets(&self) -> (Option<usize>, Option<usize>, bool) {
        if self.mode != IslandMode::Expanded || self.current_page() != IslandPage::Companion {
            return (None, None, false);
        }
        let card = match self.hovered_hit {
            Some(IslandHit::PokeRobot) => Some(0),
            Some(
                IslandHit::OpenPage(IslandPage::Quota)
                | IslandHit::OpenDevicePage
                | IslandHit::DashboardRing { .. },
            ) => Some(1),
            Some(IslandHit::OpenNoticeDetail(_) | IslandHit::OpenPage(IslandPage::Workspace)) => Some(2),
            Some(IslandHit::OpenSalarySettings | IslandHit::SalaryCoinRain) => Some(3),
            _ => None,
        };
        let ring = match self.hovered_hit {
            Some(IslandHit::DashboardRing { index, .. }) => Some(index),
            _ => None,
        };
        let coin_button = matches!(self.hovered_hit, Some(IslandHit::SalaryCoinRain));
        (card, ring, coin_button)
    }

    fn sync_salary_fx(&mut self) {
        let Some(earned) = &self.salary else { return };
        let origin = crate::view::salary_fx_origin(self, false);
        let (ox, oy) = origin.unwrap_or_default();
        let celebration = self.salary_fx.sync_earnings(
            earned.amount, ox, oy,
            origin.is_some() && earned.progress > 0.0 && self.salary_reactions
                && self.companion_style != RobotCompanionStyle::Quiet,
        );
        match celebration {
            SalaryCelebration::WholeYuan => self.robot.celebrate(),
            SalaryCelebration::Milestone(_) => {
                self.robot.event_react(Expression::Money, 2.2);
                self.robot.trigger_poke_fx();
            }
            SalaryCelebration::None | SalaryCelebration::Tenth => {}
        }
    }

    pub fn trigger_coin_rain(&mut self) {
        let Some((ox, oy)) = crate::view::salary_fx_origin(self, true) else {
            return;
        };
        self.robot.celebrate();
        self.robot.trigger_poke_fx();
        self.salary_fx.trigger_coin_rain(ox, oy);
    }

    pub fn trigger_poke_burst(&mut self) {
        let (w, h) = self.current_size_dips();
        let (ox, oy) = if self.mode == IslandMode::Expanded {
            (w * 0.22, h * 0.48)
        } else {
            (w * 0.24, h * 0.50)
        };
        if self.salary_coins_active() {
            self.salary_fx.spawn_coin_burst(ox, oy, 1.1, 0);
        } else {
            self.salary_fx.spawn_mini_sparkles(ox, oy);
        }
    }

    pub(crate) fn salary_visible(&self) -> bool {
        self.compact_salary_active()
            || (self.salary.is_some()
                && self.mode == IslandMode::Expanded
                && self.current_page() == IslandPage::Companion)
    }

    pub(crate) fn salary_coins_active(&self) -> bool {
        self.salary_reactions && self.salary_visible() && self.in_work_hours()
    }

    pub fn select_quota(&mut self, index: usize) {
        if index < self.quota.len() {
            let old_page_group =
                self.current_quota_account_slot(&self.unique_quota_account_indices()) / 4;
            self.quota_page = index;
            self.remember_current_quota();
            self.sync_quota_seg_transition(old_page_group);
        }
    }

    pub fn show_otp(&mut self, alert: OtpAlert, now: Instant) {
        let deadline = now + Duration::from_secs(u64::from(alert.expires_secs));
        self.otp = Some((alert, deadline));
        self.robot.trigger_happy(0.9);
        self.robot.react(lumi_core::expressions::Expression::Notify, 1.3);
        self.update_ambient_mode();
    }

    pub fn pending_otp(&self, now: Instant) -> Option<&OtpAlert> {
        let (alert, deadline) = self.otp.as_ref()?;
        (now < *deadline).then_some(alert)
    }

    pub fn clear_otp(&mut self) -> bool {
        if self.otp.take().is_some() {
            self.update_ambient_mode();
            true
        } else {
            false
        }
    }

    pub fn companion_timer_ms(&self) -> Option<u32> {
        if self.otp.is_some() {
            Some(1_000)
        } else {
            None
        }
    }

    pub fn update_wireless_devices(&mut self, mut devices: Vec<WirelessDevice>) -> bool {
        lumi_core::config::sort_wireless_devices_by_order(&mut devices, &self.device_order);
        if self.wireless_devices == devices {
            return false;
        }
        self.wireless_devices = devices;
        self.device_page = self.device_page.min(self.device_page_count().saturating_sub(1));
        let (width, height) = self.target_size_dips();
        self.width.target(width);
        self.height.target(height);
        true
    }

    pub fn next_device_page(&mut self) {
        self.device_page = (self.device_page + 1) % self.device_page_count().max(1);
    }

    pub fn toggle_device_filter(&mut self) {
        self.set_device_filter(1 - self.device_filter);
    }

    pub fn set_device_filter(&mut self, filter: usize) {
        let filter = filter.min(1);
        if self.device_filter != filter {
            self.device_filter = filter;
            self.device_page = 0;
        }
    }

    pub(crate) fn device_page_count(&self) -> usize {
        self.wireless_devices.iter()
            .filter(|device| device.online || self.device_filter == 0)
            .count()
            .div_ceil(MONITOR_PAGE_SIZE)
    }

    pub(crate) fn filtered_wireless_devices(&self) -> Vec<&WirelessDevice> {
        self.wireless_devices.iter().filter(|device| device.online)
            .chain(self.wireless_devices.iter().filter(|device| !device.online && self.device_filter == 0))
            .collect()
    }

    pub(crate) fn standby_statuses(&self) -> [Vec<StandbyStatus<'_>>; 2] {
        let plugin_quota = self.slots.overview_slot("ai-quota", "rotation").and_then(|item| {
            match item.content {
                lumi_sdk::slots::SlotContent::Progress { fraction, .. } => Some(fraction),
                _ => None,
            }
        });
        let mut automatic = self.online_device_summary().filter(|device| {
            self.show_standby_devices && !self.standby_icons.iter().flatten().any(|icon| {
                matches!(icon, StandbyIcon::Device { id, .. } if id == &device.id)
            })
        });
        let mut icons = self.standby_icons.each_ref().map(|slot| {
            slot.iter()
                .filter_map(|icon| (match icon {
                    StandbyIcon::AutoDevice => automatic.next().map(StandbyStatus::Device),
                    StandbyIcon::Device { id, .. } => self.wireless_devices.iter()
                        .find(|device| self.devices_enabled && device.online && &device.id == id)
                        .map(StandbyStatus::Device),
                    StandbyIcon::Quota => self.quota.get(self.quota_page)
                        .filter(|item| self.quota_enabled && !matches!(item.status, QuotaStatus::Error(_)))
                        .map(StandbyStatus::Quota)
                        .or_else(|| plugin_quota.map(StandbyStatus::PluginQuota)),
                    StandbyIcon::Hidden => None,
                    StandbyIcon::Empty => Some(StandbyStatus::Empty),
                }).or_else(|| (self.blank_slot_preview && *icon != StandbyIcon::Hidden).then_some(StandbyStatus::Empty)))
                .collect::<Vec<_>>()
        });
        if self.standby_icons.iter().all(|slot| slot.as_slice() == [StandbyIcon::AutoDevice])
            && icons[1].is_empty()
            && !icons[0].is_empty()
        {
            icons.swap(0, 1);
        }
        icons
    }

    pub(crate) fn online_device_summary(&self) -> impl Iterator<Item = &WirelessDevice> {
        use lumi_core::event::DeviceKind;
        let has_custom_order = !self.device_order.is_empty();
        let online = || self.wireless_devices.iter().filter(|device| device.online);
        let in_custom = move |device: &&WirelessDevice| {
            has_custom_order && self.device_order.iter().any(|id| id == &device.id)
        };
        let ordered = online().filter(in_custom);
        let fallback_keyboard = online().filter(move |device| !in_custom(device) && device.kind == DeviceKind::Keyboard);
        let fallback_mouse = online().filter(move |device| !in_custom(device) && device.kind == DeviceKind::Mouse);
        let fallback_other = online().filter(move |device| {
            !in_custom(device) && !matches!(device.kind, DeviceKind::Keyboard | DeviceKind::Mouse)
        });
        ordered
            .chain(fallback_keyboard)
            .chain(fallback_mouse)
            .chain(fallback_other)
            .take(2)
    }

    pub(crate) fn low_battery(&self) -> bool {
        self.standby_statuses().into_iter().flatten().any(|icon| {
            matches!(icon, StandbyStatus::Device(device)
                if device.lowest_battery().is_some_and(|battery| battery.percent < 20))
        })
    }

    /// 歌曲暂停后保持按钮在原位，移出再收起。插件、验证码和通知优先使用紧凑区域。
    pub(crate) fn quick_music_visible(&self) -> bool {
        self.quick_music_controls && self.mode == IslandMode::Peek && self.pointer_inside
            && self.media.as_ref().is_some_and(|m| !m.is_video)
            && self.otp.is_none() && self.toast.is_none() && self.compact_slot().is_none()
            && self.presentation.squeeze.is_none()
    }

    pub fn update_hover(&mut self, inside: bool, now: Instant, dwell: Duration) -> bool {
        let was_quick = self.quick_music_visible();
        let was_bar = self.standby_bar();
        if self.pointer_inside != inside {
            self.pointer_inside = inside;
            self.hover_deadline = match (inside, self.mode == IslandMode::Expanded) {
                (true, false)
                    if self.hover_allowed && (self.mode != IslandMode::Hidden || self.edge_reveal) =>
                {
                    Some(now + dwell)
                }
                (false, true) => Some(now + self.leave_grace),
                (false, false) if !self.show_idle && self.mode == IslandMode::Idle => Some(now + self.leave_grace),
                _ => None,
            };
        }
        if self.quick_music_visible() || was_quick {
            self.hover_deadline = None;
            if !inside {
                self.update_ambient_mode();
            }
            return was_quick != self.quick_music_visible();
        }
        if self.hover_deadline.is_some_and(|deadline| now >= deadline) {
            self.hover_deadline = None;
            if inside {
                if self.playing() && !self.video_playing() {
                    self.select_page(IslandPage::Media);
                    self.page_offset.snap(self.panel_page as f32);
                }
                self.set_mode(IslandMode::Expanded);
            } else {
                self.set_mode(self.ambient_mode());
            }
            return true;
        }
        if was_bar != self.standby_bar() {
            self.retarget_size();
            return true;
        }
        false
    }

    pub fn hover_deadline(&self) -> Option<Instant> {
        self.hover_deadline
    }

    pub fn set_interaction(&mut self, visible: bool, hover_allowed: bool) {
        self.set_edge_interaction(visible, hover_allowed, false);
    }

    /// 前台隐藏时保留边缘悬停计时，离开面板后回到隐藏态。
    pub fn set_edge_interaction(&mut self, available: bool, hover_allowed: bool, edge_reveal: bool) {
        let edge_reveal = available && edge_reveal;
        let reveal_changed = self.edge_reveal != edge_reveal;
        if !available
            || reveal_changed
            || (self.hover_allowed != hover_allowed && !self.click_expanded)
        {
            self.hover_deadline = None;
            self.pointer_inside = false;
        }
        self.hover_allowed = available && hover_allowed;
        self.edge_reveal = edge_reveal;
        if !available {
            self.set_mode(IslandMode::Hidden);
        } else if reveal_changed
            || (self.mode == IslandMode::Hidden && !edge_reveal)
            || (self.mode == IslandMode::Expanded && !self.hover_allowed && !self.click_expanded)
        {
            self.set_mode(self.ambient_mode());
        }
    }

    pub fn is_click_expanded(&self) -> bool {
        self.click_expanded
    }

    pub fn toggle_expand(&mut self) {
        match self.mode {
            IslandMode::Hidden => {}
            IslandMode::Idle | IslandMode::Peek => {
                self.hover_deadline = None;
                self.pointer_inside = true;
                self.click_expanded = true;
                if self.playing() && !self.video_playing() {
                    self.select_page(IslandPage::Media);
                    self.page_offset.snap(self.panel_page as f32);
                }
                self.set_mode(IslandMode::Expanded);
            }
            IslandMode::Expanded => self.collapse(),
        }
    }

    pub fn show_collected_files(&mut self) -> bool {
        if self.mode == IslandMode::Hidden {
            return false;
        }
        self.hover_deadline = None;
        self.click_expanded = true;
        self.workspace_clipboard = false;
        self.select_page(IslandPage::Workspace);
        self.page_offset.snap(self.panel_page as f32);
        self.set_mode(IslandMode::Expanded);
        self.shelf_drop_reaction = true;
        self.robot.celebrate();
        true
    }

    pub fn collapse(&mut self) {
        self.hover_deadline = None;
        self.set_mode(self.ambient_mode());
    }

    /// 聊天面板自行伸缩。宿主仅保留当前缩略内容，避免仪表盘的收缩弹簧与面板同时播放。
    pub fn prepare_chat_strip(&mut self) {
        self.collapse();
        if self.mode == IslandMode::Hidden {
            self.set_mode(IslandMode::Idle);
        }
        let (width, height) = self.target_size_dips();
        self.width.snap(width);
        self.height.snap(height);
    }

    pub fn track_key(&self) -> Option<TrackKey> {
        track_of(self.media.as_ref()).map(|(title, artist)| TrackKey {
            title: title.into(),
            artist: artist.into(),
        })
    }

    pub fn lyric_query(&self) -> Option<LyricQuery> {
        let media = self.media.as_ref()?;
        let track = self.track_key()?;
        let duration_secs = self
            .progress
            .map(|p| p.duration_seconds)
            .filter(|d| d.is_finite() && *d > 0.0)
            .unwrap_or(0.0);
        Some(LyricQuery {
            track,
            source_app: media.source_app.clone(),
            duration_secs,
            song_id: media.song_id,
            manual: false,
        })
    }

    pub fn set_lyrics(&mut self, track: &TrackKey, timeline: Option<Arc<LyricTimeline>>) -> bool {
        if track_of(self.media.as_ref()) != Some((&track.title, &track.artist))
            || self.timeline == timeline
        {
            return false;
        }
        self.timeline = timeline;
        true
    }

    pub fn clear_lyrics(&mut self) {
        self.timeline = None;
        self.reset_lyric_transition();
    }

    pub fn local_elapsed_secs(&self, now: Instant) -> f64 {
        let running = self
            .local_started_at
            .map_or(Duration::ZERO, |start| now.saturating_duration_since(start));
        (self.local_elapsed + running).as_secs_f64()
    }

    pub(crate) fn last_lyric_timestamp(&self) -> Option<f32> {
        self.timeline.as_ref()?.last_timestamp()
    }

    pub fn seek_duration(&self) -> Option<f64> {
        if let Some(progress) = self.progress
            && progress.duration_seconds.is_finite()
            && progress.duration_seconds > 0.0
        {
            return Some(progress.duration_seconds);
        }
        self.media.as_ref()?;
        self.last_lyric_timestamp()
            .map(f64::from)
            .filter(|&duration| duration.is_finite() && duration > 0.0)
    }

    pub fn preview_seek(&mut self, fraction: f32) -> bool {
        let preview = self.seek_duration().map(|_| fraction.clamp(0.0, 1.0));
        std::mem::replace(&mut self.seek_preview, preview) != preview
    }

    pub(crate) fn is_scrubbing(&self) -> bool {
        self.seek_preview.is_some()
    }

    pub fn cancel_seek(&mut self) {
        self.seek_preview = None;
    }

    pub fn commit_seek(&mut self, now: Instant) -> Option<f64> {
        let fraction = self.seek_preview.take()?;
        let duration_seconds = self.seek_duration()?;
        let position_seconds = f64::from(fraction) * duration_seconds;
        if let Some(previous) = self.progress {
            self.progress = Some(MediaProgress {
                position_seconds,
                duration_seconds,
                sampled_at: now,
            });
            self.pending_seek.get_or_insert(previous);
        }
        self.lyric_sample = self.progress.map(lumi_core::lyrics::LyricSample::new);
        self.local_elapsed = Duration::from_secs_f64(position_seconds);
        self.local_started_at = self.playing().then_some(now);
        Some(position_seconds)
    }

    pub fn finish_seek(&mut self, accepted: bool) {
        self.use_local_seek_position = !accepted;
        if !accepted && let Some(previous) = self.pending_seek.take() {
            self.progress = Some(previous);
            self.lyric_sample = Some(lumi_core::lyrics::LyricSample::new(previous));
        }
    }

    pub fn reset_media_progress(&mut self) {
        self.clear_media_progress();
        self.local_started_at = self.playing().then(Instant::now);
    }

    fn clear_media_progress(&mut self) {
        self.progress = None;
        self.lyric_sample = None;
        self.pending_seek = None;
        self.use_local_seek_position = false;
        self.cancel_seek();
        self.local_elapsed = Duration::ZERO;
        self.local_started_at = None;
    }

    pub fn update_progress(&mut self, progress: Option<MediaProgress>) -> bool {
        if self.pending_seek.is_some()
            && let Some(local) = self.progress
        {
            if let Some(sample) = progress {
                if sample.sampled_at < local.sampled_at {
                    return false;
                }
                let elapsed = sample
                    .sampled_at
                    .duration_since(local.sampled_at)
                    .as_secs_f64();
                let expected = (local.position_seconds
                    + if self.playing() { elapsed } else { 0.0 })
                .min(local.duration_seconds);
                if elapsed < 1.5 && (sample.position_seconds - expected).abs() > 1.0 {
                    return false;
                }
            } else if local.sampled_at.elapsed() < Duration::from_millis(1500) {
                return false;
            }
        }
        self.pending_seek = None;
        if self.progress == progress {
            return false;
        }
        if let (Some(old), Some(new)) = (self.progress, progress)
            && new.sampled_at < old.sampled_at
        {
            return false;
        }
        if progress.is_none() && let Some(sample) = self.lyric_sample {
            let now = Instant::now();
            if let Ok(elapsed) = Duration::try_from_secs_f64(sample.position(now, self.playing())) {
                self.local_elapsed = elapsed;
                self.local_started_at = self.playing().then_some(now);
            }
        }
        self.lyric_sample = progress.map(|sample| match self.lyric_sample {
            Some(old) => old.updated(sample, self.playing()),
            None => lumi_core::lyrics::LyricSample::new(sample),
        });
        self.progress = progress;
        if progress.is_none() {
            self.cancel_seek();
        }
        true
    }

    pub(crate) fn progress_position(&self, now: Instant, playing: bool) -> Option<(f64, f64)> {
        let duration = self.seek_duration()?;
        if let Some(fraction) = self.seek_preview {
            return Some((duration * f64::from(fraction), duration));
        }
        let Some(progress) = self.progress.filter(|_| !self.use_local_seek_position) else {
            return Some((self.local_elapsed_secs(now).min(duration), duration));
        };
        let elapsed = if playing {
            now.saturating_duration_since(progress.sampled_at)
                .as_secs_f64()
        } else {
            0.0
        };
        let position = progress.position_seconds + elapsed;
        position
            .is_finite()
            .then_some((position.clamp(0.0, duration), duration))
    }

    pub fn set_lyrics_enabled(&mut self, enabled: bool) {
        self.lyrics_enabled = enabled;
    }

    pub fn adjust_lyric_offset(&mut self, delta_ms: i32) {
        self.lyric_offset_ms = self.lyric_offset_ms.saturating_add(delta_ms).clamp(-30_000, 30_000);
    }

    pub fn reset_lyric_offset(&mut self) {
        self.lyric_offset_ms = 0;
    }

    pub fn lyric_offset_secs(&self) -> f32 {
        self.lyric_offset_ms as f32 / 1000.0
    }

    fn lyric_position(&self, now: Instant, playing: bool) -> Option<f32> {
        self.media.as_ref()?;
        let position = if let Some(sample) = self.lyric_sample
            && self.seek_preview.is_none() && !self.use_local_seek_position
        {
            sample.position(now, playing)
        } else if self.progress.is_some() || self.seek_preview.is_some() {
            self.progress_position(now, playing)
                .map_or_else(|| self.local_elapsed_secs(now), |(position, _)| position)
        } else {
            self.local_elapsed_secs(now)
        };
        Some(position as f32 + self.lyric_offset_secs())
    }

    fn playing(&self) -> bool {
        self.media.as_ref().is_some_and(|media| media.is_playing)
    }

    fn smtc_lines(&self) -> impl Iterator<Item = &str> {
        self.media
            .as_ref()
            .and_then(|media| media.lyric.as_deref())
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
    }

    pub fn peek_lyric(&self, config: &Island) -> Option<&str> {
        if !config.show_lyrics || !self.show_peek_lyrics {
            return None;
        }
        self.timeline
            .as_ref()
            .filter(|timeline| timeline.is_synced())
            .and_then(|timeline| {
                self.lyric_position(Instant::now(), self.playing())
                    .and_then(|position| timeline.lines_at(position).1)
            })
            .or_else(|| self.smtc_lines().next())
    }

    pub(crate) fn panel_lyrics(&self) -> (Option<&str>, Option<&str>, Option<&str>) {
        let mut lines = self.smtc_lines();
        let current = lines.next();
        if let Some(timeline) = &self.timeline {
            if timeline.is_synced() {
                if let Some(position) = self.lyric_position(Instant::now(), self.playing()) {
                    let (prev, lyric, next) = timeline.lines_at(position);
                    return (prev, lyric.or(current), next);
                }
            } else if current.is_none() {
                return timeline.lines_at(0.0);
            }
        }
        (
            self.previous_lyric
                .as_deref()
                .filter(|prev| Some(*prev) != current),
            current,
            lines.next(),
        )
    }

    /// 返回以当前歌词为中心、上下各 `radius` 行的多行歌词窗口（`(相对行偏移, 文本)`）。
    pub(crate) fn panel_lyrics_window(&self, radius: usize) -> Vec<(i32, &str)> {
        if let Some(timeline) = &self.timeline {
            if timeline.is_synced() {
                if let Some(position) = self.lyric_position(Instant::now(), self.playing()) {
                    let window = timeline.lines_window_at(position, radius);
                    if !window.is_empty() {
                        return window;
                    }
                }
            } else {
                let window = timeline.lines_window_at(0.0, radius);
                if !window.is_empty() {
                    return window;
                }
            }
        }
        let (prev, current, next) = self.panel_lyrics();
        let mut out = Vec::with_capacity(3);
        if let Some(p) = prev {
            out.push((-1, p));
        }
        if let Some(c) = current {
            out.push((0, c));
        }
        if let Some(n) = next {
            out.push((1, n));
        }
        out
    }

    pub fn shows_synced_lyrics(&self, config: &Island) -> bool {
        config.show_lyrics
            && self
                .timeline
                .as_ref()
                .is_some_and(|timeline| timeline.is_synced())
            && match self.mode {
                IslandMode::Peek => self.show_peek_lyrics && self.toast.is_none(),
                IslandMode::Expanded => self.current_page() == IslandPage::Media && self.show_panel_lyrics,
                _ => false,
            }
    }

    pub fn lyric_refresh_delay(&self, config: &Island, now: Instant) -> Option<Duration> {
        if !self.shows_synced_lyrics(config) || !self.playing() || self.is_scrubbing() {
            return None;
        }
        let timeline = self.timeline.as_ref()?;
        let position = self.lyric_position(now, true)?;
        let next = timeline.next_boundary(position)?;
        if self
            .progress
            .is_some_and(|progress| f64::from(next - self.lyric_offset_secs()) > progress.duration_seconds)
        {
            return None;
        }
        Some(Duration::from_secs_f32(next - position))
    }

    pub fn show_toast(&mut self, toast: IslandToast) {
        self.recent_toasts.push_front(toast.clone());
        self.recent_toasts.truncate(6);
        self.toast = Some(toast);
        self.robot.trigger_happy(0.8);
        self.robot.react(lumi_core::expressions::Expression::Notify, 1.1);
        self.update_ambient_mode();
    }

    pub fn update_media(&mut self, media: Option<MediaSessionInfo>) -> bool {
        self.update_media_at(media, Instant::now())
    }

    fn update_media_at(&mut self, media: Option<MediaSessionInfo>, now: Instant) -> bool {
        if self.media == media {
            return false;
        }
        // 多音源防抢占：本地音乐刚暂停不久（15 秒内）时，不被后台静止的视频/网页音轨顶掉。
        if let (Some(current), Some(incoming)) = (self.media.as_ref(), media.as_ref())
            && !current.is_video
            && incoming.is_video
            && !incoming.is_playing
            && self
                .last_music_paused_at
                .is_some_and(|at| now.saturating_duration_since(at) < Duration::from_secs(15))
        {
            return false;
        }
        let was_playing = self.playing();
        let prev_accent = self.media_accent_rgb();
        let track_changed = track_of(self.media.as_ref()) != track_of(media.as_ref());
        match self.media.as_ref().zip(media.as_ref()) {
            Some((old, new))
                if (&old.source_app, &old.title, &old.artist, &old.album)
                    == (&new.source_app, &new.title, &new.artist, &new.album) =>
            {
                if old.lyric != new.lyric {
                    self.previous_lyric = old
                        .lyric
                        .as_deref()
                        .and_then(|lyric| {
                            lyric.lines().map(str::trim).find(|line| !line.is_empty())
                        })
                        .map(str::to_owned);
                }
            }
            _ => self.previous_lyric = None,
        }
        self.media = media;
        if !track_changed && was_playing != self.playing()
            && let (Some(sample), Some(mut anchor)) = (self.lyric_sample, self.progress)
        {
            anchor.position_seconds = sample.position(now, was_playing);
            anchor.sampled_at = now;
            self.lyric_sample = Some(lumi_core::lyrics::LyricSample::new(anchor));
        }
        let next_accent = self.media.as_ref().and_then(|m| m.accent_rgb);
        if track_changed && prev_accent != next_accent && prev_accent.is_some() && next_accent.is_some() {
            self.prev_media_accent = prev_accent;
            self.media_accent_blend = 0.0;
        } else if next_accent.is_none() {
            self.prev_media_accent = None;
            self.media_accent_blend = 1.0;
        }
        if track_changed {
            self.reset_lyric_offset();
            self.clear_lyrics();
            self.clear_media_progress();
            self.chorus_energy_secs = 0.0;
            self.music_cadence_secs = 0.0;
            // 切歌时重置频谱自适应峰值，避免上一首高响度曲目压低新歌的频谱与律动响应。
            self.wave_peak = 0.32;
            if self.playing() && !self.video_playing() && self.companion_style == RobotCompanionStyle::Playful {
                while self.track_skip_times.front().is_some_and(|at| now.saturating_duration_since(*at) > Duration::from_secs(6)) {
                    self.track_skip_times.pop_front();
                }
                self.track_skip_times.push_back(now);
                if self.track_skip_times.len() >= 3 {
                    self.track_skip_times.clear();
                    self.robot.react_with_priority(Expression::Thinking, 2.0, ReactionPriority::Event);
                } else {
                    const TRACK_OPENERS: [Expression; 4] = [
                        Expression::Wink,
                        Expression::Happy,
                        Expression::Done,
                        Expression::Peek,
                    ];
                    let expr = TRACK_OPENERS[self.track_change_step % TRACK_OPENERS.len()];
                    self.track_change_step = self.track_change_step.wrapping_add(1);
                    self.robot.react_with_priority(expr, 2.0, ReactionPriority::Ambient);
                }
            }
        }
        if self.playing() {
            self.last_music_paused_at = None;
            self.local_started_at.get_or_insert(now);
            // 后台恢复播放不应打断已展开的页面（包括插件页），主动展开仍可直达音乐。
            if !was_playing
                && !self.shelf_drop_reaction
                && (self.mode != IslandMode::Expanded || self.switch_to_music_when_expanded)
            {
                self.select_page(IslandPage::Media);
                if self.mode != IslandMode::Expanded {
                    self.page_offset.snap(self.panel_page as f32);
                }
            }
        } else {
            self.audio_energy = 0.0;
            self.chorus_energy_secs = 0.0;
            self.music_cadence_secs = 0.0;
            if was_playing {
                if self.media.as_ref().is_some_and(|m| !m.is_video) {
                    self.last_music_paused_at = Some(now);
                }
                self.robot.clear_ambient_music_reaction();
            }
            if let Some(start) = self.local_started_at.take() {
                self.local_elapsed += now.saturating_duration_since(start);
            }
        }
        self.update_ambient_mode();
        true
    }

    pub fn update_spectrum(&mut self, bars: [f32; 64]) {
        for (mini, band) in self.mini_bars.iter_mut().zip(bars.as_chunks::<8>().0) {
            *mini = band.iter().copied().fold(0.0, f32::max).clamp(0.0, 1.0);
        }
        const BANDS: [(usize, usize, f32); 5] = [
            (0, 6, 1.00),
            (6, 14, 1.12),
            (14, 24, 1.24),
            (24, 38, 1.38),
            (38, 56, 1.56),
        ];
        let mut raw = [0.0_f32; 5];
        let mut frame_max = 0.0_f32;
        for (slot, &(start, end, gain)) in raw.iter_mut().zip(&BANDS) {
            let peak = bars[start..end].iter().copied().fold(0.0, f32::max);
            let value = (peak * gain).clamp(0.0, 1.5);
            *slot = value;
            frame_max = frame_max.max(value);
        }
        self.wave_peak = (self.wave_peak * 0.96).max(frame_max).max(0.32);
        self.wave_phase = (self.wave_phase + 0.16) % std::f32::consts::TAU;
        let energy = (frame_max / self.wave_peak).clamp(0.0, 1.0);
        for (index, (bar, raw_val)) in self.wave_bars.iter_mut().zip(raw).enumerate() {
            let normalized = (raw_val / self.wave_peak).clamp(0.0, 1.0);
            let shaped = normalized.powf(0.68);
            let ripple = if energy > 0.05 {
                0.07 * (self.wave_phase + index as f32 * 1.22).sin().abs() * energy
            } else {
                0.0
            };
            let target = (shaped + ripple).clamp(0.0, 1.0);
            let alpha = if target > *bar { 0.62 } else { 0.24 };
            *bar += (target - *bar) * alpha;
            if *bar < 0.004 {
                *bar = 0.0;
            }
        }
    }

    pub fn clear_spectrum(&mut self) {
        self.mini_bars.fill(0.0);
        self.wave_bars.fill(0.0);
        self.wave_peak = 0.32;
    }

    pub fn update_endpoints(&mut self, flow: AudioFlow, devices: Vec<AudioEndpoint>) -> bool {
        let current = self.devices_mut(flow);
        if *current == devices {
            return false;
        }
        if current
            .iter()
            .map(|device| &device.id)
            .ne(devices.iter().map(|device| &device.id))
        {
            self.pages[flow_index(flow)] = 0;
            self.hovered_hit = None;
        }
        *self.devices_mut(flow) = devices;
        true
    }

    pub fn devices(&self, flow: AudioFlow) -> &[AudioEndpoint] {
        match flow {
            AudioFlow::Render => &self.render_devices,
            AudioFlow::Capture => &self.capture_devices,
        }
    }

    pub fn devices_mut(&mut self, flow: AudioFlow) -> &mut Vec<AudioEndpoint> {
        match flow {
            AudioFlow::Render => &mut self.render_devices,
            AudioFlow::Capture => &mut self.capture_devices,
        }
    }

    pub fn page(&self, flow: AudioFlow) -> usize {
        self.pages[flow_index(flow)]
    }

    pub fn next_page(&mut self, flow: AudioFlow) {
        self.pages[flow_index(flow)] = self.page(flow).wrapping_add(1);
        self.hovered_hit = None;
    }

    // 只对拖动时的重绘判断分档，弹簧积分和实际绘制仍保留原始精度。
    // 比较绝对位置而非相邻帧的差值，慢速变化累积后也能触发刷新。
    fn jelly_redraw_key(&self) -> (f32, f32) {
        let skew = self.jelly_skew.position();
        let stretch = self.jelly_stretch.position();
        if !self.jelly_dragging {
            return (skew, stretch);
        }
        let (width, height) = self.current_size_dips();
        let (main, cross) = match self.edge {
            DockEdge::Top | DockEdge::Bottom => (width, height),
            DockEdge::Left | DockEdge::Right => (height, width),
        };
        // 按边缘位移的 1/16 DIP 分档，长岛和展开面板自动使用更细的形变步长。
        (
            (skew * cross * 16.0).round(),
            (stretch * main.max(cross) * 16.0).round(),
        )
    }

    pub fn advance(&mut self, dt: Duration) -> bool {
        let before = (
            self.current_size_dips(),
            self.page_offset(),
            self.weather_page_offset(),
            self.anchor.position(),
            self.jelly_redraw_key(),
            self.lyric_anim.position(),
        );
        self.width.advance(dt);
        self.height.advance(dt);
        self.page_offset.advance(dt);
        self.dock_indicator.advance(dt);
        self.weather_page_offset.advance(dt);
        self.weather_seg_pos.advance(dt);
        self.quota_seg_pos.advance(dt);
        if !self.page_offset.is_active() {
            self.slide_source = None;
        }
        let dt_secs = dt.as_secs_f32();
        let dock_bounce_changed = if self.dock_bounce < 1.0 {
            self.dock_bounce = (self.dock_bounce + dt_secs / 0.38).min(1.0);
            true
        } else {
            false
        };
        let panel_enter_changed = if self.panel_enter_progress < 1.0 {
            self.panel_enter_progress = (self.panel_enter_progress + dt_secs / 0.28).min(1.0);
            true
        } else {
            false
        };
        let ambient_target =
            if self.mode == IslandMode::Expanded && self.current_page() == IslandPage::Media {
                1.0
            } else {
                0.0
            };
        let music_ambient_changed = if (self.music_ambient_alpha - ambient_target).abs() > 0.001 {
            let step = dt_secs / 0.45;
            if ambient_target > self.music_ambient_alpha {
                self.music_ambient_alpha = (self.music_ambient_alpha + step).min(1.0);
            } else {
                self.music_ambient_alpha = (self.music_ambient_alpha - step).max(0.0);
            }
            true
        } else {
            self.music_ambient_alpha = ambient_target;
            false
        };
        self.anchor.advance(dt);
        self.jelly_skew.advance(dt);
        self.jelly_stretch.advance(dt);
        self.lyric_anim.advance(dt);
        if !self.lyric_anim.is_active() {
            self.outgoing_lyric = None;
            self.outgoing_prev_lyric = None;
        }
        let badge_changed = self.badge_pulsing();
        if badge_changed {
            self.badge_phase = (self.badge_phase + dt.as_secs_f32() / 1.6).fract();
        } else {
            self.badge_phase = 0.0;
        }
        let robot_changed = self.advance_robot(dt);
        let theme_changed = if let Some((from_light, progress)) = self.theme_sweep {
            let next = progress + dt.as_secs_f32() / 0.56;
            self.theme_sweep = (next < 1.0).then_some((from_light, next));
            true
        } else {
            false
        };
        let accent_changed = if self.media_accent_blend < 1.0 {
            self.media_accent_blend = (self.media_accent_blend + dt.as_secs_f32() / 0.22).min(1.0);
            if self.media_accent_blend >= 1.0 {
                self.prev_media_accent = None;
            }
            true
        } else {
            false
        };
        let (hc, hr, hm) = self.hovered_dashboard_targets();
        let fx_changed = self.salary_fx.advance(dt.as_secs_f32(), hc, hr, hm);
        robot_changed
            || badge_changed
            || theme_changed
            || accent_changed
            || fx_changed
            || dock_bounce_changed
            || panel_enter_changed
            || music_ambient_changed
            || self.dock_indicator.is_active()
            || self.weather_seg_pos.is_active()
            || self.quota_seg_pos.is_active()
            || before
            != (
                self.current_size_dips(),
                self.page_offset(),
                self.weather_page_offset(),
                self.anchor.position(),
                self.jelly_redraw_key(),
                self.lyric_anim.position(),
            )
    }

    pub fn set_light_mode(&mut self, light: bool, animate: bool) -> bool {
        if self.light_mode == light {
            return false;
        }
        let from_light = self.light_mode;
        self.light_mode = light;
        if animate {
            self.theme_sweep = Some((from_light, 0.0));
            let expr = if light { Expression::Sunny } else { Expression::Wink };
            self.robot.event_react(expr, 2.4);
        } else {
            self.theme_sweep = None;
        }
        true
    }

    pub(crate) fn theme_sweep(&self) -> Option<(bool, f32)> {
        self.theme_sweep
    }

    /// 切歌时在 220ms 内平滑插值主题色，避免封面/频谱颜色生硬跳切。
    pub(crate) fn media_accent_rgb(&self) -> Option<[u8; 3]> {
        let target = self.media.as_ref().and_then(|media| media.accent_rgb)?;
        let Some(from) = self.prev_media_accent else {
            return Some(target);
        };
        if self.media_accent_blend >= 1.0 {
            return Some(target);
        }
        let t = self.media_accent_blend.clamp(0.0, 1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        let lerp = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * ease).round().clamp(0.0, 255.0) as u8
        };
        Some([
            lerp(from[0], target[0]),
            lerp(from[1], target[1]),
            lerp(from[2], target[2]),
        ])
    }

    pub fn set_companion_mood(&mut self, mood: Option<RobotMood>) {
        self.companion_mood = mood;
    }

    pub fn video_playing(&self) -> bool {
        self.media.as_ref().is_some_and(|media| media.is_playing && media.is_video)
    }

    pub fn in_work_hours(&self) -> bool {
        self.salary.as_ref().is_some_and(|salary| salary.progress > 0.0 && salary.progress < 1.0)
    }

    pub fn poll_salary_reactions(&mut self) -> bool {
        let Some(earned) = &self.salary else { return false };
        let offwork = std::mem::take(&mut self.salary_offwork_pending);
        if !self.salary_reactions || self.companion_style == RobotCompanionStyle::Quiet {
            return false;
        }
        let step = if self.companion_style == RobotCompanionStyle::Playful { 10.0 } else { 100.0 };
        let milestone = (earned.amount / step).floor() as u64;
        let previous = self.salary_milestone.replace(milestone);
        if offwork {
            self.robot.event_react(Expression::Offwork, 3.8);
            return true;
        }
        if earned.progress > 0.0 && earned.progress < 1.0
            && previous.is_some_and(|prev| milestone > prev)
        {
            self.robot.event_react(Expression::Money, 2.6);
            return true;
        }
        false
    }

    pub fn on_workspace_updated(&mut self, preview: lumi_core::event::WorkspacePreview) -> bool {
        let new_top = preview.clipboard.first().map(|item| item.text.clone());
        let clipboard_changed = self.last_clipboard_top.is_some()
            && new_top.is_some()
            && new_top != self.last_clipboard_top;
        self.last_clipboard_top = new_top;
        self.workspace = preview;
        if clipboard_changed && self.companion_style == RobotCompanionStyle::Playful {
            self.robot.react_with_priority(Expression::Done, 1.6, ReactionPriority::Event);
            return true;
        }
        self.mode == IslandMode::Expanded
            && matches!(self.current_page(), IslandPage::Workspace | IslandPage::Companion)
    }

    pub fn on_volume_indicator(&mut self, percent: u8, muted: bool) {
        let prev = self.last_volume_pct.replace(percent);
        if self.companion_style != RobotCompanionStyle::Playful {
            return;
        }
        if muted {
            self.robot.react_with_priority(Expression::Shy, 1.6, ReactionPriority::Event);
        } else if let Some(old) = prev
            && ((percent >= 85 && old < 85) || percent.saturating_sub(old) >= 20)
        {
            self.robot.react_with_priority(Expression::Shocked, 1.8, ReactionPriority::Event);
        }
    }

    pub fn on_wallpaper_applied(&mut self) {
        if self.companion_style == RobotCompanionStyle::Playful {
            self.robot.event_react(Expression::Happy, 1.6);
        }
    }

    pub fn on_device_alert(&mut self, kind: DeviceAlertKind) {
        match kind {
            DeviceAlertKind::LowBattery { .. } => self.robot.alert_low_battery(),
            DeviceAlertKind::ChargingStarted { .. } | DeviceAlertKind::FullyCharged => {
                if self.companion_style != RobotCompanionStyle::Quiet {
                    self.robot.event_react(Expression::Charging, 2.2);
                }
            }
            DeviceAlertKind::Disconnected | DeviceAlertKind::Offline
                if self.companion_style != RobotCompanionStyle::Quiet => {
                    self.robot.event_react(Expression::Sad, 1.8);
                }
            _ => {}
        }
    }

    pub fn on_file_drag_hover(&mut self, hovering: bool) -> bool {
        let was_hovering = self.robot.is_drag_hover();
        let changed = self.robot.set_drag_hover(hovering);
        if was_hovering && !hovering && self.companion_style == RobotCompanionStyle::Playful {
            self.robot.event_react(Expression::Sad, 1.5);
        }
        changed
    }

    pub fn on_fullscreen_changed(&mut self, fullscreen: bool) -> bool {
        let now = Instant::now();
        if fullscreen {
            self.fullscreen_since.get_or_insert(now);
            false
        } else if let Some(since) = self.fullscreen_since.take() {
            let min_away = match self.companion_style {
                RobotCompanionStyle::Playful => Duration::from_secs(300),
                RobotCompanionStyle::Balanced => Duration::from_secs(600),
                RobotCompanionStyle::Quiet => return false,
            };
            if now.saturating_duration_since(since) >= min_away {
                self.robot.event_react(Expression::Happy, 2.0);
                true
            } else {
                false
            }
        } else {
            false
        }
    }

    pub fn advance_robot(&mut self, dt: Duration) -> bool {
        if self.mode == IslandMode::Hidden {
            return false;
        }
        let music_active = self.playing() && !self.video_playing();
        if music_active && self.companion_style != RobotCompanionStyle::Quiet {
            let seconds = dt.as_secs_f32();
            let now = Instant::now();
            if self.audio_energy >= 0.42 {
                self.chorus_energy_secs += seconds;
                let (hold_secs, cooldown) = match self.companion_style {
                    RobotCompanionStyle::Playful => (1.2, Duration::from_secs(10)),
                    RobotCompanionStyle::Balanced => (2.2, Duration::from_secs(22)),
                    RobotCompanionStyle::Quiet => (999.0, Duration::from_secs(999)),
                };
                let ready = self.last_singing_at.is_none_or(|at| now.saturating_duration_since(at) >= cooldown);
                if self.chorus_energy_secs >= hold_secs && ready {
                    self.chorus_energy_secs = 0.0;
                    self.music_cadence_secs = 0.0;
                    self.last_singing_at = Some(now);
                    self.robot.react_with_priority(Expression::Singing, 3.6, ReactionPriority::Ambient);
                }
            } else {
                self.chorus_energy_secs = (self.chorus_energy_secs - seconds * 0.6).max(0.0);
            }
            if self.companion_style == RobotCompanionStyle::Playful {
                self.music_cadence_secs += seconds;
                if self.music_cadence_secs >= 11.0 {
                    self.music_cadence_secs = 0.0;
                    // 根据实时频谱能量与当前歌词状态协调表情，避免抒情段落突然切出摇滚/重低音。
                    let has_lyric = self.active_lyric.is_some()
                        || self
                            .media
                            .as_ref()
                            .and_then(|m| m.lyric.as_deref())
                            .is_some_and(|l| !l.trim().is_empty());
                    let pool: &[Expression] = if self.audio_energy >= 0.45 {
                        if has_lyric {
                            &[Expression::Singing, Expression::Rock, Expression::DJ]
                        } else {
                            &[Expression::DJ, Expression::Bass, Expression::Rock]
                        }
                    } else if self.audio_energy < 0.28 {
                        &[Expression::Chill, Expression::Vibing, Expression::Wink]
                    } else if has_lyric {
                        &[Expression::Singing, Expression::Chill, Expression::Wink]
                    } else {
                        &[Expression::Vibing, Expression::Chill, Expression::DJ]
                    };
                    let expr = pool[self.music_cadence_step % pool.len()];
                    self.music_cadence_step = self.music_cadence_step.wrapping_add(1);
                    self.robot.react_with_priority(expr, 3.2, ReactionPriority::Ambient);
                }
            }
        } else {
            self.chorus_energy_secs = 0.0;
            self.music_cadence_secs = 0.0;
        }
        let mood = if music_active {
            match self.companion_mood {
                Some(mood @ (RobotMood::Sleeping | RobotMood::Face(Expression::Working))) => mood,
                _ => RobotMood::MusicBeat,
            }
        } else {
            self.companion_mood.unwrap_or(RobotMood::Idle)
        };
        let seconds = dt.as_secs_f32();
        let pulse_target = if music_active { self.audio_energy.clamp(0.0, 1.0) } else { 0.0 };
        let pulse_rate = if pulse_target > self.music_pulse { 7.5 } else { 3.8 };
        let prev_pulse = self.music_pulse;
        if seconds > 0.0 {
            let blend = 1.0 - (-pulse_rate * seconds).exp();
            self.music_pulse += (pulse_target - self.music_pulse) * blend;
            if pulse_target == 0.0 && self.music_pulse < 0.002 {
                self.music_pulse = 0.0;
            }
        }
        let [x, y] = self.gaze;
        let changed = self.robot.update(dt, mood, x, y, self.music_pulse);
        self.shelf_drop_reaction &= self.robot.star_time > 0.0;
        changed
            || (self.music_pulse - prev_pulse).abs() > 1e-4
            || (!dt.is_zero() && self.mode == IslandMode::Idle && !self.standby_bar() && self.low_battery())
    }

    pub(crate) fn music_pulse(&self) -> f32 {
        self.music_pulse
    }

    pub fn expire_toast(&mut self, now: Instant) -> bool {
        if self
            .toast
            .as_ref()
            .is_some_and(|toast| now >= toast.expires_at)
        {
            self.toast = None;
            self.update_ambient_mode();
            true
        } else {
            false
        }
    }

    fn target_size_dips(&self) -> (f32, f32) {
        self.size_dips_for_mode(self.mode)
    }

    fn size_dips_for_mode(&self, mode: IslandMode) -> (f32, f32) {
        let ear = if self.has_top_notch() {
            2.0 * NOTCH_EAR
        } else {
            0.0
        };
        let pad_left = self.robot_padding_left.clamp(4, 36) as f32;
        let pad_right = self.robot_padding_right.clamp(4, 36) as f32;
        // 相对于默认左右留白（各 14 DIP）的增量，用于动态补偿待机与缩略态总宽度，避免正文被挤压。
        let extra_pad = (pad_left - 14.0) + (pad_right - 14.0);
        let (width, height) = match mode {
            IslandMode::Hidden => return (0.0, 0.0),
            IslandMode::Idle if self.idle_uses_standby_bar() => {
                return match self.edge {
                    DockEdge::Top | DockEdge::Bottom => (60.0, 3.5),
                    DockEdge::Left | DockEdge::Right => (3.5, 60.0),
                };
            }
            IslandMode::Idle if self.salary.as_ref().is_some_and(|salary| salary.show_compact) => {
                ((216.0 + extra_pad).max(196.0), 36.0)
            }
            IslandMode::Idle => {
                let [left, right] = self.standby_statuses();
                let base = 76.0 + pad_left + pad_right;
                let width = match (left.len(), right.len()) {
                    (0, 0) => base,
                    (1, 0) | (0, 1) => base + 28.0,
                    (l, r) => {
                        let side = |n: usize| if n == 0 { 0.0 } else { 36.0 + (n - 1) as f32 * 28.0 };
                        base + side(l) + side(r)
                    }
                };
                (width, 36.0)
            }
            IslandMode::Peek if self.otp.is_some() => (318.0 + extra_pad, 40.0),
            IslandMode::Peek => {
                let (base_w, base_h) = match self.toast.as_ref().map(|toast| toast.title.as_str()) {
                    Some("外设电量低") => (304.0, 40.0),
                    Some("壁纸已切换") => (264.0, 40.0),
                    Some(_) => (354.0, 40.0),
                    None => PEEK_SIZE,
                };
                (base_w + extra_pad, base_h)
            }
            IslandMode::Expanded => return self.expanded_size_dips(),
        };
        (width + ear, height)
    }

    pub fn current_size_dips(&self) -> (f32, f32) {
        (self.width.position(), self.height.position())
    }

    pub(crate) fn is_size_animating(&self) -> bool {
        self.width.is_active() || self.height.is_active()
    }

    pub fn is_animating(&self) -> bool {
        let (hc, hr, hm) = self.hovered_dashboard_targets();
        self.is_size_animating()
            || self.badge_pulsing()
            || self.page_offset.is_active()
            || self.dock_indicator.is_active()
            || self.dock_bounce < 1.0
            || self.panel_enter_progress < 1.0
            || ((self.mode == IslandMode::Expanded && self.current_page() == IslandPage::Media)
                && self.music_ambient_alpha < 0.999)
            || (!(self.mode == IslandMode::Expanded && self.current_page() == IslandPage::Media)
                && self.music_ambient_alpha > 0.001)
            || self.weather_page_offset.is_active()
            || self.weather_seg_pos.is_active()
            || self.quota_seg_pos.is_active()
            || self.is_jelly_active()
            || self.lyric_anim.is_active()
            || self.theme_sweep.is_some()
            || self.media_accent_blend < 1.0
            || self.salary_fx.is_animating(hc, hr, hm)
            || (self.mode == IslandMode::Idle && !self.standby_bar() && self.low_battery())
            || (self.mode != IslandMode::Hidden && self.robot.is_animating())
    }

    pub fn compute_bounds(&self, monitor_rect: RECT, dpi: u32) -> RECT {
        self.bounds_for_size(monitor_rect, dpi, self.current_size_dips())
    }

    pub fn target_bounds(&self, monitor_rect: RECT, dpi: u32) -> RECT {
        self.bounds_for_size(monitor_rect, dpi, self.target_size_dips())
    }

    /// 避让计算需要同时知道提示胶囊和待机胶囊的尺寸，以便空位恢复时重新展示提示。
    pub fn peek_avoidance_bounds(&self, monitor: RECT, dpi: u32) -> Option<(RECT, RECT)> {
        let wants_peek = self.mode == IslandMode::Peek
            || (self.mode == IslandMode::Idle && self.peek_blocked && self.wants_peek());
        wants_peek.then(|| {
            let bounds = |mode| self.bounds_for_size(monitor, dpi, self.size_dips_for_mode(mode));
            (bounds(IslandMode::Peek), bounds(IslandMode::Idle))
        })
    }

    pub fn set_peek_blocked(&mut self, blocked: bool) -> bool {
        if self.peek_blocked == blocked {
            return false;
        }
        self.peek_blocked = blocked;
        let previous = self.mode;
        self.update_ambient_mode();
        self.mode != previous
    }

    pub fn surface_bounds(&self, monitor_rect: RECT, dpi: u32) -> RECT {
        self.surface_geometry(monitor_rect, dpi).0
    }

    pub fn sync_squeeze(
        &mut self,
        reason: Option<(crate::motion::SqueezeLevel, bool)>,
        config: &Island,
    ) -> bool {
        let reason = if self.mode == IslandMode::Expanded {
            if let Some(squeeze) = self.presentation.squeeze {
                let (width, height) = self.squeeze_size(squeeze);
                self.width.snap(width);
                self.height.snap(height);
                self.retarget_size();
            }
            None
        } else {
            reason
        };
        self.presentation.set_squeeze(reason, config)
    }

    fn squeeze_size(&self, squeeze: crate::motion::Squeeze) -> (f32, f32) {
        let (span, depth) = (squeeze.span(), squeeze.depth());
        match self.edge {
            DockEdge::Top | DockEdge::Bottom => (span, depth),
            DockEdge::Left | DockEdge::Right => (depth, span),
        }
    }

    pub fn play_entrance(&mut self, config: &Island) {
        self.robot.finish_climb();
        self.presentation.play_entrance(config);
    }

    pub fn presentation_is_animating(&self) -> bool {
        self.presentation.is_animating()
    }

    pub fn advance_presentation(&mut self, dt: Duration) -> bool {
        self.presentation.advance(dt)
    }

    pub(crate) fn surface_geometry(&self, monitor_rect: RECT, dpi: u32) -> (RECT, RECT) {
        if let Some(squeeze) = self.presentation.squeeze {
            let size = self.squeeze_size(squeeze);
            let mut strip = self.bounds_for_size(monitor_rect, dpi, size);
            let (width, height) = (strip.right - strip.left, strip.bottom - strip.top);
            match self.edge {
                DockEdge::Top => { strip.top = monitor_rect.top; strip.bottom = strip.top + height; }
                DockEdge::Bottom => { strip.bottom = monitor_rect.bottom; strip.top = strip.bottom - height; }
                DockEdge::Left => { strip.left = monitor_rect.left; strip.right = strip.left + width; }
                DockEdge::Right => { strip.right = monitor_rect.right; strip.left = strip.right - width; }
            }
            return (strip, strip);
        }
        let content = self.compute_bounds(monitor_rect, dpi);
        let base = if self.is_size_animating() {
            // Reserve room for retargeting while keeping any larger spring size visible.
            let (expanded_w, expanded_h) = self.expanded_size_dips();
            let envelope = self.bounds_for_size(monitor_rect, dpi, (expanded_w, expanded_h.max(242.0)));
            RECT {
                left: envelope.left.min(content.left),
                top: envelope.top.min(content.top),
                right: envelope.right.max(content.right),
                bottom: envelope.bottom.max(content.bottom),
            }
        } else {
            content
        };
        let (pad_left, pad_top, pad_right, pad_bottom) = self.surface_padding_dips();
        let mut surface = RECT {
            left: base.left - to_pixels(pad_left, dpi),
            top: base.top - to_pixels(pad_top, dpi),
            right: base.right + to_pixels(pad_right, dpi),
            bottom: base.bottom + to_pixels(pad_bottom, dpi),
        };
        let badges = self.side_badges().count();
        if badges != 0 {
            let width = SIDE_BADGE_GAP + SIDE_BADGE_SIZE + (badges - 1) as f32 * SIDE_BADGE_STEP;
            let right = content.right + to_pixels(width, dpi);
            surface.right = surface.right.max(right.min(monitor_rect.right));
            surface.bottom = surface.bottom.max(content.top + to_pixels(64.0, dpi));
        }
        (surface, content)
    }

    pub fn anchor_center_pixels(&self, monitor_rect: RECT, dpi: u32) -> (i32, i32) {
        let bounds = self.compute_bounds(monitor_rect, dpi);
        (
            bounds.left + (bounds.right - bounds.left) / 2,
            bounds.top + (bounds.bottom - bounds.top) / 2,
        )
    }

    fn bounds_for_size(&self, monitor_rect: RECT, dpi: u32, (width, height): (f32, f32)) -> RECT {
        let monitor_width = (monitor_rect.right - monitor_rect.left).max(1);
        let monitor_height = (monitor_rect.bottom - monitor_rect.top).max(1);
        let width = to_pixels(width, dpi).clamp(1, monitor_width);
        let height = to_pixels(height, dpi).clamp(1, monitor_height);
        let margin = if self.notch || self.standby_bar() { 0 } else { to_pixels(12.0, dpi) };
        let inset_x = margin.min((monitor_width - width) / 2);
        let inset_y = margin.min((monitor_height - height) / 2);
        let anchor = self.edge_anchor();
        let min_left = monitor_rect.left + inset_x;
        let max_left = (monitor_rect.right - width - inset_x).max(min_left);
        let ideal_left = if (anchor - 0.5).abs() < 1e-6 {
            monitor_rect.left + (monitor_width - width) / 2
        } else {
            monitor_rect.left + (monitor_width as f32 * anchor).round() as i32 - width / 2
        };
        let anchored_x = ideal_left.clamp(min_left, max_left);

        let min_top = monitor_rect.top + inset_y;
        let max_top = (monitor_rect.bottom - height - inset_y).max(min_top);
        let ideal_top = if (anchor - 0.5).abs() < 1e-6 {
            monitor_rect.top + (monitor_height - height) / 2
        } else {
            monitor_rect.top + (monitor_height as f32 * anchor).round() as i32 - height / 2
        };
        let anchored_y = ideal_top.clamp(min_top, max_top);

        let (left, top) = match self.edge {
            DockEdge::Top => (anchored_x, monitor_rect.top + inset_y),
            DockEdge::Bottom => (anchored_x, monitor_rect.bottom - height - inset_y),
            DockEdge::Left => (monitor_rect.left + inset_x, anchored_y),
            DockEdge::Right => (monitor_rect.right - width - inset_x, anchored_y),
        };
        RECT {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }

    fn ambient_mode(&self) -> IslandMode {
        if self.edge_reveal {
            IslandMode::Hidden
        } else if !self.peek_blocked && self.wants_peek() {
            IslandMode::Peek
        } else {
            IslandMode::Idle
        }
    }

    fn wants_peek(&self) -> bool {
        self.quick_music_visible()
            || self.otp.is_some()
            || self.toast.is_some()
            || self.media.as_ref().is_some_and(|media| media.is_playing)
            || self.compact_slot().is_some()
    }

    fn update_ambient_mode(&mut self) {
        if matches!(self.mode, IslandMode::Idle | IslandMode::Peek) {
            self.set_mode(self.ambient_mode());
        }
    }
}

fn track_of(media: Option<&MediaSessionInfo>) -> Option<(&str, &str)> {
    let media = media?;
    let title = media.title.trim();
    (!title.is_empty()).then_some((title, media.artist.trim()))
}

fn weather_expression(snapshot: &WeatherSnapshot) -> Option<Expression> {
    if snapshot.error.is_some() {
        return None;
    }
    if matches!(snapshot.code, 95..=99) || snapshot.condition.contains('雷') {
        return Some(Expression::Thunder);
    }
    if matches!(snapshot.code, 71..=77 | 85..=86) || snapshot.condition.contains('雪') {
        return Some(Expression::Snow);
    }
    if snapshot.temp_c >= 34.0 {
        return Some(Expression::Hot);
    }
    if snapshot.temp_c <= 8.0 {
        return Some(Expression::Cold);
    }
    let rainy_code = matches!(snapshot.code, 51..=67 | 80..=82);
    if rainy_code || snapshot.condition.contains('雨') || snapshot.condition.contains('雷') {
        return Some(Expression::Rainy);
    }
    if matches!(snapshot.code, 0..=1) || snapshot.condition.contains('晴') {
        return Some(if snapshot.is_night { Expression::Night } else { Expression::Sunny });
    }
    None
}

fn flow_index(flow: AudioFlow) -> usize {
    match flow {
        AudioFlow::Render => 0,
        AudioFlow::Capture => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversal_preserves_size_and_velocity_at_each_stage() {
        for elapsed in [65, 130, 195] {
            let mut state = IslandState::new(&Island::default());
            let idle = state.current_size_dips();
            state.toggle_expand();
            state.advance(Duration::from_millis(elapsed));
            let size = state.current_size_dips();
            let (mut width, mut height) = (state.width, state.height);
            width.target(idle.0);
            height.target(idle.1);
            state.toggle_expand();
            assert_eq!(state.current_size_dips(), size);
            let dt = Duration::from_millis(16);
            width.advance(dt);
            height.advance(dt);
            state.advance(dt);
            assert_eq!(
                state.current_size_dips(),
                (width.position(), height.position())
            );
            for _ in 0..120 {
                state.advance(Duration::from_millis(16));
            }
            assert_eq!(state.current_size_dips(), idle);
            assert!(!state.is_size_animating());
        }
    }

    #[test]
    fn timing_changes_live_without_snapping() {
        let mut config = Island { expand_duration_ms: 600, leave_grace_ms: 300, ..Island::default() };
        let mut state = IslandState::new(&config);
        state.toggle_expand();
        state.advance(Duration::from_millis(50));
        let position = state.current_size_dips();
        let mut slow = state.width;
        let now = Instant::now();
        assert!(!state.update_hover(false, now, Duration::ZERO));

        config.expand_duration_ms = 150;
        config.leave_grace_ms = 70;
        state.apply_timing(&config);
        assert_eq!(state.current_size_dips(), position);
        state.advance(Duration::from_millis(50));
        slow.advance(Duration::from_millis(50));
        assert!(state.current_size_dips().0 > slow.position());
        assert!(!state.update_hover(false, now + Duration::from_millis(69), Duration::ZERO));
        assert!(state.update_hover(false, now + Duration::from_millis(70), Duration::ZERO));
    }

    #[test]
    fn distant_tabs_slide_one_viewport_and_retarget_from_visible_page() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_secs(1));
        state.select_page(IslandPage::Mail);
        let mail = state.panel_page();
        assert_eq!(state.page_offset(), (mail - 1) as f32);
        assert_eq!(state.slide_page(mail - 1), 0);
        state.select_page(IslandPage::Weather);
        assert_eq!(state.slide_page(state.panel_page() - 1), 0);
        state.advance(Duration::from_secs(1));
        let weather = state.panel_page();
        state.select_panel_page(0);
        assert_eq!(state.slide_page(1), weather);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.page_offset(), 0.0);
        assert_eq!(state.slide_page(1), 1);
    }

    #[test]
    fn panel_page_spring_slides_and_settles_after_a_swipe() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_secs(1));
        state.set_panel_page(true);
        assert_eq!(state.page_offset(), 0.0);
        assert!(state.is_animating());
        assert!(state.advance(Duration::from_millis(50)));
        assert!((0.0..1.0).contains(&state.page_offset()));
        state.advance(Duration::from_secs(1));
        assert_eq!(state.page_offset(), 1.0);
        assert!(!state.is_animating());

        state.scrub_page(0.75);
        assert_eq!(state.page_offset(), 0.75);
        assert!(!state.is_animating());
        state.settle_page(-0.25);
        assert_eq!(state.panel_page(), 0);
        assert!(state.is_animating());
        state.advance(Duration::from_secs(1));
        assert_eq!(state.page_offset(), 0.0);

        state.scrub_page(0.1);
        state.settle_page(0.1);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.page_offset(), 0.0);
        state.scrub_page(0.35);
        state.settle_page(0.35);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.page_offset(), 1.0);
    }

    #[test]
    fn notice_detail_keeps_its_content_and_resets_when_navigating() {
        let mut state = IslandState::new(&Island::default());
        state.set_mode(IslandMode::Expanded);
        state.select_page(IslandPage::Companion);
        let notices = state.panel_page();
        for title in ["First", "Second"] {
            state.show_toast(IslandToast {
                title: title.into(),
                detail: String::new(),
                expires_at: Instant::now(),
            });
            if title == "First" {
                state.open_notice_detail(0);
            }
        }
        assert!(matches!(&state.panel_detail, Some(PanelDetail::Notice(notice)) if notice.title == "First"));

        state.select_panel_page(notices);
        assert!(state.panel_detail.is_none());
        state.open_notice_detail(0);
        state.set_panel_page(true);
        assert_ne!(state.current_page(), IslandPage::Companion);
        assert!(state.panel_detail.is_none());

        state.select_page(IslandPage::Companion);
        state.open_notice_detail(0);
        state.scrub_page(notices as f32 + 0.1);
        state.settle_page(0.1);
        assert!(state.panel_detail.is_some());
        state.scrub_page(notices as f32 + 0.3);
        state.settle_page(0.3);
        assert_ne!(state.current_page(), IslandPage::Companion);
        assert!(state.panel_detail.is_none());

        state.select_page(IslandPage::Companion);
        state.open_notice_detail(0);
        state.collapse();
        assert!(state.panel_detail.is_none());
    }

    #[test]
    fn hover_dwell_and_leave_grace_retarget_without_bounce() {
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        let dwell = Duration::from_millis(100);
        let entered = now + dwell;
        assert_eq!(state.mode(), IslandMode::Idle);
        assert!(!state.update_hover(true, now, dwell));
        assert!(!state.update_hover(true, entered - Duration::from_millis(1), dwell));
        assert!(state.update_hover(true, entered, dwell));
        assert_eq!(state.mode(), IslandMode::Expanded);
        assert!(state.advance(Duration::from_millis(16)));
        assert!((0.0..540.0).contains(&state.current_size_dips().0));
        state.advance(Duration::from_millis(425));
        assert_eq!(state.current_size_dips(), (568.0, 280.0));
        assert!(!state.is_size_animating());

        assert!(!state.update_hover(false, entered, dwell));
        assert!(!state.update_hover(true, entered + dwell, dwell));
        assert!(state.hover_deadline().is_none());
        let left = entered + Duration::from_millis(u64::from(Island::default().leave_grace_ms));
        assert!(!state.update_hover(false, left, dwell));
        assert!(state.update_hover(false, left + Duration::from_millis(u64::from(Island::default().leave_grace_ms)), dwell));
        state.advance(Duration::from_millis(440));
        assert_eq!(state.mode(), IslandMode::Idle);
        assert_eq!(state.current_size_dips(), (132.0, 36.0));
    }

    #[test]
    fn standby_width_counts_only_two_online_devices() {
        use lumi_core::event::{DeviceKind, DeviceTransport};

        let mut state = IslandState::new(&Island::default());
        let device = |id: &str, online| WirelessDevice {
            id: id.into(),
            name: id.into(),
            kind: DeviceKind::Mouse,
            transport: DeviceTransport::Bluetooth,
            online,
            battery: None,
            left: None,
            right: None,
            case: None,
        };
        assert_eq!(state.current_size_dips().0, 132.0);
        state.update_wireless_devices(vec![device("offline", false), device("mouse", true)]);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips().0, 160.0);
        state.update_wireless_devices(vec![device("mouse", true), device("keyboard", true), device("headset", true)]);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips().0, 204.0);
        state.update_wireless_devices(Vec::new());
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips().0, 132.0);

        let config = Island {
            standby_icons: [
                vec![StandbyIcon::Quota],
                vec![StandbyIcon::Device { id: "headset".into(), name: "Headset".into() }],
            ],
            ..Default::default()
        };
        state.sync_monitor_settings(&config, &Quota { enabled: true, ..Quota::default() },
            &Devices { enabled: true, ..Devices::default() }, &Weather::default());
        let mut quota = QuotaSnapshot {
            provider: "codex".into(), source_account: "Work".into(), account_label: "Work".into(),
            used: 20.0, limit: 100.0, unit: "%".into(), reset_at: None,
            window_seconds: None,
            balance_details: None,
            status: QuotaStatus::Ok, accent_rgb: None,
        };
        assert!(state.update_quota(vec![quota.clone()]));
        state.update_wireless_devices(vec![device("mouse", true), device("headset", true)]);
        let [left, right] = state.standby_statuses();
        assert!(matches!(left.as_slice(), [StandbyStatus::Quota(_)]));
        assert!(matches!(right.as_slice(), [StandbyStatus::Device(device)] if device.id == "headset"));
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips().0, 204.0);

        state.update_wireless_devices(vec![device("mouse", true), device("headset", false)]);
        let [left, right] = state.standby_statuses();
        assert!(matches!(left.as_slice(), [StandbyStatus::Quota(_)]));
        assert!(right.is_empty());
        quota.status = QuotaStatus::Error("Unavailable".into());
        assert!(state.update_quota(vec![quota]));
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips().0, 132.0);
    }

    #[test]
    fn custom_slot_order_retains_the_active_panel() {
        let mut config = Island::default();
        let mut state = IslandState::new(&config);
        state.select_page(IslandPage::Mail);
        config.expanded_slots = vec![IslandPage::Mail, IslandPage::Empty, IslandPage::Media, IslandPage::Mail];
        config.standby_icons = [vec![StandbyIcon::Empty], vec![]];
        state.sync_monitor_settings(&config, &Quota::default(), &Devices::default(), &Weather::default());
        assert_eq!(state.current_page(), IslandPage::Mail);
        assert_eq!(state.panel_page(), 0);
        assert_eq!(&state.visible_pages()[..3], &[IslandPage::Mail, IslandPage::Empty, IslandPage::Media]);
        assert_eq!(state.page_count(), IslandPage::DEFAULT_ORDER.len() + 1);
        assert!(matches!(state.standby_statuses()[0].as_slice(), [StandbyStatus::Empty]));
    }

    #[test]
    fn device_filter_orders_online_first_and_clamps_pages() {
        use lumi_core::event::{DeviceKind, DeviceTransport};

        let island = Island::default();
        let mut state = IslandState::new(&island);
        let devices: Vec<_> = (0..6)
            .map(|index| WirelessDevice {
                id: index.to_string(),
                name: index.to_string(),
                kind: DeviceKind::Mouse,
                transport: DeviceTransport::Bluetooth,
                online: index % 2 == 1,
                battery: None,
                left: None,
                right: None,
                case: None,
            })
            .collect();
        state.update_wireless_devices(devices.clone());
        let ids: Vec<_> = state.filtered_wireless_devices().into_iter()
            .map(|device| device.id.as_str()).collect();
        assert_eq!(ids, ["1", "3", "5", "0", "2", "4"]);

        state.next_device_page();
        assert_eq!(state.device_page, 1);
        state.update_wireless_devices(devices[..4].to_vec());
        assert_eq!(state.device_page, 0);

        state.update_wireless_devices(devices);
        state.next_device_page();
        state.sync_monitor_settings(&island, &Quota::default(), &Devices {
            show_offline_devices: false,
            ..Devices::default()
        }, &Weather::default());
        assert_eq!(state.device_page, 0);
        assert_eq!(state.device_filter, 1);
        assert_eq!(state.filtered_wireless_devices().len(), 3);
        state.toggle_device_filter();
        assert_eq!(state.filtered_wireless_devices().len(), 6);
    }

    #[test]
    fn salary_offwork_requires_a_live_transition() {
        let mut state = IslandState::new(&Island::default());
        let snapshot = |progress| Some((1, SalarySnapshot {
            amount: 42.0, progress, rate: 0.0, status: String::new(),
            per_minute: false, show_compact: false, config_revision: 1,
        }));
        state.update_salary(snapshot(1.0));
        assert!(!state.poll_salary_reactions());
        state.update_salary(snapshot(0.9));
        state.update_salary(snapshot(1.0));
        assert!(state.poll_salary_reactions());
        assert!(!state.poll_salary_reactions());
        state.apply_timing(&Island { salary_reactions: false, ..Island::default() });
        state.update_salary(snapshot(0.9));
        state.update_salary(snapshot(1.0));
        assert!(!state.poll_salary_reactions());
    }

    #[test]
    fn playback_preserves_expanded_pages_until_the_user_reopens_music() {
        let mut state = IslandState::new(&Island::default());
        state.toggle_expand();
        state.select_page(IslandPage::Workspace);
        let mut media = MediaSessionInfo { is_playing: true, ..Default::default() };
        state.update_media(Some(media.clone()));
        assert_eq!(state.current_page(), IslandPage::Workspace);
        state.plugin_tabs.push(PluginTab {
            plugin_id: "test".into(),
            group: "status".into(),
            title: "状态".into(),
        });
        let plugin = state.page_count() - 1;
        state.select_panel_page(plugin);
        media.is_playing = false;
        state.update_media(Some(media.clone()));
        media.is_playing = true;
        state.update_media(Some(media));
        assert_eq!(state.panel_page(), plugin);
        state.toggle_expand();
        state.toggle_expand();
        assert_eq!(state.current_page(), IslandPage::Media);
    }

    #[test]
    fn music_selects_the_panel_when_playback_starts_or_resumes_if_enabled() {
        let mut state = IslandState::new(&Island::default());
        state.apply_timing(&Island {
            switch_to_music_when_expanded: true,
            ..Island::default()
        });
        state.toggle_expand();
        state.select_page(IslandPage::Companion);
        let mut media = MediaSessionInfo { title: "Track".into(), ..Default::default() };
        state.update_media(Some(media.clone()));
        assert_eq!(state.current_page(), IslandPage::Companion);

        media.is_playing = true;
        state.update_media(Some(media.clone()));
        assert_eq!(state.current_page(), IslandPage::Media);
        assert_eq!(state.mode(), IslandMode::Expanded);

        assert!(state.show_collected_files());
        assert_eq!(state.current_page(), IslandPage::Workspace);
        media.title = "Next track".into();
        state.update_media(Some(media.clone()));
        assert_eq!(state.current_page(), IslandPage::Workspace);
        state.advance(Duration::from_secs(1));

        media.is_playing = false;
        state.update_media(Some(media.clone()));
        media.is_playing = true;
        state.update_media(Some(media));
        assert_eq!(state.current_page(), IslandPage::Media);
    }

    #[test]
    fn a_file_drop_expands_to_the_shelf_from_the_clipboard() {
        let mut state = IslandState::new(&Island::default());
        state.workspace_clipboard = true;
        assert!(state.show_collected_files());
        assert!(state.is_click_expanded());
        assert_eq!(state.mode(), IslandMode::Expanded);
        assert_eq!(state.current_page(), IslandPage::Workspace);
        assert_eq!(state.page_offset(), state.panel_page() as f32);
        assert!(!state.workspace_clipboard);
        assert!(state.shelf_drop_reaction);
        state.advance(Duration::from_secs(1));
        assert!(!state.shelf_drop_reaction);
    }

    #[test]
    fn paused_media_and_spectrum_keep_the_idle_robot() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        state.update_spectrum([1.0; 64]);
        assert_eq!(state.mode(), IslandMode::Idle);
        let mut media = MediaSessionInfo {
            title: "Track".into(),
            artist: String::new(),
            album: String::new(),
            lyric: None,
            is_playing: true,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        };
        state.update_media(Some(media.clone()));
        assert_eq!(state.mode(), IslandMode::Peek);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips(), (376.0, 36.0));

        media.lyric = Some("A lyric".into());
        state.update_media(Some(media.clone()));
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips(), (376.0, 36.0));

        state.show_peek_lyrics = false;
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips(), (376.0, 36.0));
        media.is_playing = false;
        state.update_media(Some(media));
        assert_eq!(state.mode(), IslandMode::Idle);
    }

    #[test]
    fn otp_expires_and_returns_to_ambient_mode() {
        let now = Instant::now();
        let mut state = IslandState::new(&Island::default());
        state.show_otp(OtpAlert {
            source: "fixture".into(),
            code: "654321".into(),
            subject: String::new(),
            sender: String::new(),
            expires_secs: 5,
            account_label: "Test".into(),
            uid: Some(7),
        }, now);
        assert_eq!(state.mode(), IslandMode::Peek);
        assert_eq!(state.pending_otp(now).map(|alert| alert.code.as_str()), Some("654321"));
        assert!(state.pending_otp(now + Duration::from_secs(5)).is_none());
        assert!(state.clear_otp());
        assert_eq!(state.mode(), IslandMode::Idle);
        assert_eq!(state.companion_timer_ms(), None);
    }

    #[test]
    fn blocked_peek_keeps_standby_geometry_until_space_returns_or_toast_expires() {
        let mut state = IslandState::new(&Island::default());
        let monitor = RECT { left: 0, top: 0, right: 1000, bottom: 800 };
        let expires_at = Instant::now() + Duration::from_secs(2);
        let toast = IslandToast {
            title: "输入法".into(),
            detail: "英文输入".into(),
            expires_at,
        };
        let original = state.target_bounds(monitor, 96);
        state.show_toast(toast.clone());
        let (peek, standby) = state.peek_avoidance_bounds(monitor, 96).unwrap();
        assert_eq!(standby, original);
        assert_ne!(peek, standby);

        assert!(state.set_peek_blocked(true));
        assert_eq!(state.target_bounds(monitor, 96), standby);
        state.show_toast(toast);
        assert_eq!(state.mode(), IslandMode::Idle);
        assert_eq!(state.peek_avoidance_bounds(monitor, 96), Some((peek, standby)));

        assert!(state.set_peek_blocked(false));
        assert_eq!(state.target_bounds(monitor, 96), peek);
        assert!(state.set_peek_blocked(true));
        assert!(state.expire_toast(expires_at));
        assert_eq!(state.peek_avoidance_bounds(monitor, 96), None);
        assert!(!state.set_peek_blocked(false));
        assert_eq!(state.mode(), IslandMode::Idle);
    }

    #[test]
    fn toast_returns_to_ambient_mode_without_closing_expanded_panel() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let now = Instant::now();
        let expires_at = now + Duration::from_millis(2500);
        let toast = IslandToast {
            title: "播放设备".into(),
            detail: "扬声器".into(),
            expires_at,
        };
        state.show_toast(toast.clone());
        assert_eq!(state.mode(), IslandMode::Peek);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.current_size_dips(), (382.0, 40.0));
        assert!(!state.expire_toast(now));
        assert!(state.expire_toast(expires_at));
        assert_eq!(state.mode(), IslandMode::Idle);
        state.set_mode(IslandMode::Expanded);
        state.show_toast(toast);
        assert!(state.expire_toast(expires_at));
        assert_eq!(state.mode(), IslandMode::Expanded);
    }

    #[test]
    fn click_only_cancels_hover_and_preserves_explicit_expansion_until_leave() {
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        let dwell = Duration::from_millis(120);
        state.update_hover(true, now, dwell);
        assert!(state.update_hover(true, now + dwell, dwell));
        state.set_interaction(true, false);
        assert_eq!(state.mode(), IslandMode::Idle);
        assert!(!state.update_hover(true, now, dwell));
        assert!(!state.update_hover(true, now + dwell, dwell));
        assert!(state.hover_deadline().is_none());

        state.toggle_expand();
        assert_eq!(state.mode(), IslandMode::Expanded);
        assert!(state.is_click_expanded());
        state.set_interaction(true, false);
        assert_eq!(state.mode(), IslandMode::Expanded);
        assert!(!state.update_hover(false, now + dwell, dwell));
        assert!(state.update_hover(false, now + dwell + Duration::from_millis(u64::from(Island::default().leave_grace_ms)), dwell));
        assert_eq!(state.mode(), IslandMode::Idle);

        state.toggle_expand();
        state.set_interaction(false, false);
        assert_eq!(state.mode(), IslandMode::Hidden);
        state.set_interaction(true, false);
        assert_eq!(state.mode(), IslandMode::Idle);
    }

    #[test]
    fn edge_reveal_waits_for_hover_and_hides_again_after_leaving() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let now = Instant::now();
        let dwell = Duration::from_millis(config.hover_dwell_ms.into());
        let leave = Duration::from_millis(config.leave_grace_ms.into());
        state.set_edge_interaction(true, true, true);
        assert_eq!(state.mode(), IslandMode::Hidden);
        assert!(!state.update_hover(true, now, dwell));
        assert!(!state.update_hover(false, now, dwell));
        assert!(!state.update_hover(false, now + dwell, dwell));
        assert_eq!(state.mode(), IslandMode::Hidden);

        assert!(!state.update_hover(true, now + dwell, dwell));
        state.set_edge_interaction(true, true, true);
        assert!(state.update_hover(true, now + 2 * dwell, dwell));
        assert_eq!(state.mode(), IslandMode::Expanded);
        assert!(!state.update_hover(false, now + 2 * dwell, dwell));
        assert!(state.update_hover(false, now + 2 * dwell + leave, dwell));
        assert_eq!(state.mode(), IslandMode::Hidden);
        state.set_interaction(true, true);
        assert_eq!(state.mode(), IslandMode::Idle);
    }

    #[test]
    fn lyrics_follow_position_pause_seek_and_track_changes() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let mut media = MediaSessionInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            lyric: Some("SMTC fallback".into()),
            is_playing: true,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        };
        state.update_media(Some(media.clone()));
        let now = Instant::now();
        assert_eq!(state.peek_lyric(&config), Some("SMTC fallback"));
        let key = state.track_key().unwrap();
        let timeline = Arc::new(
            LyricTimeline::parse(
                "[00:01.00]First
[00:04.00]Second
[00:08.00]Third",
            )
            .unwrap(),
        );
        assert!(state.set_lyrics(&key, Some(timeline.clone())));
        state.progress = Some(MediaProgress {
            position_seconds: 2.0,
            duration_seconds: 10.0,
            sampled_at: now,
        });
        assert_eq!(state.peek_lyric(&config), Some("First"));
        assert_eq!(
            state.lyric_refresh_delay(&config, now),
            Some(Duration::from_secs(2))
        );
        state.progress.as_mut().unwrap().position_seconds = 5.0;
        assert_eq!(state.peek_lyric(&config), Some("Second"));
        assert_eq!(
            state.panel_lyrics(),
            (Some("First"), Some("Second"), Some("Third"))
        );

        state.toggle_expand();
        media.is_playing = false;
        state.update_media(Some(media.clone()));
        assert_eq!(state.panel_lyrics().1, Some("Second"));
        assert_eq!(state.lyric_refresh_delay(&config, now), None);
        assert!(state.preview_seek(0.875));
        assert_eq!(state.progress_position(now, false), Some((8.75, 10.0)));
        assert_eq!(state.panel_lyrics().1, Some("Third"));
        assert_eq!(state.commit_seek(now), Some(8.75));
        assert_eq!(state.local_elapsed_secs(now), 8.75);
        assert!(!state.update_progress(Some(MediaProgress {
            position_seconds: 5.0,
            duration_seconds: 10.0,
            sampled_at: now + Duration::from_millis(80),
        })));
        assert_eq!(state.panel_lyrics().1, Some("Third"));
        state.finish_seek(false);
        assert_eq!(state.panel_lyrics().1, Some("Third"));
        assert!(state.update_progress(Some(MediaProgress {
            position_seconds: 5.0,
            duration_seconds: 10.0,
            sampled_at: now + Duration::from_millis(80),
        })));
        assert_eq!(state.panel_lyrics().1, Some("Third"));

        assert!(state.preview_seek(0.25));
        assert_eq!(state.commit_seek(now), Some(2.5));
        state.finish_seek(true);
        assert!(state.update_progress(Some(MediaProgress {
            position_seconds: 2.6,
            duration_seconds: 10.0,
            sampled_at: now + Duration::from_millis(80),
        })));
        assert_eq!(state.progress_position(now, false), Some((2.6, 10.0)));
        assert_eq!(state.panel_lyrics().1, Some("First"));

        media.title = "New track".into();
        state.update_media(Some(media));
        assert!(state.progress.is_none());
        assert!(!state.set_lyrics(&key, Some(timeline)));
        assert_eq!(state.panel_lyrics().1, Some("SMTC fallback"));
    }

    #[test]
    fn seek_without_smtc_progress_keeps_local_position_after_rejection() {
        let mut state = IslandState::new(&Island::default());
        let now = Instant::now();
        state.update_media_at(
            Some(MediaSessionInfo {
                title: "Track".into(),
                artist: "Artist".into(),
                album: String::new(),
                lyric: None,
                is_playing: true,
                can_seek: false,
                accent_rgb: None,
                artwork: None,
                source_app: "Player".into(),
                ..Default::default()
            }),
            now,
        );
        let track = state.track_key().unwrap();
        let timeline = Arc::new(
            LyricTimeline::parse("[00:00.00]First\n[00:04.00]Second\n[00:08.00]Third").unwrap(),
        );
        assert!(state.set_lyrics(&track, Some(timeline)));
        assert!(state.progress.is_none());
        assert_eq!(state.seek_duration(), Some(8.0));
        assert_eq!(state.progress_position(now, true), Some((0.0, 8.0)));
        assert_eq!(state.panel_lyrics().1, Some("First"));

        assert!(state.preview_seek(0.625));
        assert_eq!(state.progress_position(now, true), Some((5.0, 8.0)));
        assert_eq!(state.panel_lyrics().1, Some("Second"));
        assert_eq!(state.commit_seek(now), Some(5.0));
        assert!(state.progress.is_none());
        assert_eq!(state.progress_position(now, true), Some((5.0, 8.0)));
        assert_eq!(state.panel_lyrics().1, Some("Second"));

        state.finish_seek(false);
        assert_eq!(state.progress_position(now, true), Some((5.0, 8.0)));
        assert_eq!(state.panel_lyrics().1, Some("Second"));
        assert_eq!(
            state.progress_position(now + Duration::from_secs(4), true),
            Some((8.0, 8.0))
        );
    }

    #[test]
    fn synced_lyrics_follow_local_timer_without_smtc_progress() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let mut media = MediaSessionInfo {
            title: "世界末日 (Live)".into(),
            artist: "周杰伦".into(),
            album: String::new(),
            lyric: None,
            is_playing: true,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        };
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        state.update_media_at(Some(media.clone()), start);
        let track = state.track_key().unwrap();
        let timeline = Arc::new(
            LyricTimeline::parse("[00:01.00]First\n[00:04.00]Second\n[00:08.00]Third").unwrap(),
        );
        assert!(state.set_lyrics(&track, Some(timeline)));
        assert!(state.progress.is_none());
        assert_eq!(state.peek_lyric(&config), Some("First"));
        assert_eq!(state.panel_lyrics(), (None, Some("First"), Some("Second")));
        assert_eq!(state.last_lyric_timestamp(), Some(8.0));
        assert_eq!(
            state.lyric_refresh_delay(&config, later(2)),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            state.lyric_refresh_delay(&config, later(5)),
            Some(Duration::from_secs(3))
        );

        media.is_playing = false;
        state.update_media_at(Some(media.clone()), later(5));
        assert_eq!(state.panel_lyrics().1, Some("Second"));
        assert_eq!(state.lyric_position(later(30), false), Some(5.0));
        assert_eq!(state.lyric_refresh_delay(&config, later(30)), None);

        media.is_playing = true;
        state.update_media_at(Some(media.clone()), later(30));
        assert_eq!(state.lyric_position(later(31), true), Some(6.0));
        assert_eq!(
            state.lyric_refresh_delay(&config, later(31)),
            Some(Duration::from_secs(2))
        );
        media.is_playing = false;
        state.update_media_at(Some(media.clone()), later(33));
        assert_eq!(state.panel_lyrics().1, Some("Third"));

        media.title = "Next track".into();
        media.is_playing = true;
        state.update_media_at(Some(media), later(40));
        assert_eq!(state.lyric_position(later(40), true), Some(0.0));
        assert_eq!(state.last_lyric_timestamp(), None);
    }

    #[test]
    fn surface_bounds_stay_fixed_through_retargeting_and_snap_when_settled() {
        let mut state = IslandState::new(&Island::default());
        state.set_dock(DockEdge::Top, "notch");
        let monitor = RECT {
            left: -1600,
            top: -200,
            right: 0,
            bottom: 700,
        };
        let idle = state.surface_bounds(monitor, 144);
        state.set_mode(IslandMode::Peek);
        let envelope = state.surface_bounds(monitor, 144);
        assert_eq!(envelope.top, -200);
        assert!(envelope.right - envelope.left > idle.right - idle.left);
        assert!(envelope.bottom - envelope.top > idle.bottom - idle.top);
        state.advance(Duration::from_millis(25));
        assert_eq!(state.surface_bounds(monitor, 144), envelope);
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_millis(100));
        assert!(state.is_animating());
        assert_eq!(state.surface_bounds(monitor, 144), envelope);
        state.set_mode(IslandMode::Idle);
        state.advance(Duration::from_secs(2));
        assert!(!state.is_animating());
        assert_eq!(state.surface_bounds(monitor, 144), idle);
    }

    #[test]
    fn squeezed_strip_hugs_each_monitor_edge_and_restores_normal_geometry() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let monitor = RECT { left: -1600, top: -900, right: 0, bottom: 0 };
        for edge in [DockEdge::Top, DockEdge::Bottom, DockEdge::Left, DockEdge::Right] {
            state.set_dock(edge, "pill");
            let normal = state.surface_geometry(monitor, 144);
            state.sync_squeeze(Some((crate::motion::SqueezeLevel::Half, false)), &config);
            state.advance_presentation(Duration::from_millis(200));
            let (_, half_strip) = state.surface_geometry(monitor, 144);
            let half_thickness = match edge {
                DockEdge::Top | DockEdge::Bottom => half_strip.bottom - half_strip.top,
                DockEdge::Left | DockEdge::Right => half_strip.right - half_strip.left,
            };
            assert_eq!(half_thickness, 30);
            state.sync_squeeze(Some((crate::motion::SqueezeLevel::Full, true)), &config);
            state.advance_presentation(Duration::from_millis(200));
            let (surface, strip) = state.surface_geometry(monitor, 144);
            assert_eq!(surface, strip);
            let thickness = match edge {
                DockEdge::Top => { assert_eq!(strip.top, monitor.top); strip.bottom - strip.top }
                DockEdge::Bottom => { assert_eq!(strip.bottom, monitor.bottom); strip.bottom - strip.top }
                DockEdge::Left => { assert_eq!(strip.left, monitor.left); strip.right - strip.left }
                DockEdge::Right => { assert_eq!(strip.right, monitor.right); strip.right - strip.left }
            };
            assert_eq!(thickness, 15);
            state.sync_squeeze(None, &config);
            assert_eq!(state.surface_geometry(monitor, 144), normal);
        }
    }

    #[test]
    fn dock_bounds_scale_and_preserve_negative_monitor_coordinates() {
        let mut state = IslandState::new(&Island::default());
        let monitor = RECT {
            left: -1600,
            top: -200,
            right: 0,
            bottom: 700,
        };
        state.set_mode(IslandMode::Expanded);
        state.advance(Duration::from_secs(1));
        assert_eq!(state.compute_bounds(monitor, 144).top, -200);
        state.set_dock(DockEdge::Left, "pill");
        assert_eq!(state.compute_bounds(monitor, 144).left, -1582);
        state.set_dock(DockEdge::Right, "notch");
        let bounds = state.compute_bounds(monitor, 144);
        assert_eq!(bounds.right, 0);
        assert_eq!(bounds.right - bounds.left, 852);
        state.advance(Duration::from_secs(1));
        let bounds = state.compute_bounds(monitor, 144);
        assert_eq!(bounds.right - bounds.left, 780);
        state.set_dock(DockEdge::Bottom, "notch");
        assert_eq!(state.compute_bounds(monitor, 144).bottom, 700);
    }

    #[test]
    fn drag_redraw_ignores_float_noise_but_tracks_slow_deformation() {
        let mut state = IslandState::new(&Island::default());
        state.begin_drag();
        let initial = state.jelly_redraw_key();
        state.jelly_skew.snap(1e-7);
        assert_eq!(state.jelly_redraw_key(), initial);
        for i in 1..=1000 {
            state.jelly_skew.snap(i as f32 * 0.00001);
        }
        assert_ne!(state.jelly_redraw_key(), initial);
        state.cancel_drag();
        assert_eq!(state.jelly_redraw_key().0, state.jelly_skew.position());
    }

    #[test]
    fn edge_drag_anchors_freely_and_wobbles_like_jelly_before_settling() {
        let mut state = IslandState::new(&Island::default());
        let monitor = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        state.begin_drag();
        assert!(state.is_jelly_active());
        state.drag_move(DockEdge::Top, "notch", 0.22, 900.0, false);
        state.advance(Duration::from_millis(40));
        let params = state
            .jelly_transform_params(452.0, 40.0)
            .expect("moving drag should deform the jelly transform");
        assert!(params.2 > 1.0, "expected horizontal stretch, got {}", params.2);
        assert!(params.3 < 1.0, "expected vertical squash, got {}", params.3);
        assert!(params.4 < 0.0, "expected trailing skew, got {}", params.4);

        state.end_drag(DockEdge::Top, "notch", 0.22, 400.0, 1920.0);
        for _ in 0..240 {
            state.advance(Duration::from_millis(16));
        }
        assert!(!state.is_jelly_active());
        assert!(state.edge_anchor() < 0.35);
        let docked = state.compute_bounds(monitor, 96);
        assert!(docked.left < 500 && docked.left >= 0);
        assert_eq!(docked.top, 0);
    }

    #[test]
    fn lyric_switch_animates_outgoing_and_incoming_lines_and_settles() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let mut media = MediaSessionInfo {
            title: "Track".into(),
            artist: "Artist".into(),
            album: String::new(),
            lyric: Some("Line 1".into()),
            is_playing: true,
            can_seek: false,
            accent_rgb: None,
            artwork: None,
            source_app: "Player".into(),
            ..Default::default()
        };
        state.update_media(Some(media.clone()));
        assert!(!state.sync_lyric_transition(&config));
        assert_eq!(state.lyric_transition().0, 1.0);

        media.lyric = Some("Line 2".into());
        state.update_media(Some(media));
        assert!(state.sync_lyric_transition(&config));
        assert!(state.is_animating());
        let (p, out, _) = state.lyric_transition();
        assert_eq!(p, 0.0);
        assert_eq!(out, Some("Line 1"));

        state.advance(Duration::from_millis(60));
        assert!((0.0..1.0).contains(&state.lyric_transition().0));

        state.advance(Duration::from_secs(1));
        assert_eq!(state.lyric_transition(), (1.0, None, None));
    }

    #[test]
    fn music_pause_clears_ambient_singing_and_soft_audio_stays_chill() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let mut media = MediaSessionInfo {
            title: "Soft Piano".into(),
            artist: "Composer".into(),
            is_playing: true,
            source_app: "Player".into(),
            ..Default::default()
        };
        state.update_media(Some(media.clone()));
        state.robot.react_with_priority(
            Expression::Singing,
            3.5,
            ReactionPriority::Ambient,
        );
        assert_eq!(
            state.robot.current_reaction_expression(),
            Some(Expression::Singing)
        );

        // 暂停播放后立即收起低优先级歌唱表情
        media.is_playing = false;
        state.update_media(Some(media.clone()));
        assert_eq!(state.robot.current_reaction_expression(), None);

        // 恢复播放且为低能量轻音乐，不应切出 Rock/Bass 违和表情
        media.is_playing = true;
        state.update_media(Some(media));
        state.audio_energy = 0.15;
        state.music_cadence_secs = 11.0;
        state.advance_robot(Duration::from_millis(16));
        assert!(matches!(
            state.robot.current_reaction_expression(),
            Some(Expression::Chill | Expression::Vibing | Expression::Wink)
        ));
    }

    #[test]
    fn track_change_blends_accent_and_paused_music_resists_idle_video_hijack() {
        let config = Island::default();
        let mut state = IslandState::new(&config);
        let t = Instant::now();
        let song_a = MediaSessionInfo {
            title: "Song A".into(),
            artist: "Artist".into(),
            is_playing: true,
            accent_rgb: Some([20, 40, 220]),
            source_app: "NetEase".into(),
            ..Default::default()
        };
        assert!(state.update_media_at(Some(song_a.clone()), t));
        assert_eq!(state.media_accent_rgb(), Some([20, 40, 220]));

        // 切歌后色调从 A 平滑过渡到 B
        let song_b = MediaSessionInfo {
            title: "Song B".into(),
            artist: "Artist".into(),
            is_playing: true,
            accent_rgb: Some([220, 40, 20]),
            source_app: "NetEase".into(),
            ..Default::default()
        };
        assert!(state.update_media_at(Some(song_b.clone()), t + Duration::from_secs(1)));
        state.advance(Duration::from_millis(110));
        let mid = state.media_accent_rgb().unwrap();
        assert!(mid[0] > 40 && mid[0] < 200);
        state.advance(Duration::from_millis(200));
        assert_eq!(state.media_accent_rgb(), Some([220, 40, 20]));

        // 刚暂停本地音乐不久，后台静止网页视频不应抢占当前音乐上下文
        let mut paused_b = song_b.clone();
        paused_b.is_playing = false;
        assert!(state.update_media_at(Some(paused_b), t + Duration::from_secs(2)));
        let idle_web_video = MediaSessionInfo {
            title: "Ad Video".into(),
            is_video: true,
            is_playing: false,
            source_app: "Edge".into(),
            ..Default::default()
        };
        assert!(!state.update_media_at(Some(idle_web_video), t + Duration::from_secs(5)));
        assert_eq!(state.media.as_ref().map(|m| m.title.as_str()), Some("Song B"));
    }

    #[test]
    fn quota_tab_remembers_selection_and_keeps_indicator_synced() {
        let snap = |provider: &str, account: &str, status| QuotaSnapshot {
            provider: provider.into(),
            source_account: account.into(),
            account_label: account.into(),
            used: 20.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: None,
            window_seconds: None,
            balance_details: None,
            status,
            accent_rgb: None,
        };
        let ag = |status| snap("antigravity_local", "Antigravity", status);
        let ds = || snap("deepseek", "DeepSeek", QuotaStatus::Ok);
        let cx = || snap("codex_local", "Codex 订阅", QuotaStatus::Ok);

        // 1) 未手动选择前，渐进加载先到 DeepSeek 不应抢占后续排在前面的 Antigravity
        let mut state = IslandState::new(&Island::default());
        state.quota_enabled = true;
        state.set_mode(IslandMode::Expanded);
        state.update_quota(vec![ds()]);
        assert_eq!(state.quota_page, 0);
        assert_eq!(state.quota_seg_pos(), 0.0);
        state.update_quota(vec![ag(QuotaStatus::Ok), ds(), cx()]);
        assert_eq!(state.quota_page, 0);
        assert_eq!(state.quota_seg_pos(), 0.0);

        // 2) 首项报错时自动选到 DeepSeek，且分段指示器同步落在第 1 项（不再停留在 0）
        let mut err_state = IslandState::new(&Island::default());
        err_state.quota_enabled = true;
        err_state.update_quota(vec![ag(QuotaStatus::Error("offline".into())), ds(), cx()]);
        assert_eq!(err_state.quota_page, 1);
        assert_eq!(err_state.quota_seg_pos(), 1.0);

        // 3) 用户显式选中 Codex 后，切页返回以及经历临时清空/渐进加载仍能恢复 Codex 并对齐胶囊
        state.select_quota(2);
        assert_eq!(state.quota_page, 2);
        state.advance(Duration::from_secs(1));
        assert!((state.quota_seg_pos() - 2.0).abs() < 0.01);

        state.select_page(IslandPage::Companion);
        state.select_page(IslandPage::Quota);
        assert_eq!(state.quota_page, 2);
        assert_eq!(state.quota_seg_pos(), 2.0);

        state.update_quota(Vec::new());
        assert_eq!(state.quota_page, 0);
        state.update_quota(vec![ag(QuotaStatus::Ok)]);
        assert_eq!(state.quota_page, 0);
        assert_eq!(state.quota_seg_pos(), 0.0);
        state.update_quota(vec![ag(QuotaStatus::Ok), ds(), cx()]);
        assert_eq!(state.quota_page, 2);
        assert_eq!(state.quota_seg_pos(), 2.0);
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
struct PersistedIslandUiState {
    quota_provider: String,
    quota_account: String,
}

fn island_ui_state_path() -> std::path::PathBuf {
    lumi_core::config::AppConfig::data_dir()
        .join("cache")
        .join("island-ui-state.json")
}

fn load_remembered_quota() -> Option<(String, String)> {
    if cfg!(test) {
        return None;
    }
    let path = island_ui_state_path();
    let meta = std::fs::metadata(&path).ok()?;
    if meta.len() > 4096 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let parsed: PersistedIslandUiState = serde_json::from_slice(&bytes).ok()?;
    if parsed.quota_provider.trim().is_empty() {
        return None;
    }
    Some((parsed.quota_provider, parsed.quota_account))
}

fn save_remembered_quota(provider: String, account: String) {
    if cfg!(test) {
        return;
    }
    let _ = std::thread::Builder::new()
        .name("island-ui-state".into())
        .spawn(move || {
            let path = island_ui_state_path();
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let payload = PersistedIslandUiState {
                quota_provider: provider,
                quota_account: account,
            };
            let Ok(bytes) = serde_json::to_vec(&payload) else {
                return;
            };
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, &bytes).is_ok() {
                if std::fs::rename(&tmp, &path).is_err() {
                    let _ = std::fs::write(&path, &bytes);
                    let _ = std::fs::remove_file(&tmp);
                }
            } else {
                let _ = std::fs::write(&path, &bytes);
            }
        });
}
