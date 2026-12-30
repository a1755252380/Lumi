use super::{
    avoidance::{Avoidance, resolve_peek_avoidance, top_occupied_intervals},
    companion_motion::{self, CompanionMotion},
    timeline_registry::{
        ClipboardKind, NotifyChannel, TimelineContext, TimelineRegistry, VolumeEdge,
    },
};

use std::{
    collections::VecDeque,
    sync::mpsc,
    time::{Duration, Instant},
};

use lumi_core::{
    avoidance::{ForegroundState, ForegroundWindow, visible_windows_on, window_avoidance_trace},
    config::{AppConfig, Audio, Island, Visualizer},
    expressions::Expression,
    display::{monitor_dpi, monitor_rect, to_pixels},
    event::{MediaProgress, MediaSessionInfo, PluginUiPayload, WorkspacePreview},
};
use lumi_dock::DockManager;
use lumi_island::{
    BubbleAnchorMode, BubbleCopyEngine, BubbleIntent, BubbleRequest, BubbleSlots, BubbleState,
    BubbleStyle, BubbleStyleMode, BubbleTone, DockEdge, IslandFrame, IslandHit, IslandMode,
    IslandPage, IslandState, IslandToast, draw_bubble, draw_island, plan_bubble_window,
};
use lumi_render::{
    anim::{FrameTimer, frame_interval},
    canvas::BubbleTail,
    device::Device,
    window::{OverlayWindow, monitor_refresh_hz},
};
use lumi_visualizer::attach_to_desktop;
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            ClientToScreen, HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, ScreenToClient,
        },
        System::SystemInformation::{GetLocalTime, GetTickCount},
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, GetKeyState, GetLastInputInfo, LASTINPUTINFO,
                ReleaseCapture, VK_BACK, VK_CAPITAL, VK_LBUTTON,
            },
            WindowsAndMessaging::*,
        },
    },
    core::Result as WinResult,
};

use crate::{
    host::{
        BUBBLE_TIMER, COMPANION_TIMER, EventSink, HOVER_TIMER, HoverRegion, LYRIC_TIMER, MouseHook,
        OLED_TIMER, PANEL_TIMER, PLUGIN_TIMER, MANAGED_SLOT_TIMER, ROBOT_ACTIVITY_TIMER,
        ROBOT_BLINK_TIMER, TOAST_TIMER, configured_monitor, hover_region, set_hover_region,
        set_pointer_inside, set_timer,
    },
    modules::visualizer::DesktopSpectrum,
    providers::{MediaSource, Services, bubble_ai::BubbleAiService, refresh_endpoints},
};
use super::{file_drop::FileDropRegistration, robot_activity::RobotActivity, side_dodge::SideDodge};
#[cfg(test)]
#[path = "drag_tests.rs"]
mod drag_tests;

pub(crate) struct Drag {
    origin: POINT,
    grab_offset: POINT,
    pub(crate) active: bool,
    floating: Option<POINT>,
    last_center: (f32, f32),
    velocity_dips: (f32, f32),
    hit_wall: i8,
    painted: Option<DragSurface>,
}

// 位置本身不影响画面，只有窗口内的布局和裁剪保持不变时才可沿用已提交的帧。
#[derive(PartialEq)]
struct DragSurface {
    monitor: RECT,
    dpi: u32,
    edge: DockEdge,
    mode: IslandMode,
    size: (i32, i32),
    content: [f32; 4],
    visible_width: i32,
}

fn passed_drag_threshold(origin: POINT, cursor: POINT) -> bool {
    cursor.x.abs_diff(origin.x).max(cursor.y.abs_diff(origin.y)) >= 6
}

// 动画切页或内容刷新可能把另一个按钮移到指针下。拖动、滑页和拖动进度条单独结算。
fn released_action(pressed: Option<IslandHit>, released: Option<IslandHit>) -> Option<IslandHit> {
    released.filter(|hit| pressed.as_ref() == Some(hit))
}

#[derive(Clone, Copy)]
pub(crate) enum ContentDrag {
    Seek,
    Volume,
    LocalPager {
        origin: POINT,
        tier: lumi_island::LayoutTier,
        dx: f32,
        locked: bool,
    },
    Page {
        origin: POINT,
        width_pixels: f32,
        offset: f32,
        delta: Option<f32>,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelTimer {
    Progress,
}

/// 统一时间线信号总线脉冲与指针状态暂存器（单 tick 脉冲在 `TimelineRegistry::tick` 后立即清零）。
#[allow(dead_code)]
struct TimelineSignals {
    dnd_enabled: bool,
    network_online: bool,
    cpu_load_pct: u8,
    touch: super::petting_and_hold::RobotTouch,
    poke_pulse: bool,
    last_cursor: Option<(POINT, Instant)>,
    cursor_rel: Option<(f32, f32)>,
    cursor_speed_px_s: f32,
    notify_channel: Option<NotifyChannel>,
    notify_timestamps: VecDeque<Instant>,
    clipboard_event: Option<ClipboardKind>,
    clipboard_text_timestamps: VecDeque<Instant>,
    volume_edge: Option<VolumeEdge>,
    fullscreen_since: Option<Instant>,
    last_fullscreen_secs: Option<u32>,
    // 会话与电源（单 tick 脉冲）
    lock_desktop_since: Option<Instant>,
    last_lock_away_secs: Option<u32>,
    session_resumed_from_sleep: bool,
    // 键盘微习惯（无钩子轻量轮询）
    backspace_timestamps: VecDeque<Instant>,
    backspace_hold_start: Option<Instant>,
    caps_lock_on: bool,
    caps_alpha_timestamps: VecDeque<Instant>,
    // 窗口切换、窗口晃动与拖岛物理
    last_fg_hwnd: isize,
    fg_switch_timestamps: VecDeque<Instant>,
    fg_rect_last: Option<(isize, i32)>,
    fg_shake_last_dir: i8,
    fg_shake_reversals: VecDeque<Instant>,
    window_shake_active: bool,
    drag_last_vx_sign: i8,
    drag_reversal_timestamps: VecDeque<Instant>,
    island_drag_wall_hit: bool,
}

impl Default for TimelineSignals {
    fn default() -> Self {
        Self {
            dnd_enabled: false,
            network_online: true,
            cpu_load_pct: 0,
            touch: Default::default(),
            poke_pulse: false,
            last_cursor: None,
            cursor_rel: None,
            cursor_speed_px_s: 0.0,
            notify_channel: None,
            notify_timestamps: VecDeque::new(),
            clipboard_event: None,
            clipboard_text_timestamps: VecDeque::new(),
            volume_edge: None,
            fullscreen_since: None,
            last_fullscreen_secs: None,
            lock_desktop_since: None,
            last_lock_away_secs: None,
            session_resumed_from_sleep: false,
            backspace_timestamps: VecDeque::new(),
            backspace_hold_start: None,
            caps_lock_on: false,
            caps_alpha_timestamps: VecDeque::new(),
            last_fg_hwnd: 0,
            fg_switch_timestamps: VecDeque::new(),
            fg_rect_last: None,
            fg_shake_last_dir: 0,
            fg_shake_reversals: VecDeque::new(),
            window_shake_active: false,
            drag_last_vx_sign: 0,
            drag_reversal_timestamps: VecDeque::new(),
            island_drag_wall_hit: false,
        }
    }
}

impl TimelineSignals {
    fn drain_pulses(&mut self) {
        self.poke_pulse = false;
        self.cursor_speed_px_s = 0.0;
        self.notify_channel = None;
        self.clipboard_event = None;
        self.volume_edge = None;
        self.last_fullscreen_secs = None;
        self.last_lock_away_secs = None;
        self.session_resumed_from_sleep = false;
        self.island_drag_wall_hit = false;
    }

    fn prune_windows(&mut self, now: Instant) {
        while self
            .notify_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(5))
        {
            self.notify_timestamps.pop_front();
        }
        while self
            .clipboard_text_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(4))
        {
            self.clipboard_text_timestamps.pop_front();
        }
        while self
            .backspace_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(2))
        {
            self.backspace_timestamps.pop_front();
        }
        while self
            .caps_alpha_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(5))
        {
            self.caps_alpha_timestamps.pop_front();
        }
        while self
            .fg_switch_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_secs(3))
        {
            self.fg_switch_timestamps.pop_front();
        }
        while self
            .fg_shake_reversals
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_millis(1200))
        {
            self.fg_shake_reversals.pop_front();
        }
        while self
            .drag_reversal_timestamps
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > Duration::from_millis(1500))
        {
            self.drag_reversal_timestamps.pop_front();
        }
    }

    /// 轻量无钩子采样：锁屏归来、退格/大写锁定微习惯、切屏与前台窗口晃动。
    fn sample_system_habits(&mut self, now: Instant) {
        // 1. 锁屏桌面检测（安全桌面期间 GetForegroundWindow 返回空句柄）
        let fg = unsafe { GetForegroundWindow() };
        let fg_raw = fg.0 as isize;
        if fg_raw == 0 {
            self.lock_desktop_since.get_or_insert(now);
            self.window_shake_active = false;
            self.fg_rect_last = None;
        } else {
            if let Some(since) = self.lock_desktop_since.take() {
                let away = now.saturating_duration_since(since).as_secs() as u32;
                if away >= 5 {
                    self.last_lock_away_secs = Some(away);
                }
            }
            if self.last_fg_hwnd != 0 && self.last_fg_hwnd != fg_raw {
                self.fg_switch_timestamps.push_back(now);
            }
            self.last_fg_hwnd = fg_raw;

            // 前台窗口左右晃动检测（仅在左键按住拖动窗口时采样）
            let lbutton_down = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
            let mut rect = RECT::default();
            if lbutton_down && unsafe { GetWindowRect(fg, &mut rect) }.is_ok() {
                let center_x = (rect.left + rect.right) / 2;
                if let Some((prev_hwnd, prev_x)) = self.fg_rect_last {
                    if prev_hwnd == fg_raw {
                        let dx = center_x - prev_x;
                        if dx.abs() >= 48 {
                            let dir = if dx > 0 { 1 } else { -1 };
                            if self.fg_shake_last_dir != 0 && self.fg_shake_last_dir != dir {
                                self.fg_shake_reversals.push_back(now);
                            }
                            self.fg_shake_last_dir = dir;
                        }
                    } else {
                        self.fg_shake_last_dir = 0;
                        self.fg_shake_reversals.clear();
                    }
                }
                self.fg_rect_last = Some((fg_raw, center_x));
                self.window_shake_active = self.fg_shake_reversals.len() >= 3;
            } else {
                self.fg_rect_last = None;
                self.fg_shake_last_dir = 0;
                self.fg_shake_reversals.clear();
                self.window_shake_active = false;
            }
        }

        // 2. Backspace 连按与长按检测
        let back_state = unsafe { GetAsyncKeyState(i32::from(VK_BACK.0)) };
        let back_down = back_state < 0;
        let back_pressed = (back_state & 1) != 0;
        if back_pressed {
            self.backspace_timestamps.push_back(now);
        }
        if back_down {
            self.backspace_hold_start.get_or_insert(now);
        } else {
            self.backspace_hold_start = None;
        }

        // 3. CapsLock 开关与连敲字母检测
        self.caps_lock_on = (unsafe { GetKeyState(i32::from(VK_CAPITAL.0)) } & 1) != 0;
        if self.caps_lock_on {
            for vk in 0x41i32..=0x5Ai32 {
                if (unsafe { GetAsyncKeyState(vk) } & 1) != 0 {
                    self.caps_alpha_timestamps.push_back(now);
                }
            }
        } else {
            self.caps_alpha_timestamps.clear();
        }
    }
}

pub struct Scene {
    file_drop: Option<FileDropRegistration>,
    pub(crate) window: Option<OverlayWindow>,
    bubble_window: Option<OverlayWindow>,
    pub(crate) bubble_state: BubbleState,
    bubble_copy: BubbleCopyEngine,
    companion: super::companionship::Companion,
    companion_motion: Option<CompanionMotion>,
    pending_ambient: Option<BubbleIntent>,
    pub(crate) assistant_action: Option<(u64, u64)>,
    active_bubble_meta: Option<(BubbleIntent, String)>,
    fg_activity_current: super::signal_probes::ForegroundActivity,
    fg_activity_since: Option<Instant>,
    meeting_active_since: Option<Instant>,
    last_music_title: String,
    music_title_since: Option<Instant>,
    music_commented: bool,
    bubble_ai: BubbleAiService,
    bubble_tail: BubbleTail,
    bubble_island_hit: Option<RECT>,
    events: EventSink,
    pub(crate) island_bounds: Option<RECT>,
    pub(crate) sidecar_anchor: Option<lumi_sdk::rpc::SidecarAnchor>,
    pub(crate) device: Option<Device>,
    pub(crate) dock: DockManager,
    pub(crate) companion_timer: Option<u32>,
    pub(crate) plugin_timer: Option<Instant>,
    managed_slot_timer: Option<Instant>,
    pub(crate) audio_endpoints_refreshed: bool,
    pub(crate) state: IslandState,
    pub(crate) spectrum: Option<DesktopSpectrum>,
    spectrum_idle_timer: bool,
    pub(crate) overlays_allowed: bool,
    pub(crate) show_windows: bool,
    pub(crate) settings_preview: bool,
    pub(crate) oled_offset: Option<usize>,
    pub(crate) island_allowed: bool,
    pub(crate) hover_expand: bool,
    edge_reveal: bool,
    pub(crate) mouse_hook: Option<MouseHook>,
    pub(crate) exclude_from_capture: bool,
    pub(crate) panel_timer: Option<PanelTimer>,
    pub(crate) robot_blink_timer: bool,
    robot_activity_timer: bool,
    robot_activity: RobotActivity,
    side_dodge: SideDodge,
    timeline_registry: TimelineRegistry,
    timeline_signals: TimelineSignals,
    signal_probes: super::signal_probes::SignalProbes,
    last_poke: Option<Instant>,
    poke_count: u8,
    pub(crate) lyric_deadline: Option<Instant>,
    pub(crate) monitor: HMONITOR,
    pub(crate) spectrum_monitor: HMONITOR,
    pub(crate) spectrum_allowed: bool,
    spectrum_battery: bool,
    pub(crate) docked_by_drag: bool,
    pub(crate) drag: Option<Drag>,
    pub(crate) content_drag: Option<ContentDrag>,
    pub(crate) seek_reply: Option<mpsc::Receiver<WinResult<bool>>>,
    pub(crate) seek_toast_shown: bool,
    pub(crate) suppress_click: bool,
    pressed_hit: Option<IslandHit>,
    pub(crate) island_topmost: bool,
    island_base_topmost: bool,
    pub(crate) foreground: ForegroundWindow,
    top_windows: Option<(RECT, Vec<RECT>)>,
    avoidance: Avoidance,
    pub(crate) running_frames: Option<FrameTimer>,
    pub(crate) visible: bool,
    /// 陪伴聊天正融合停靠在岛内时置为 true，保留原生缩略内容并暂停展开命中。
    pub(crate) chat_docked: bool,
    /// 聊天面板到位后切换透明背景，前景和机器人共用主岛当前主题。
    pub(crate) chat_strip_ready: bool,
    pub(crate) chat_strip_progress: f32,
    pub(crate) tick: Instant,
}

impl Scene {
    pub(crate) fn new(host: HWND, config: &Island, events: EventSink) -> Self {
        let mut bubble_copy = BubbleCopyEngine::default();
        bubble_copy.set_proactivity(config.companion_preferences.proactivity);
        if config.companion_preferences.enabled || config.companion_preferences.interval_seconds > 0 {
            bubble_copy.set_min_ambient_interval(config.companion_preferences.global_interval_secs());
        } else {
            bubble_copy.set_min_ambient_interval(u64::from(
                config.companion_preferences.proactivity.suggested_interval_secs(),
            ));
        }
        Self {
            file_drop: None,
            window: None,
            bubble_window: None,
            bubble_state: BubbleState::default(),
            bubble_copy,
            companion: Default::default(),
            companion_motion: Self::motion_allowed(config).then(CompanionMotion::default),
            pending_ambient: None,
            assistant_action: None,
            active_bubble_meta: None,
            fg_activity_current: super::signal_probes::ForegroundActivity::Other,
            fg_activity_since: None,
            meeting_active_since: None,
            last_music_title: String::new(),
            music_title_since: None,
            music_commented: false,
            bubble_ai: BubbleAiService::default(),
            bubble_tail: BubbleTail::TopLeft,
            bubble_island_hit: None,
            events,
            island_bounds: None,
            sidecar_anchor: None,
            device: None,
            dock: DockManager::new(host),
            companion_timer: None,
            plugin_timer: None,
            managed_slot_timer: None,
            audio_endpoints_refreshed: false,
            state: IslandState::new(config),
            spectrum: None,
            spectrum_idle_timer: false,
            overlays_allowed: false,
            show_windows: false,
            settings_preview: false,
            oled_offset: None,
            island_allowed: false,
            hover_expand: false,
            edge_reveal: false,
            mouse_hook: None,
            exclude_from_capture: false,
            panel_timer: None,
            robot_blink_timer: false,
            robot_activity_timer: false,
            robot_activity: RobotActivity::default(),
            side_dodge: SideDodge::default(),
            timeline_registry: TimelineRegistry::build_default(),
            timeline_signals: TimelineSignals::default(),
            signal_probes: super::signal_probes::SignalProbes::default(),
            last_poke: None,
            poke_count: 0,
            lyric_deadline: None,
            monitor: configured_monitor(&config.monitor),
            spectrum_monitor: HMONITOR::default(),
            spectrum_allowed: false,
            spectrum_battery: false,
            docked_by_drag: false,
            drag: None,
            content_drag: None,
            seek_reply: None,
            seek_toast_shown: false,
            suppress_click: false,
            pressed_hit: None,
            island_topmost: true,
            island_base_topmost: true,
            foreground: ForegroundWindow::default(),
            top_windows: None,
            avoidance: Avoidance::Clear,
            running_frames: None,
            visible: false,
            chat_docked: false,
            chat_strip_ready: false,
            chat_strip_progress: 0.,
            tick: Instant::now(),
        }
    }

    pub(crate) fn sync_plugin_timer(&mut self, host: HWND, deadline: Option<Instant>) -> WinResult<()> {
        if self.plugin_timer == deadline {
            return Ok(());
        }
        if self.plugin_timer.take().is_some() {
            let _ = unsafe { KillTimer(host, PLUGIN_TIMER) };
        }
        if let Some(deadline) = deadline {
            let delay = deadline.saturating_duration_since(Instant::now());
            set_timer(host, PLUGIN_TIMER, delay.as_millis().max(1) as u32)?;
            self.plugin_timer = Some(deadline);
        }
        Ok(())
    }

    pub(crate) fn refresh_managed_slots(
        &mut self, host: HWND, extensions: Option<&lumi_plugin_host::DevHost>,
    ) -> WinResult<bool> {
        let (items, icons) = extensions.map_or_else(Default::default, |host| host.slots_with_icons());
        let changed = self.state.replace_slots(items, Instant::now());
        let icons_changed = self.state.replace_slot_icons(icons);
        self.sync_managed_slot_timer(host)?;
        Ok(changed || icons_changed)
    }

    pub(crate) fn tick_managed_slots(&mut self, host: HWND) -> WinResult<()> {
        let _ = unsafe { KillTimer(host, MANAGED_SLOT_TIMER) };
        self.managed_slot_timer = None;
        self.state.tick_slots(Instant::now());
        self.sync_managed_slot_timer(host)
    }

    pub(crate) fn sync_managed_slot_timer(&mut self, host: HWND) -> WinResult<()> {
        let deadline = self.state.slots.next_deadline();
        if self.managed_slot_timer == deadline {
            return Ok(());
        }
        if self.managed_slot_timer.take().is_some() {
            let _ = unsafe { KillTimer(host, MANAGED_SLOT_TIMER) };
        }
        if let Some(deadline) = deadline {
            let delay = deadline.saturating_duration_since(Instant::now()).as_millis().max(1) as u32;
            set_timer(host, MANAGED_SLOT_TIMER, delay)?;
            self.managed_slot_timer = Some(deadline);
        }
        Ok(())
    }

    pub(crate) fn slot_wheel(&mut self, point: POINT, forward: bool) -> Option<bool> {
        let (frame, scale) = self.island_frame()?;
        frame.slot_wheel(point.x as f32 * scale, point.y as f32 * scale, &mut self.state, forward)
    }

    pub(crate) fn apply_plugin_payload(&mut self, host: HWND, config: &AppConfig, payload: PluginUiPayload) -> WinResult<bool> {
        match payload {
            PluginUiPayload::Registrations { widgets, cards } => {
                if let Err(error) = self.dock.update_plugin_widgets(widgets) {
                    eprintln!("Unable to update plugin Dock widgets: {error}");
                }
                Ok(self.state.update_plugin_cards(cards))
            }
            PluginUiPayload::Toast(toast) => {
                if !config.island.enabled {
                    return Ok(false);
                }
                let channel =
                    super::signal_probes::classify_notify_channel(&toast.title, &toast.detail);
                self.push_notify_pulse(channel);
                self.state.show_toast(IslandToast {
                    title: toast.title,
                    detail: toast.detail,
                    expires_at: Instant::now() + Duration::from_millis(u64::from(toast.duration_ms)),
                });
                self.arm_toast(host)?;
                Ok(true)
            }
        }
    }

    pub(crate) fn sync_companion_timer(&mut self, host: HWND) -> WinResult<()> {
        let interval = self.state.companion_timer_ms().filter(|interval| *interval != 60_000 || self.visible);
        if self.companion_timer != interval {
            if self.companion_timer.take().is_some() {
                let _ = unsafe { KillTimer(host, COMPANION_TIMER) };
            }
            if let Some(interval) = interval {
                set_timer(host, COMPANION_TIMER, interval)?;
                self.companion_timer = Some(interval);
            }
        }
        Ok(())
    }

    pub(crate) fn configure_dock(&mut self, config: &AppConfig) {
        if let Err(error) = self.dock.configure(config) {
            eprintln!("Unable to configure the Dock: {error}");
        }
    }

    pub(crate) fn refresh_dock_work_areas(&mut self) {
        if let Err(error) = self.dock.refresh_work_areas() {
            eprintln!("Unable to refresh Dock work areas: {error}");
        }
    }

    pub(crate) fn refresh_dock_displays(&mut self, config: &AppConfig) {
        match self.dock.refresh_displays(config) {
            Ok(true) => self.sync_dock(config),
            Ok(false) => {}
            Err(error) => eprintln!("Unable to refresh Dock displays: {error}"),
        }
    }

    pub(crate) fn sync_dock(&mut self, config: &AppConfig) {
        if let Err(error) = self.dock.environment(
            self.show_windows,
            self.state.light_mode,
            config.general.exclude_from_capture,
            true,
            config.general.game_mode_suspend,
        ) {
            eprintln!("Unable to update the Dock: {error}");
        }
    }

    pub(crate) fn flush_dock(&mut self) {
        if let Err(error) = self.dock.flush(&mut self.device) {
            eprintln!("Unable to draw the Dock: {error}");
            self.dock.disable();
        }
    }

    pub(crate) fn frame_dock(&mut self) {
        if let Err(error) = self.dock.frame() {
            eprintln!("Unable to advance the Dock animation: {error}");
            self.dock.disable();
        } else {
            self.flush_dock();
        }
    }

    pub(crate) fn refresh_endpoints(&mut self, config: &Audio) -> bool {
        self.audio_endpoints_refreshed = true;
        refresh_endpoints(&mut self.state, config)
    }

    pub(crate) fn flush_audio_endpoints(&mut self, config: &AppConfig) {
        if std::mem::take(&mut self.audio_endpoints_refreshed) {
            self.dock.on_audio(config);
        }
    }

    fn motion_allowed(config: &Island) -> bool {
        if !companion_motion::enabled(config) {
            return false;
        }
        // 仅在初始化、配置变更或系统通知时读取 Windows 动效偏好，逐帧不调用系统接口。
        let mut enabled = windows::Win32::Foundation::BOOL(1);
        let result = unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some(std::ptr::from_mut(&mut enabled).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        };
        result.is_err() || enabled.as_bool()
    }

    pub(crate) fn refresh_companion_motion(&mut self, config: &Island) {
        if Self::motion_allowed(config) {
            self.companion_motion.get_or_insert_default();
        } else if self.companion_motion.take().is_some() {
            self.state.gaze = self.timeline_signals.cursor_rel.map_or([0.; 2], |(x, y)| [x, y]);
        }
    }

    pub(crate) fn apply_config(&mut self, previous: &AppConfig, config: &AppConfig) {
        if previous.island.bubble_ai.personas.active != config.island.bubble_ai.personas.active
            || previous.island.companion_preferences.enabled != config.island.companion_preferences.enabled
            || previous.island.robot_companionship != config.island.robot_companionship
        {
            // 切换人格时丢弃上一位尚未处理的触摸，长按也不降级为一次轻戳。
            self.cancel_robot_press();
            self.timeline_signals.touch = Default::default();
            if let Some(motion) = &mut self.companion_motion {
                *motion = CompanionMotion::default();
            }
        }
        self.refresh_companion_motion(&config.island);
        self.companion.configure(&config.island);
        if previous.island.companion_preferences.proactivity != config.island.companion_preferences.proactivity
            || !config.island.companion_preferences.adaptive
        {
            self.companion.clear_temp_mute();
        }
        if previous.island.companion_preferences.chat_sync_enabled
            && !config.island.companion_preferences.chat_sync_enabled
        {
            lumi_core::bubble_chat_bridge::clear_bridge();
        }
        self.bubble_copy
            .set_proactivity(config.island.companion_preferences.proactivity);
        self.bubble_copy.set_min_ambient_interval(
            if config.island.companion_preferences.enabled
                || config.island.companion_preferences.interval_seconds > 0
            {
                config.island.companion_preferences.global_interval_secs()
            } else {
                u64::from(
                    config
                        .island
                        .companion_preferences
                        .proactivity
                        .suggested_interval_secs(),
                )
            },
        );
        if previous.island.bubble_ai != config.island.bubble_ai
            || previous.island.companion_preferences != config.island.companion_preferences
            || previous.island.robot_bubbles != config.island.robot_bubbles
            || previous.island.robot_companionship != config.island.robot_companionship
            || previous.island.robot_companion_style != config.island.robot_companion_style
        {
            self.bubble_ai.cancel_pending();
            self.bubble_ai.invalidate_schedule();
            self.pending_ambient = None;
        }
        self.state.sync_monitor_settings(
            &config.island, &config.quota, &config.devices, &config.weather,
        );
        if previous.dock != config.dock || previous.aesthetics != config.aesthetics {
            self.configure_dock(config);
        }
        self.state.apply_timing(&config.island);
        if self.settings_preview && (previous.island.entrance_animation != config.island.entrance_animation
            || previous.island.robot_face_motion != config.island.robot_face_motion)
        {
            self.state.play_entrance(&config.island);
        }
        self.state.set_expanded_dimensions(&config.island);
        if previous.island.monitor != config.island.monitor {
            self.stop_frames();
            self.monitor = configured_monitor(&config.island.monitor);
            self.docked_by_drag = false;
            self.state.reset_edge_anchor();
        }
        let edge = if previous.island.edge != config.island.edge {
            self.state.reset_edge_anchor();
            DockEdge::parse(&config.island.edge)
        } else {
            self.state.edge()
        };
        self.state.set_dock(edge, &config.island.style);
        if config.island.hover_dwell_ms != previous.island.hover_dwell_ms {
            self.state
                .apply_hover_dwell(previous.island.hover_dwell_ms, config.island.hover_dwell_ms);
        }
        self.state.set_lyrics_enabled(config.island.show_lyrics);
        if previous.visualizer.style != config.visualizer.style
            && let Some(spectrum) = &mut self.spectrum
        {
            let bars = spectrum.state.bars;
            spectrum.state.update_borderless(&bars, 0.04, &config.visualizer);
        }
        if !config.visualizer.enabled {
            self.reset_spectrum_window();
            self.spectrum = None;
            self.state.clear_spectrum();
        } else if previous.visualizer.topmost != config.visualizer.topmost
            || previous.visualizer.mount != config.visualizer.mount
            || previous.visualizer.can_edit_layout() != config.visualizer.can_edit_layout()
            || previous.general.exclude_from_capture != config.general.exclude_from_capture
        {
            self.reset_spectrum_window();
        } else if (previous.visualizer.position != config.visualizer.position
            || previous.visualizer.size != config.visualizer.size
            || previous.visualizer.anchor != config.visualizer.anchor
            || previous.visualizer.size_mode != config.visualizer.size_mode
            || previous.visualizer.height_px != config.visualizer.height_px
            || previous.island.monitor != config.island.monitor)
            && let Some(spectrum) = &mut self.spectrum
        {
            spectrum.placement = None;
            spectrum.drag = None;
        }
    }

    pub(crate) fn on_dpi_changed(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        self.island_bounds = None;
        self.bubble_island_hit = None;
        self.sidecar_anchor = None;
        self.redraw(host, config)?;
        if self.bubble_state.is_visible() {
            self.draw_bubble_overlay(host, config)?;
        }
        Ok(())
    }

    pub(crate) fn display_changed(&mut self, config: &Island) {
        self.cancel_robot_press();
        self.stop_frames();
        self.island_bounds = None;
        self.bubble_island_hit = None;
        self.sidecar_anchor = None;
        self.top_windows = None;
        self.avoidance = Avoidance::Clear;
        // 显示器插拔或 DPI 缩放变化后立即隐藏旧坐标气泡，避免残留在失效屏幕区域。
        self.hide_bubble(None, false);
        self.reset_spectrum_window();
        if self.drag.take().is_some() {
            self.state.cancel_drag();
        }
        self.cancel_content_drag();
        let monitor_missing = monitor_rect(self.monitor).is_none();
        if !self.docked_by_drag || monitor_missing {
            if monitor_missing {
                self.docked_by_drag = false;
            }
            self.monitor = configured_monitor(&config.monitor);
        }
    }

    pub(crate) fn set_visibility(
        &mut self,
        host: HWND,
        config: &AppConfig,
        show_windows: bool,
        foreground: ForegroundWindow,
    ) -> WinResult<()> {
        let was_fullscreen = self.foreground.state == ForegroundState::Fullscreen;
        self.foreground = foreground;
        self.top_windows = None;
        let fullscreen = foreground.fullscreen_on(self.monitor);
        let now_fullscreen = foreground.state == ForegroundState::Fullscreen;
        match (was_fullscreen, now_fullscreen) {
            (false, true) => {
                self.timeline_signals.fullscreen_since = Some(Instant::now());
            }
            (true, false) => {
                if let Some(since) = self.timeline_signals.fullscreen_since.take() {
                    let secs = Instant::now().saturating_duration_since(since).as_secs() as u32;
                    self.push_fullscreen_exit(secs);
                }
            }
            _ => {}
        }
        let desktop = foreground.state == ForegroundState::Desktop
            || (foreground.state == ForegroundState::Fullscreen && !fullscreen);
        self.show_windows = show_windows;
        self.overlays_allowed = show_windows && !(config.general.game_mode_suspend && fullscreen);
        let monitor = match config.visualizer.display.as_str() {
            "primary" => configured_monitor("primary"),
            "secondary" => lumi_core::display::monitors().into_iter()
                .find(|m| !m.primary).map_or_else(|| configured_monitor("primary"), |m| m.handle),
            "" | "island" => self.monitor,
            name => lumi_core::display::monitors().into_iter()
                .find(|m| m.matches_name(name))
                .map_or(self.monitor, |m| m.handle),
        };
        if monitor != self.spectrum_monitor {
            self.reset_spectrum_window();
            self.spectrum_monitor = monitor;
        }
        self.spectrum_allowed = show_windows && !((config.general.game_mode_suspend
            || config.visualizer.pause_fullscreen) && foreground.fullscreen_on(monitor));
        self.spectrum_battery = config.visualizer.battery_saver && lumi_audio::loopback::on_battery();
        self.island_allowed = self.overlays_allowed && config.island.enabled;
        let policy = config.island.app_open_policy.as_str();
        self.edge_reveal = !desktop && !self.settings_preview && policy == "hide";
        let pixel_shift = self.island_allowed && config.general.oled_pixel_shift;
        match (pixel_shift, self.oled_offset) {
            (true, None) => {
                self.oled_offset = Some(0);
                set_timer(host, OLED_TIMER, 60_000)?;
            }
            (false, Some(_)) => {
                self.oled_offset = None;
                let _ = unsafe { KillTimer(host, OLED_TIMER) };
            }
            _ => {}
        }
        self.hover_expand = self.island_allowed
            && !fullscreen
            && !self.settings_preview
            && (desktop || policy != "click_only");
        self.state
            .set_edge_interaction(self.island_allowed, self.hover_expand, self.edge_reveal);
        if self.state.mode() == IslandMode::Hidden {
            if self.drag.take().is_some() {
                self.state.cancel_drag();
            }
            self.cancel_content_drag();
        }

        self.island_base_topmost = self.settings_preview || desktop || policy != "demote";

        if self.exclude_from_capture != config.general.exclude_from_capture {
            self.exclude_from_capture = config.general.exclude_from_capture;
            if let Some(window) = &self.window {
                window.capture_excluded(self.exclude_from_capture)?;
            }
            if let Some(bubble_window) = &self.bubble_window {
                bubble_window.capture_excluded(self.exclude_from_capture)?;
            }
        }
        if !config.island.robot_bubbles || !config.island.enabled {
            self.bubble_ai.cancel_pending();
            self.pending_ambient = None;
            self.hide_bubble(Some(host), true);
        } else if !self.island_allowed || fullscreen {
            // 全屏或游戏模式下立即撤下气泡并取消在途 L3 问候，保证零意外遮挡。
            self.bubble_ai.cancel_pending();
            self.pending_ambient = None;
            self.hide_bubble(Some(host), false);
        }

        if config.visualizer.enabled {
            self.spectrum.get_or_insert_with(DesktopSpectrum::default);
            self.sync_spectrum_accent(&config.visualizer);
        } else if self.spectrum.take().is_some()
            && let Some(device) = &self.device
        {
            // 关闭桌面频谱后立即释放窗口与显存资源。
            device.trim();
        }
        if !self.spectrum_allowed
            && let Some(window) = self.spectrum.as_mut().and_then(|s| s.window.as_mut())
        {
            window.set_visible(false);
            if let Some(device) = &self.device {
                device.trim();
            }
        }

        self.redraw(host, &config.island)?;
        if !config.island.enabled {
            self.hide_bubble(Some(host), true);
            self.file_drop = None;
            self.window = None;
            if self.spectrum.as_ref().is_none_or(|s| s.window.is_none()) {
                self.device = None;
            }
        }
        self.check_hover(host, config)?;
        self.redraw_spectrum(host, config);
        self.pin_desktop_spectrum(config.visualizer.can_edit_layout());
        self.sync_dock(config);
        Ok(())
    }

    pub(crate) fn update_foreground_geometry(
        &mut self,
        host: HWND,
        config: &AppConfig,
        foreground: ForegroundWindow,
    ) -> WinResult<()> {
        self.top_windows = None;
        let top = self.state.edge() == DockEdge::Top;
        if self.foreground == foreground && !top {
            return Ok(());
        }
        self.foreground = foreground;
        if self.sync_avoidance(&config.island) {
            self.redraw(host, &config.island)?;
            self.check_hover(host, config)?;
        }
        Ok(())
    }

    fn sync_avoidance(&mut self, config: &Island) -> bool {
        let active = self.island_allowed
            && !self.chat_docked
            && !self.settings_preview
            && self.foreground.state != ForegroundState::Fullscreen
            && self.state.mode() != IslandMode::Hidden;
        let can_shift = active && config.auto_avoidance;
        let can_squeeze = active
            && self.foreground.state == ForegroundState::AppOpen
            && config.foreground_squeeze_enabled();
        let edge = self.state.edge();
        let top = edge == DockEdge::Top;
        let maximized_here = !top
            && self.foreground.maximized
            && self.foreground.monitor == Some(self.monitor);
        if can_shift
            && self.visible
            && !self.avoidance.is_squeezed()
            && (self.drag.is_some()
                || self.content_drag.is_some()
                || self.state.robot.is_drag_hover()
                || ((self.state.mode() == IslandMode::Expanded
                    || (self.state.mode() == IslandMode::Idle
                        && self.state.hover_deadline().is_some()))
                    && !maximized_here))
        {
            return false;
        }
        let maximized = maximized_here && self.foreground.state == ForegroundState::AppOpen;
        let (next, peek_blocked) = if !can_shift && !can_squeeze {
            (Avoidance::Clear, false)
        } else if maximized {
            (Avoidance::Covered, false)
        } else if top || self.foreground.state == ForegroundState::AppOpen {
            let monitor = self.monitor_bounds();
            let dpi = self.dpi();
            let resample = top && self.top_windows.as_ref().is_none_or(|(area, _)| *area != monitor);
            if resample {
                self.top_windows = Some((monitor, visible_windows_on(monitor)));
            }
            let resolve = |island| {
                if top {
                    let (_, windows) = self.top_windows.as_ref().unwrap();
                    let next = Avoidance::resolve_top_windows(island, monitor, windows, dpi);
                    if resample && window_avoidance_trace() {
                        let occupied = top_occupied_intervals(island, monitor, windows);
                        eprintln!("Island capsule={island:?}, occupied={occupied:?}, avoidance={next:?}");
                    }
                    next
                } else if let Some(window) = self.foreground.visible_bounds {
                    self.avoidance.resolve(island, monitor, window, edge, dpi)
                } else {
                    Avoidance::Clear
                }
            };
            if can_shift && let Some((peek, standby)) = self.state.peek_avoidance_bounds(monitor, dpi) {
                resolve_peek_avoidance(peek, standby, can_squeeze, resolve)
            } else {
                (resolve(self.state.target_bounds(monitor, dpi)), false)
            }
        } else {
            (Avoidance::Clear, false)
        };
        let next = next.for_interaction(can_shift, can_squeeze);
        let previous = self.avoidance;
        let mode_changed = self.state.set_peek_blocked(peek_blocked);
        let presentation_changed = self.state.sync_squeeze(
            next.squeeze_level().map(|level| (level, maximized)),
            config,
        );
        if previous == next {
            return mode_changed || presentation_changed;
        }
        self.state.robot.set_avoidance_face(match next {
            Avoidance::Clear | Avoidance::HalfSqueezed | Avoidance::Covered => None,
            Avoidance::Near
                if !matches!(
                    previous,
                    Avoidance::Shifted(_) | Avoidance::HalfSqueezed | Avoidance::Covered
                ) =>
            {
                Some(Expression::Wary)
            }
            Avoidance::Near => None,
            Avoidance::Shifted(_) => Some(Expression::Yielding),
        });
        if (can_shift || can_squeeze)
            && matches!(
                previous,
                Avoidance::Shifted(_) | Avoidance::HalfSqueezed | Avoidance::Covered
            )
            && matches!(next, Avoidance::Clear | Avoidance::Near)
        {
            self.state.robot.event_react(Expression::Relieved, 1.2);
        }
        if previous.is_squeezed()
            && !next.is_squeezed()
            && (active || self.settings_preview)
            && self.foreground.state != ForegroundState::Fullscreen
        {
            self.state.play_entrance(config);
        }
        self.avoidance = next;
        true
    }

    fn island_layout_monitor(&self) -> RECT {
        let monitor = self.monitor_bounds();
        if self.chat_docked { return monitor; }
        let edge = self.state.edge();
        let dpi = self.dpi();
        let current = self.state.compute_bounds(monitor, dpi);
        let target = self.state.target_bounds(monitor, dpi);
        let bounds = RECT {
            left: current.left.min(target.left),
            top: current.top.min(target.top),
            right: current.right.max(target.right),
            bottom: current.bottom.max(target.bottom),
        };
        self.avoidance.clamped_layout_monitor(monitor, bounds, edge)
    }

    pub(crate) fn hide_island(&mut self) {
        self.cancel_robot_press();
        self.hide_bubble(None, false);
        self.dock.set_island_regions(None, None);
        self.stop_frames();
        if self.visible {
            self.visible = false;
            self.timeline_signals.cursor_rel = None;
            if let Some(motion) = &mut self.companion_motion {
                *motion = CompanionMotion::default();
            }
            self.state.hovered_hit = None;
            self.state.gaze = [0.0; 2];
            self.state.audio_energy = 0.0;
            if let Some(window) = &mut self.window {
                window.set_visible(false);
            }
            if let Some(device) = &self.device {
                device.trim();
            }
        }
    }

    pub(crate) fn dpi(&self) -> u32 {
        monitor_dpi(self.monitor)
            .or_else(|| monitor_dpi(configured_monitor("primary")))
            .unwrap_or(96)
            .max(96)
    }

    pub(crate) fn update_hover_region(&mut self, host: HWND, island: Option<RECT>) {
        let monitor = self.monitor_bounds();
        let dpi = self.dpi();
        // 隐藏模式的唤回区始终跟随原始停靠位置，避让后的岛体另行参与命中。
        let layout_monitor = if self.edge_reveal { monitor } else { self.island_layout_monitor() };
        let (mut mid_x, mut mid_y) = self.state.anchor_center_pixels(layout_monitor, dpi);
        let squeezed = self.avoidance.is_squeezed();
        let half_span = to_pixels(
            match self.avoidance {
                Avoidance::HalfSqueezed => 56.0,
                Avoidance::Covered => 48.0,
                _ => 118.0,
            },
            dpi,
        );
        let depth = to_pixels(
            match self.avoidance {
                Avoidance::HalfSqueezed => 22.0,
                Avoidance::Covered => 14.0,
                _ => 5.0,
            },
            dpi,
        )
        .max(1);
        if squeezed || self.edge_reveal {
            let anchor = self.state.edge_anchor();
            let center = |start: i32, end: i32| {
                let span = end - start;
                let inset = half_span.min(span / 2);
                (start + (span as f32 * anchor).round() as i32).clamp(start + inset, end - inset)
            };
            mid_x = center(monitor.left, monitor.right);
            mid_y = center(monitor.top, monitor.bottom);
        }
        let trigger = match self.state.edge() {
            DockEdge::Top => RECT {
                left: mid_x - half_span,
                right: mid_x + half_span,
                top: monitor.top,
                bottom: monitor.top + depth,
            },
            DockEdge::Bottom => RECT {
                left: mid_x - half_span,
                right: mid_x + half_span,
                top: monitor.bottom - depth,
                bottom: monitor.bottom,
            },
            DockEdge::Left => RECT {
                left: monitor.left,
                right: monitor.left + depth,
                top: mid_y - half_span,
                bottom: mid_y + half_span,
            },
            DockEdge::Right => RECT {
                left: monitor.right - depth,
                right: monitor.right,
                top: mid_y - half_span,
                bottom: mid_y + half_span,
            },
        };
        let trigger = (self.hover_expand && !self.chat_docked && !self.state.is_click_expanded()).then_some(trigger);
        self.dock.set_island_regions(self.island_topmost.then_some(island).flatten(), trigger);
        set_hover_region(self.mouse_hook.is_some().then_some(HoverRegion {
            host,
            trigger,
            watch_click: self.state.is_click_expanded(),
            island,
        }));
    }

    pub(crate) fn check_hover(&mut self, host: HWND, config: &AppConfig) -> WinResult<()> {
        let _ = unsafe { KillTimer(host, HOVER_TIMER) };
        if lumi_core::desktop_layout::editing() {
            if self.state.mode() == IslandMode::Expanded && !self.chat_docked {
                self.state.collapse();
                self.redraw(host, &config.island)?;
            }
            return Ok(());
        }
        if self.settings_preview || self.drag.as_ref().is_some_and(|drag| drag.active) {
            return Ok(());
        }
        let Some(region) = hover_region() else {
            return Ok(());
        };
        let mut point = POINT::default();
        let within_region = unsafe { GetCursorPos(&mut point) }.is_ok() && region.contains(point);
        set_pointer_inside(within_region);
        let inside = self.drag.is_some()
            || self.content_drag.is_some()
            || (within_region
                && (self.edge_reveal
                    || self.avoidance.is_squeezed()
                    || self.state.mode() == IslandMode::Expanded
                    || !self.dock.holds_pointer(point)));
        let now = Instant::now();
        let dwell = Duration::from_millis(u64::from(config.island.hover_dwell_ms));
        if self.state.update_hover(inside, now, dwell) {
            if self.state.mode() == IslandMode::Expanded {
                self.refresh_endpoints(&config.audio);
            }
            self.redraw(host, &config.island)?;
        }
        if let Some(deadline) = self.state.hover_deadline() {
            let ms = deadline.saturating_duration_since(now).as_millis();
            set_timer(host, HOVER_TIMER, ms.clamp(1, 0x7fff_ffff) as u32)?;
        }
        Ok(())
    }

    pub(crate) fn sync_panel_timer(&mut self, host: HWND) -> WinResult<()> {
        let playing = self
            .state
            .media
            .as_ref()
            .is_some_and(|media| media.is_playing);
        let interval = if self.island_allowed {
            match self.state.mode() {
                IslandMode::Expanded
                    if playing
                        && self.state.current_page() == IslandPage::Media
                        && self
                            .state
                            .progress
                            .is_none_or(|progress| progress.fraction(true) < 1.0) =>
                {
                    Some(PanelTimer::Progress)
                }
                _ => None,
            }
        } else {
            None
        };
        if interval == self.panel_timer {
            return Ok(());
        }
        let _ = unsafe { KillTimer(host, PANEL_TIMER) };
        self.panel_timer = interval;
        if let Some(interval) = interval {
            let millis = match interval {
                PanelTimer::Progress => 1000,
            };
            set_timer(host, PANEL_TIMER, millis)?;
        }
        Ok(())
    }

    pub(crate) fn sync_lyric_timer(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        let now = Instant::now();
        let deadline = self
            .island_allowed
            .then(|| self.state.lyric_refresh_delay(config, now))
            .flatten()
            .map(|delay| now + delay);
        if self
            .lyric_deadline
            .zip(deadline)
            .is_some_and(|(old, new)| old.max(new) - old.min(new) < Duration::from_millis(5))
            || (self.lyric_deadline.is_none() && deadline.is_none())
        {
            return Ok(());
        }
        if self.lyric_deadline.take().is_some() {
            let _ = unsafe { KillTimer(host, LYRIC_TIMER) };
        }
        if let Some(deadline) = deadline {
            let ms = (deadline - now).as_millis().saturating_add(1);
            set_timer(host, LYRIC_TIMER, ms.clamp(10, 0x7fff_ffff) as u32)?;
            self.lyric_deadline = Some(deadline);
        }
        Ok(())
    }

    pub(crate) fn monitor_bounds(&self) -> RECT {
        monitor_rect(self.monitor)
            .or_else(|| monitor_rect(configured_monitor("primary")))
            .unwrap_or_default()
    }

    pub(crate) fn matches_window(&self, source: WPARAM) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.hwnd().0 as usize == source.0)
    }

    pub(crate) fn matches_bubble_window(&self, source: WPARAM) -> bool {
        self.bubble_window
            .as_ref()
            .is_some_and(|window| window.hwnd().0 as usize == source.0)
    }

    #[allow(dead_code)]
    pub(crate) fn push_notify_pulse(&mut self, channel: NotifyChannel) {
        let now = Instant::now();
        self.timeline_signals.notify_channel = Some(channel);
        self.timeline_signals.notify_timestamps.push_back(now);
        self.timeline_signals.prune_windows(now);
    }

    #[allow(dead_code)]
    pub(crate) fn push_clipboard_pulse(&mut self, kind: ClipboardKind) {
        let now = Instant::now();
        self.timeline_signals.clipboard_event = Some(kind);
        if kind == ClipboardKind::Text {
            self.timeline_signals.clipboard_text_timestamps.push_back(now);
        }
        self.timeline_signals.prune_windows(now);
    }

    #[allow(dead_code)]
    pub(crate) fn push_volume_edge(&mut self, edge: VolumeEdge) {
        self.timeline_signals.volume_edge = Some(edge);
    }

    #[allow(dead_code)]
    pub(crate) fn push_fullscreen_exit(&mut self, secs: u32) {
        self.timeline_signals.last_fullscreen_secs = Some(secs);
    }

    #[allow(dead_code)]
    pub(crate) fn set_dnd_enabled(&mut self, enabled: bool) {
        self.timeline_signals.dnd_enabled = enabled;
    }

    #[allow(dead_code)]
    pub(crate) fn set_network_online(&mut self, online: bool) {
        self.timeline_signals.network_online = online;
        if !online {
            self.companion.story.disconnected();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn set_cpu_load_pct(&mut self, pct: u8) {
        self.timeline_signals.cpu_load_pct = pct.min(100);
    }

    fn sync_robot_activity(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        // 规范 1.3.2：Quiet 模式不断链，仅关闭伴随轮询，仍保持 TimelineRegistry 驱动 Alert 与 Interactive 交互。
        // 开启气泡时即使关闭了小表情，也保持轮询以驱动时间线气泡与 L3 AI 气泡回传。
        let enabled = (config.robot_expressions || config.robot_bubbles)
            && self.island_allowed
            && self.visible
            && !self.foreground.fullscreen_on(self.monitor)
            && (!self.avoidance.is_squeezed() || config.robot_bubbles)
            && !self.state.standby_bar()
            && self.state.mode() != IslandMode::Hidden;
        if enabled == self.robot_activity_timer {
            return Ok(());
        }
        if enabled {
            set_timer(host, ROBOT_ACTIVITY_TIMER, 500)?;
        } else {
            let _ = unsafe { KillTimer(host, ROBOT_ACTIVITY_TIMER) };
            self.robot_activity = RobotActivity::default();
            self.timeline_signals.touch = Default::default();
            self.timeline_signals.last_cursor = None;
            self.side_dodge = SideDodge::default();
            self.state.set_companion_mood(None);
            self.state
                .robot
                .set_mood_details(lumi_island::GestureOverride::Auto, None, false);
            self.timeline_signals.drain_pulses();
        }
        self.robot_activity_timer = enabled;
        Ok(())
    }

    pub(crate) fn on_session_resumed_from_sleep(&mut self) {
        self.timeline_signals.session_resumed_from_sleep = true;
    }

    fn build_timeline_context(&mut self, config: &Island) -> TimelineContext {
        let now = Instant::now();
        let probes = self.signal_probes.sample(now);
        self.set_dnd_enabled(probes.dnd_enabled);
        self.set_network_online(probes.network_online);
        self.set_cpu_load_pct(probes.cpu_load_pct);
        if let Some(kind) = probes.clipboard_event {
            self.push_clipboard_pulse(kind);
        }
        if probes.foreground_activity != self.fg_activity_current {
            self.fg_activity_current = probes.foreground_activity;
            self.fg_activity_since = Some(now);
        } else if self.fg_activity_since.is_none() {
            self.fg_activity_since = Some(now);
        }
        self.timeline_signals.sample_system_habits(now);
        self.timeline_signals.prune_windows(now);

        let local = unsafe { GetLocalTime() };
        let local_minute = local.wHour * 60 + local.wMinute;
        let weekday = if local.wDayOfWeek == 0 {
            7
        } else {
            local.wDayOfWeek as u8
        };

        let mut last_input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        let idle_secs = if unsafe { GetLastInputInfo(&mut last_input) }.as_bool() {
            unsafe { GetTickCount() }.wrapping_sub(last_input.dwTime) / 1000
        } else {
            0
        };

        let (active_streak_secs, typing_streak_secs) = self.robot_activity.streak_metrics();
        let avoidance_side = SideDodge::detect_avoidance_side(self.island_bounds);
        let pointer_held_on_robot_ms = self.timeline_signals.touch.held_ms(now);
        let (robot_hold_released, robot_petted) = self.timeline_signals.touch.take_gestures(now);

        let weather_expression = self
            .state
            .current_weather_expression()
            .or_else(|| self.state.current_slot_expression());

        TimelineContext {
            bubbles_enabled: config.robot_bubbles && config.robot_companionship,
            companion_style: config.companion_style(),
            video_playing: self.state.video_playing(),
            music_playing: self
                .state
                .media
                .as_ref()
                .is_some_and(|m| m.is_playing && !m.is_video),
            in_work_hours: self.state.in_work_hours(),
            avoidance_near: self.avoidance == Avoidance::Near,
            avoidance_shifted: matches!(self.avoidance, Avoidance::Shifted(_)),
            avoidance_covered: self.avoidance.is_squeezed(),
            foreground_fullscreen: self.foreground.state == ForegroundState::Fullscreen,
            foreground_maximized: self.foreground.maximized,
            auth_status: probes.auth_status,
            camera_on: probes.camera_on,
            mic_on: probes.mic_on,
            dnd_enabled: self.timeline_signals.dnd_enabled,
            avoidance_side,
            local_minute,
            weekday,
            idle_secs,
            active_streak_secs,
            typing_streak_secs,
            cursor_rel: self.timeline_signals.cursor_rel,
            cursor_speed_px_s: self.timeline_signals.cursor_speed_px_s,
            pointer_held_on_robot_ms,
            robot_hold_released,
            robot_petted,
            poke_triggered: self.timeline_signals.poke_pulse,
            drag_hovering: self.state.robot.is_drag_hover(),
            audio_energy: self.state.audio_energy,
            weather_expression,
            network_online: self.timeline_signals.network_online,
            cpu_load_pct: self.timeline_signals.cpu_load_pct,
            current_expression: self.state.robot.current_reaction_expression(),
            notify_channel: self.timeline_signals.notify_channel,
            notify_burst_5s: self
                .timeline_signals
                .notify_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            clipboard_event: self.timeline_signals.clipboard_event,
            clipboard_text_burst_4s: self
                .timeline_signals
                .clipboard_text_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            volume_edge: self.timeline_signals.volume_edge,
            last_fullscreen_secs: self.timeline_signals.last_fullscreen_secs,
            last_lock_away_secs: self.timeline_signals.last_lock_away_secs,
            session_resumed_from_sleep: self.timeline_signals.session_resumed_from_sleep,
            backspace_burst_2s: self
                .timeline_signals
                .backspace_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            backspace_hold_ms: self
                .timeline_signals
                .backspace_hold_start
                .map_or(0, |t| now.saturating_duration_since(t).as_millis() as u32),
            caps_lock_on: self.timeline_signals.caps_lock_on,
            caps_alpha_burst_5s: self
                .timeline_signals
                .caps_alpha_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            foreground_switch_burst_3s: self
                .timeline_signals
                .fg_switch_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            window_shake_active: self.timeline_signals.window_shake_active,
            island_dragging: self.drag.as_ref().is_some_and(|d| d.active),
            island_drag_vx: self
                .drag
                .as_ref()
                .filter(|d| d.active)
                .map_or(0.0, |d| d.velocity_dips.0),
            island_drag_reversals_1500ms: self
                .timeline_signals
                .drag_reversal_timestamps
                .len()
                .min(u8::MAX as usize) as u8,
            island_drag_wall_hit: self.timeline_signals.island_drag_wall_hit,
        }
    }

    /// 只有空闲时才衔接动作。这里不发布事件，预备动作和余韵都不推进共同经历。
    fn poll_companion_motion(
        &mut self,
        ctx: &TimelineContext,
        idle: bool,
        busy: bool,
        reaction: Option<&str>,
    ) -> bool {
        let Some(motion) = &mut self.companion_motion else {
            return false;
        };
        if ctx.dnd_enabled || ctx.foreground_fullscreen || ctx.avoidance_covered || self.settings_preview {
            let changed = motion.gaze.approach(None);
            *motion = CompanionMotion::default();
            return changed;
        }
        let available = idle && !ctx.music_playing && !ctx.video_playing
            && !ctx.island_dragging && !ctx.drag_hovering;
        // 连续忙碌期间暂停岛外靠近偷看，避免光标路过频繁分散注意力。
        let nearby = self.sidecar_anchor.as_ref()
            .filter(|_| !busy && available && ctx.cursor_rel.is_none() && self.state.mode() != IslandMode::Expanded)
            .and_then(|a| self.robot_activity.nearby_gaze(a.bounds, a.dpi));
        let changed = motion.gaze.approach(nearby);
        if !available || reaction.is_some_and(|id| id != "petting_and_hold") {
            motion.interrupt();
        } else if reaction.is_none() {
            let now = Instant::now();
            let rubbing = self.timeline_signals.touch.petting_in_progress(now);
            motion.notice(&mut self.state.robot, rubbing, now);
            motion.settle_with_busy(&mut self.state.robot, now, busy);
        }
        changed
    }

    pub(crate) fn poll_robot_activity(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        if self.robot_activity_timer {
            let timeline_ctx = self.build_timeline_context(config);
            let (reg_mood, reg_reaction) = self.timeline_registry.tick(500, &timeline_ctx);
            // 用户已开始新互动，即使只显示表情，也不补发上一个场景的云端问候。
            if timeline_ctx.robot_hold_released || timeline_ctx.robot_petted {
                self.bubble_ai.cancel_pending();
                self.pending_ambient = None;
            }
            // 规范 1.3.1：本轮 tick 结束后立即清空所有单 tick 脉冲。
            self.timeline_signals.drain_pulses();

            let allow_companion = config.robot_companionship
                && config.companion_style() != lumi_core::config::RobotCompanionStyle::Quiet
                && (!config.companion_preferences.fullscreen_mute
                    || !self.timeline_signals.dnd_enabled);

            let dodge = if allow_companion && !self.timeline_registry.has_domain("window_avoidance")
            {
                self.side_dodge
                    .poll(self.island_bounds, config.companion_style())
            } else {
                Default::default()
            };
            let sample = if allow_companion {
                self.robot_activity.poll(
                    self.state.video_playing(),
                    self.state.in_work_hours(),
                    config.companion_style(),
                    self.island_bounds,
                    timeline_ctx.weather_expression,
                )
            } else {
                Default::default()
            };

            let busy = config.companion_preferences.adaptive
                && super::companionship::BusyLevel::from_streaks(
                    timeline_ctx.active_streak_secs,
                    timeline_ctx.typing_streak_secs,
                )
                .is_busy();
            let gaze_changed = self.poll_companion_motion(
                &timeline_ctx,
                reg_mood.is_none() && dodge.mood.is_none() && sample.mood.is_none()
                    && dodge.reaction.is_none() && sample.reaction.is_none(),
                busy,
                reg_reaction.as_ref().map(|r| r.source_id),
            );

            self.state
                .set_companion_mood(reg_mood.map(|m| m.mood).or(dodge.mood).or(sample.mood));
            if let Some(m) = reg_mood {
                self.state.robot.set_mood_details(m.gesture, m.fx, m.mirror_x);
            } else {
                self.state
                    .robot
                    .set_mood_details(lumi_island::GestureOverride::Auto, None, false);
            }

            if config.robot_bubbles && config.bubble_ai.l2_enabled {
                self.bubble_ai.maybe_schedule_refill(
                    &config.bubble_ai,
                    timeline_ctx.companion_style,
                    timeline_ctx.local_minute,
                );
            }
            let mute_gate_quiet = config.companion_preferences.fullscreen_mute
                && (self.timeline_signals.dnd_enabled
                    || self.foreground.state == ForegroundState::Fullscreen);
            if let Some(ready_l3) = self.bubble_ai.poll_l3(
                &config.bubble_ai,
                config.robot_bubbles && !mute_gate_quiet,
            ) {
                let event = self.pending_ambient.take();
                let l3_text = ready_l3.text.clone();
                if self.emit_bubble(host, config, ready_l3)?
                    && let Some(intent) = event.as_ref() {
                        self.record_companion_bubble(config, intent, &l3_text);
                        self.companion.shown(config, Some(intent), Instant::now());
                    }
            }
            if let Some(mut r) = reg_reaction {
                let persona = config.bubble_ai.personas.current();
                let ambient = r.priority < lumi_island::ReactionPriority::Interactive;
                if let Some(p) = persona
                    && r.priority != lumi_island::ReactionPriority::Alert
                {
                    let rule = r
                        .bubble
                        .as_ref()
                        .and_then(|b| b.0.as_ref())
                        .and_then(|i| p.events.get(i.event_key()));
                    if p.expression < 30 || rule.is_some_and(|v| v.suppress_gesture) {
                        r.gesture = lumi_island::GestureOverride::Suppress;
                        r.fx = None;
                    }
                    if let Some(face) = rule.and_then(|v| v.face) {
                        r.expression = face.expression();
                    } else if r.source_id == "petting_and_hold"
                        && matches!(
                            r.bubble.as_ref().and_then(|b| b.0.as_ref()),
                            Some(BubbleIntent::Petting)
                        )
                    {
                        r.expression = if p.expression >= 70 {
                            lumi_core::expressions::Expression::Love
                        } else if p.expression < 50 {
                            lumi_core::expressions::Expression::Shy
                        } else {
                            r.expression
                        };
                    }
                }
                use super::companionship::Mood;
                let mut mood = Mood::Neutral;
                let quiet = config.companion_preferences.fullscreen_mute
                    && (timeline_ctx.dnd_enabled || timeline_ctx.foreground_fullscreen);
                let can_observe = !quiet
                    && self.visible
                    && !self.avoidance.is_squeezed()
                    && self.state.mode() != IslandMode::Hidden;
                if can_observe && let Some(intent) = r.bubble.as_ref().and_then(|b| b.0.as_ref()) {
                    let style = if config.companion_preferences.lively {
                        super::encounters::Story::style(config)
                    } else {
                        1
                    };
                    mood = self
                        .companion
                        .observe_with_style(config, intent, style, Instant::now());
                    if mood != Mood::Neutral && persona.is_none_or(|p| {
                        p.expression >= 30 && p.events.get(intent.event_key()).is_none_or(|e| e.face.is_none())
                    }) {
                        use lumi_core::expressions::Expression;
                        r.expression = match mood {
                            Mood::Resting => Expression::Sleepy,
                            Mood::Excited => Expression::Love,
                            _ => Expression::Shy,
                        };
                        if mood == Mood::Resting {
                            r.gesture = lumi_island::GestureOverride::Suppress;
                            r.fx = None;
                        }
                    }
                }
                let story_event = r.bubble.as_ref().and_then(|b| b.0.clone()).filter(|_| {
                    let p = &config.companion_preferences;
                    can_observe
                        && allow_companion
                        && p.enabled
                        && (p.lively || p.encounters || p.bonds)
                });
                let now_story = Instant::now();
                let local_day = story_event.as_ref().map(|_| {
                    let local = unsafe { GetLocalTime() };
                    u32::from(local.wYear) * 10000
                        + u32::from(local.wMonth) * 100
                        + u32::from(local.wDay)
                });
                let beat = story_event
                    .as_ref()
                    .map(|event| {
                        let story_ctx = super::encounters::StoryContext {
                            minute: timeline_ctx.local_minute,
                            day: local_day.unwrap_or(0),
                            away_secs: timeline_ctx.last_lock_away_secs,
                            resumed_from_sleep: timeline_ctx.session_resumed_from_sleep,
                            preferred_touch: self.companion.preferred_touch(config),
                        };
                        self.companion
                            .story
                            .plan_with_context(config, event, mood, story_ctx, now_story)
                    })
                    .unwrap_or_default();
                let can_replace = story_event.as_ref().is_some_and(|e| {
                    persona.is_none_or(|p| {
                        p.expression >= 30
                            && p.events
                                .get(e.event_key())
                                .is_none_or(|v| v.face.is_none() && !v.suppress_gesture)
                    })
                });
                if can_replace && let Some(face) = beat.face {
                    r.expression = face;
                }
                let face_shown =
                    self.state.robot.accepts_reaction(r.priority) && (beat.face.is_none() || can_replace);
                if face_shown && can_replace && !self.settings_preview
                    && matches!(story_event, Some(BubbleIntent::Petting | BubbleIntent::Hold))
                    && let Some(motion) = &mut self.companion_motion
                {
                    motion.touched(r.expression, mood, now_story);
                }
                let mut story_bubble = false;
                let bubble_plan = config
                    .robot_bubbles
                    .then(|| r.to_bubble_request())
                    .flatten()
                    .and_then(|mut req| {
                        if quiet || (ambient && !allow_companion) {
                            return None;
                        }
                        let slots = BubbleSlots {
                            style: timeline_ctx.companion_style,
                            local_minute: timeline_ctx.local_minute,
                            streak_min: Some(timeline_ctx.active_streak_secs / 60),
                            cpu_pct: Some(timeline_ctx.cpu_load_pct),
                            fullscreen_min: timeline_ctx.last_fullscreen_secs.map(|s| s / 60),
                            detail: None,
                        };
                        let intent =
                            r.bubble
                                .as_ref()
                                .and_then(|b| b.0.clone())
                                .unwrap_or_else(|| {
                                    BubbleIntent::from_timeline_source(r.source_id, &req.text)
                                });
                        if ambient
                            && self.companion.muted_with_activity(
                                config,
                                &intent,
                                timeline_ctx.active_streak_secs,
                                timeline_ctx.typing_streak_secs,
                                Instant::now(),
                            )
                        {
                            return None;
                        }
                        if beat.resting_quietly
                            && persona
                                .and_then(|p| p.events.get(intent.event_key()))
                                .is_none_or(|rule| rule.lines.is_empty())
                        {
                            return None;
                        }
                        if let Some(pack_tone) = self.bubble_copy.pack_tone_for(&intent) {
                            req.tone = pack_tone;
                        }
                        let mut l2_pool = self.bubble_ai.pool_source(&config.bubble_ai);
                        let pool_ref = l2_pool
                            .as_mut()
                            .map(|p| p as &mut dyn lumi_island::BubblePoolSource);
                        req.text = self
                            .bubble_copy
                            .decide_with_mood(&intent, &slots, pool_ref, persona, ambient, beat.line.or(mood.line()))?;
                        if config.bubble_ai.l2_enabled {
                            self.bubble_ai.maybe_schedule_refill(
                                &config.bubble_ai,
                                slots.style,
                                slots.local_minute,
                            );
                        }
                        Some((intent, slots, req))
                    });
                self.state.robot.react_with_details(
                    r.expression,
                    r.duration_secs,
                    r.priority,
                    r.gesture,
                    r.fx,
                    r.mirror_x,
                    None,
                );
                if let Some((intent, slots, req)) = bubble_plan {
                    self.bubble_ai.cancel_pending();
                    self.pending_ambient = None;
                    let proactivity = config.companion_preferences.proactivity;
                    let deferred_to_l3 = beat.line.is_none()
                        && config.bubble_ai.l3_enabled
                        && persona.is_none_or(|p| {
                            p.events
                                .get(intent.event_key())
                                .is_none_or(|r| r.lines.is_empty())
                        })
                        && BubbleAiService::is_l3_whitelisted(&intent, &slots, proactivity)
                        && self.bubble_ai.request_l3(
                            &config.bubble_ai,
                            proactivity,
                            &intent,
                            &slots,
                            req.clone(),
                        );
                    self.pending_ambient = (ambient && deferred_to_l3).then(|| intent.clone());
                    let matches_story = beat.line.is_none_or(|line| req.text.contains(line));
                    let req_text = req.text.clone();
                    if !deferred_to_l3 && self.emit_bubble(host, config, req)? {
                        story_bubble = matches_story;
                        self.record_companion_bubble(config, &intent, &req_text);
                        if ambient {
                            self.companion.shown(config, Some(&intent), Instant::now());
                        }
                    }
                }
                if (face_shown || story_bubble)
                    && let Some(event) = story_event
                {
                    let day = local_day.unwrap_or_else(|| {
                        let local = unsafe { GetLocalTime() };
                        u32::from(local.wYear) * 10000
                            + u32::from(local.wMonth) * 100
                            + u32::from(local.wDay)
                    });
                    self.companion.story.shown(&event, &beat, day, now_story);
                }
            } else if let Some((expression, seconds)) = dodge.reaction {
                self.state.robot.event_react(expression, seconds);
            } else if let Some((expression, seconds)) = sample.reaction {
                let expression = if timeline_ctx.foreground_fullscreen {
                    expression
                } else {
                    self.companion
                        .story
                        .idle_with_busy(config, expression, busy, Instant::now())
                };
                self.state.robot.react_with_priority(
                    expression,
                    seconds,
                    lumi_island::ReactionPriority::Ambient,
                );
                if let Some((intent, detail)) = sample.bubble {
                    let allow = match intent {
                        BubbleIntent::IdleDaydream => {
                            config.companion_preferences.proactivity.allow_daydream_bubble()
                        }
                        BubbleIntent::VideoSlacking => {
                            config.companion_preferences.proactivity.allow_scene_awareness()
                        }
                        BubbleIntent::RobotTease => true,
                        _ => config.companion_preferences.proactivity.allow_ambient(),
                    };
                    if allow {
                        let ambient = !matches!(intent, BubbleIntent::RobotTease);
                        self.emit_proactive_bubble(
                            host,
                            config,
                            &timeline_ctx,
                            intent,
                            detail,
                            ambient,
                        )?;
                    }
                }
            } else {
                // 桌面场景感知（会议结束迎回、听歌切歌点评、前台应用大类切换）
                if allow_companion
                    && config.robot_bubbles
                    && config.companion_preferences.proactivity.allow_scene_awareness()
                    && !self.bubble_state.is_visible()
                    && let Some((intent, detail, expr)) =
                        self.poll_scene_awareness(&timeline_ctx)
                    {
                        self.state.robot.react_with_priority(
                            expr,
                            2.4,
                            lumi_island::ReactionPriority::Ambient,
                        );
                        self.emit_proactive_bubble(
                            host,
                            config,
                            &timeline_ctx,
                            intent,
                            detail,
                            true,
                        )?;
                    }
            }
            let salary_reacted = self.state.poll_salary_reactions();
            if self.state.advance_robot(Duration::ZERO) || salary_reacted || gaze_changed {
                self.redraw(host, config)?;
            }
        }
        Ok(())
    }

    fn sync_robot_blink(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        self.sync_robot_activity(host, config)?;
        let delay = self.state.robot.blink_delay_ms().filter(|_| {
            self.visible && !self.avoidance.is_squeezed() && self.state.mode() != IslandMode::Hidden
        });
        match (self.robot_blink_timer, delay) {
            (false, Some(millis)) => {
                set_timer(host, ROBOT_BLINK_TIMER, millis)?;
                self.robot_blink_timer = true;
            }
            (true, None) => {
                let _ = unsafe { KillTimer(host, ROBOT_BLINK_TIMER) };
                self.robot_blink_timer = false;
            }
            _ => {}
        }
        Ok(())
    }

    fn advance_gaze(&mut self, dt: Duration) {
        let Some(motion) = &mut self.companion_motion else { return };
        let pointer = self.timeline_signals.cursor_rel.map(|(x, y)| [x, y]);
        if self.timeline_signals.dnd_enabled || self.foreground.state == ForegroundState::Fullscreen
            || self.avoidance.is_squeezed() || self.settings_preview
        {
            *motion = CompanionMotion::default();
            self.state.gaze = pointer.unwrap_or_default();
            return;
        }
        let velocity = self.drag.as_ref().filter(|d| d.active)
            .map(|d| [d.velocity_dips.0, d.velocity_dips.1]);
        self.state.gaze = motion.gaze.advance(
            dt, pointer, self.bubble_state.active_gaze(self.bubble_tail), velocity,
            motion.tired(Instant::now()),
        );
    }

    pub(crate) fn set_light_mode(&mut self, light: bool, animate: bool) -> bool {
        let changed = self.state.set_light_mode(light, animate);
        // 全屏避让或岛体隐藏时没有绘制帧，独立聊天窗口仍需收到主题变化。
        if changed {
            crate::modules::chat::sync_face(&self.state, false);
        }
        changed
    }

    pub(crate) fn redraw(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        self.sync_avoidance(config);
        self.advance_gaze(Duration::ZERO);
        self.state.advance_robot(Duration::ZERO);
        self.state.sync_lyric_transition(config);
        if self.state.mode() != IslandMode::Expanded {
            self.cancel_content_drag();
        }
        if !self.chat_docked && (self.hover_expand || self.state.is_click_expanded()) {
            if self.mouse_hook.is_none() {
                self.mouse_hook = Some(MouseHook::new()?);
            }
        } else if self.mouse_hook.take().is_some() {
            set_hover_region(None);
            set_pointer_inside(false);
            let _ = unsafe { KillTimer(host, HOVER_TIMER) };
        }
        self.sync_panel_timer(host)?;
        self.sync_lyric_timer(host, config)?;
        if self.chat_docked {
            // 子进程异常退出时恢复缩略岛交互。
            let chat_alive = unsafe {
                windows::Win32::UI::WindowsAndMessaging::FindWindowW(
                    None,
                    lumi_core::settings_ipc::CHAT_TITLE,
                )
            }
            .is_ok();
            if chat_alive {
                self.state.robot.set_avoidance_face(None);
                if matches!(self.state.mode(), IslandMode::Expanded | IslandMode::Hidden) {
                    self.state.prepare_chat_strip();
                }
            } else {
                self.chat_docked = false;
                self.chat_strip_ready = false;
                self.state.collapse();
            }
        }
        if !self.island_allowed {
            self.hide_island();
            self.update_hover_region(host, None);
            self.state.advance(Duration::from_secs(2));
            return self.sync_robot_blink(host, config);
        }
        if self.state.mode() == IslandMode::Hidden && (!self.visible || !self.state.is_animating())
        {
            self.hide_island();
            if self.state.is_animating() {
                self.state.advance(Duration::from_secs(2));
            }
            self.update_hover_region(host, None);
            return self.sync_robot_blink(host, config);
        }
        if !self.visible && !self.avoidance.is_squeezed() {
            self.state.play_entrance(config);
        }
        let topmost = self.chat_docked || self.island_base_topmost || self.state.is_click_expanded()
            || self.avoidance.is_squeezed();
        if topmost != self.island_topmost {
            if let Some(window) = &self.window {
                window.set_topmost(topmost)?;
            }
            self.island_topmost = topmost;
        }
        if self.window.is_none() {
            let bounds = self.state.surface_bounds(self.island_layout_monitor(), self.dpi());
            if self.device.is_none() {
                self.device = Some(Device::new()?);
            }
            let window = OverlayWindow::new_interactive(host, bounds)?;
            window.capture_excluded(self.exclude_from_capture)?;
            if !self.island_topmost {
                window.set_topmost(false)?;
            }
            self.file_drop = FileDropRegistration::new(window.hwnd(), self.events.clone())
                .map_err(|error| eprintln!("Unable to register island file drop: {error}"))
                .ok();
            self.window = Some(window);
            self.island_bounds = None;
        }
        self.draw(host, config)?;
        self.sync_robot_blink(host, config)?;
        self.sync_frames()
    }

    pub(crate) fn frame(&mut self, host: HWND, config: &AppConfig, services: &Services) -> WinResult<()> {
        let now = Instant::now();
        let dt = now.saturating_duration_since(self.tick);
        self.tick = now;
        let was_animating = self.state.is_animating();
        let was_dragging = self.drag.is_some();
        let was_active = self.drag.as_ref().is_some_and(|drag| drag.active);
        let moved = self.advance_drag(dt, &config.island);
        let lyric_changed = self.state.sync_lyric_transition(&config.island);
        let allow_l3_poll = config.island.robot_bubbles
            && (!config.island.companion_preferences.fullscreen_mute
                || (!self.timeline_signals.dnd_enabled
                    && self.foreground.state != ForegroundState::Fullscreen));
        if let Some(ready_l3) = self.bubble_ai.poll_l3(
            &config.island.bubble_ai,
            allow_l3_poll,
        ) {
            let event = self.pending_ambient.take();
            let l3_text = ready_l3.text.clone();
            if self.emit_bubble(host, &config.island, ready_l3)?
                && let Some(intent) = event.as_ref() {
                    self.record_companion_bubble(&config.island, intent, &l3_text);
                    self.companion.shown(&config.island, Some(intent), Instant::now());
                }
        }
        let presentation_changed = self.state.advance_presentation(dt);
        let bubble_was_visible = self.bubble_state.is_visible();
        let bubble_changed = self.bubble_state.advance(dt);
        self.advance_gaze(dt);
        let changed = self.state.advance(dt) || lyric_changed || presentation_changed;
        let settled = was_animating && !self.state.is_animating();
        let (content_changed, released) = self.poll_content_drag(host, services)?;
        let seek_finished = self.poll_seek_reply(host)?;
        if self.needs_frames()
            && let Some(timer) = &mut self.running_frames
        {
            timer.schedule_next(now)?;
        }
        self.sync_frames()?;
        if self.state.mode() == IslandMode::Hidden && !self.state.is_animating() {
            self.hide_island();
            self.update_hover_region(host, None);
        } else if seek_finished || released || (was_dragging && self.drag.is_none()) {
            self.redraw(host, &config.island)?;
        } else if changed || moved || settled || content_changed {
            let position_only = moved && !changed && !settled && !content_changed;
            self.draw_frame(host, &config.island, position_only)?;
        } else if bubble_changed || (bubble_was_visible && !self.bubble_state.is_visible()) {
            self.draw_bubble_overlay(host, &config.island)?;
        }
        self.sync_robot_blink(host, &config.island)?;
        if self.running_frames.is_none() && self.visible {
            self.device.as_ref().unwrap().trim();
        }
        // 拖动开始时取消悬停计时，结束时重新命中；按住期间无需逐帧查找桌面编辑窗口。
        if (moved && !was_active) || released || (was_dragging && self.drag.is_none()) {
            self.check_hover(host, config)?;
        }
        Ok(())
    }

    pub(crate) fn needs_frames(&self) -> bool {
        if self.avoidance.is_squeezed() && self.state.mode() != IslandMode::Expanded {
            return self.visible
                && (self.state.presentation_is_animating()
                    || self.bubble_state.is_animating()
                    || self.bubble_ai.has_pending_l3()
                    || self.seek_reply.is_some());
        }
        self.visible
            && (self.state.presentation_is_animating()
                || self.state.is_animating()
                || self.companion_motion.as_ref().is_some_and(|m| m.gaze.moving())
                || self.bubble_state.is_animating()
                || self.bubble_ai.has_pending_l3()
                || self.drag.is_some()
                || self.content_drag.is_some()
                || self.seek_reply.is_some())
    }

    pub(crate) fn sync_frames(&mut self) -> WinResult<()> {
        if self.needs_frames() {
            if self.running_frames.is_none() {
                self.tick = Instant::now();
                self.running_frames = Some(FrameTimer::new(
                    monitor_refresh_hz(self.monitor),
                    self.tick,
                )?);
            }
        } else {
            self.stop_frames();
        }
        Ok(())
    }

    pub(crate) fn stop_frames(&mut self) {
        self.running_frames = None;
    }

    pub(crate) fn draw(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        self.draw_frame(host, config, false).map(|_| ())
    }

    fn draw_frame(&mut self, host: HWND, config: &Island, position_only: bool) -> WinResult<bool> {
        let monitor = self.island_layout_monitor();
        let window = self.window.as_mut().unwrap();
        let dpi = window.dpi();
        self.state.fit_expanded_to_monitor(monitor, dpi);
        let floating = self.drag.as_ref().and_then(|drag| drag.floating);
        let compute_bounds = |dpi, state: &IslandState| {
            let mut bounds = state.surface_bounds(monitor, dpi);
            let visible_width = bounds.right.min(monitor.right) - bounds.left;
            let bounds = if let Some(position) = floating {
                RECT {
                    left: position.x,
                    top: position.y,
                    right: position.x + bounds.right - bounds.left,
                    bottom: position.y + bounds.bottom - bounds.top,
                }
            } else {
                if let Some(step) = self.oled_offset {
                    let offset = to_pixels([0.0, 1.0, 0.0, -1.0][step], dpi);
                    match state.edge() {
                        DockEdge::Top | DockEdge::Bottom => {
                            bounds.left += offset;
                            bounds.right += offset;
                        }
                        DockEdge::Left | DockEdge::Right => {
                            bounds.top += offset;
                            bounds.bottom += offset;
                        }
                    }
                }
                bounds
            };
            (bounds, visible_width)
        };
        let strip_ready = self.chat_strip_ready;
        let progress = self.chat_strip_progress;
        // 展开期间固定交换链大小，按实际屏幕坐标对齐聊天面板，兼容负坐标副屏。
        let geometry = |dpi, state: &IslandState| {
            let (mut bounds, visible_width) = compute_bounds(dpi, state);
            let mut frame = IslandFrame::new(monitor, dpi, state);
            if strip_ready {
                let compact = state.target_bounds(monitor, dpi);
                let width = to_pixels(392., dpi);
                let left = ((compact.left + compact.right - width) / 2)
                    .clamp(monitor.left, (monitor.right - width).max(monitor.left));
                let x = frame.x + (bounds.left - left) as f32 * 96. / dpi as f32;
                frame.spread_chat_strip(x, 392., progress);
                bounds.left = left;
                bounds.right = left + width;
            }
            (bounds, frame, visible_width)
        };
        let mut actual_dpi = dpi;
        let (mut bounds, mut frame, visible_width) = geometry(dpi, &self.state);
        let device = self.device.as_mut().unwrap();
        let draw_frame = |window: &mut OverlayWindow,
                          device: &Device,
                          bounds: RECT,
                          dpi: u32,
                          frame: &IslandFrame,
                          state: &IslandState| {
            window.draw_in_bounds(bounds, dpi, device, |canvas, _, _| {
                if strip_ready {
                    frame.draw_chat_strip(canvas, state, config, state.light_mode)
                } else {
                    draw_island(canvas, frame, state, config)
                }
            })
        };
        let previous = self.drag.as_mut().and_then(|drag| drag.painted.take());
        let surface = (self.drag.as_ref().is_some_and(|drag| drag.active)
            && !strip_ready
            && !self.chat_docked)
            .then(|| DragSurface {
                monitor,
                dpi,
                edge: self.state.edge(),
                mode: self.state.mode(),
                size: (bounds.right - bounds.left, bounds.bottom - bounds.top),
                content: [frame.x, frame.y, frame.width, frame.height],
                visible_width,
            });
        let reuse = position_only
            && self.visible
            && self.island_bounds.is_some()
            && surface.is_some()
            && previous == surface;
        // 移动窗口后仍需检查跨屏 DPI，并同步命中区、侧栏及气泡。
        if reuse {
            window.set_bounds(bounds)?;
        } else if let Err(error) = draw_frame(window, device, bounds, actual_dpi, &frame, &self.state) {
            if !Device::is_loss(error.code()) {
                return Err(error);
            }
            window.release_surface();
            if let Some(spectrum) = self
                .spectrum
                .as_mut()
                .and_then(|spectrum| spectrum.window.as_mut())
            {
                spectrum.release_surface();
            }
            device.recreate_if_lost(error.code())?;
            draw_frame(window, device, bounds, actual_dpi, &frame, &self.state)?;
        }
        let next_dpi = window.dpi();
        if next_dpi != actual_dpi {
            actual_dpi = next_dpi;
            self.state.fit_expanded_to_monitor(monitor, actual_dpi);
            (bounds, frame, _) = geometry(actual_dpi, &self.state);
            draw_frame(window, device, bounds, actual_dpi, &frame, &self.state)?;
        }
        self.island_bounds = Some(bounds);
        if next_dpi == dpi && let Some(drag) = &mut self.drag {
            drag.painted = surface;
        }
        let hit_bounds = RECT {
            left: bounds.left + to_pixels(frame.x, actual_dpi),
            top: bounds.top + to_pixels(frame.y, actual_dpi),
            right: bounds.left + to_pixels(frame.x + frame.width, actual_dpi),
            bottom: bounds.top + to_pixels(frame.y + frame.height, actual_dpi),
        };
        use lumi_sdk::rpc::{SidecarAnchor, SidecarEdge};
        self.sidecar_anchor = Some(SidecarAnchor {
            bounds: [hit_bounds.left, hit_bounds.top, hit_bounds.right, hit_bounds.bottom],
            dpi: actual_dpi,
            edge: match self.state.edge() {
                DockEdge::Top => SidecarEdge::Top,
                DockEdge::Bottom => SidecarEdge::Bottom,
                DockEdge::Left => SidecarEdge::Left,
                DockEdge::Right => SidecarEdge::Right,
            },
        });
        let regions = std::iter::once(hit_bounds).chain(frame.side_hit_bounds(&self.state)
            .map(|[left, top, right, bottom]| RECT {
                left: bounds.left + to_pixels(left, actual_dpi),
                top: bounds.top + to_pixels(top, actual_dpi),
                right: bounds.left + to_pixels(right, actual_dpi),
                bottom: bounds.top + to_pixels(bottom, actual_dpi),
            }));
        // 临时展开时保留收起轮廓，桌面卡片不跟随气泡或展开动画跳动。
        if self.state.mode() != IslandMode::Expanded {
            lumi_core::desktop_layout::publish(window.hwnd(), hit_bounds);
        }
        window.set_screen_hit_regions(regions.filter(|_| !self.chat_docked).collect());
        window.set_visible(true);
        if !self.visible && !self.island_topmost {
            window.set_topmost(false)?;
        }
        self.visible = true;
        self.bubble_island_hit = Some(hit_bounds);
        self.update_hover_region(host, (!self.chat_docked).then_some(hit_bounds));
        if config.robot_bubbles && self.bubble_state.is_visible() {
            self.draw_bubble_overlay(host, config)?;
        } else if self.bubble_window.is_some() {
            self.hide_bubble(Some(host), !config.robot_bubbles);
        }
        crate::modules::chat::sync_face(&self.state, false);
        Ok(reuse && next_dpi == dpi)
    }

    pub(crate) fn update_media(
        &mut self,
        mut media: Option<MediaSessionInfo>,
        source_changed: bool,
        config: &Visualizer,
    ) -> bool {
        if matches!(self.content_drag, Some(ContentDrag::Volume))
            && let (Some(next), Some(prev)) = (media.as_mut(), self.state.media.as_ref())
            && next.source_app == prev.source_app
            && prev.volume.is_some()
        {
            next.volume = prev.volume;
        }
        let previous_track = self.state.track_key();
        let previous_page = self.state.current_page();
        let changed = self.state.update_media(media);
        if previous_page != self.state.current_page() {
            self.cancel_content_drag();
        }
        if source_changed {
            self.state.reset_media_progress();
        }
        if source_changed || previous_track != self.state.track_key() {
            if matches!(self.content_drag, Some(ContentDrag::Seek)) {
                self.cancel_content_drag();
            }
            self.seek_reply = None;
            self.seek_toast_shown = false;
        }
        self.sync_spectrum_accent(config);
        changed || source_changed
    }

    pub(crate) fn show_collected_files(&mut self, preview: WorkspacePreview) -> bool {
        self.state.workspace = preview;
        self.cancel_content_drag();
        self.state.show_collected_files()
    }

    pub(crate) fn update_media_progress(&mut self, progress: Option<MediaProgress>, config: &Island) -> bool {
        self.state.update_progress(progress)
            && ((self.state.mode() == IslandMode::Expanded
                && matches!(self.state.current_page(), IslandPage::Media | IslandPage::Companion))
                || self.state.shows_synced_lyrics(config))
    }

    pub(crate) fn sync_spectrum_accent(&mut self, config: &Visualizer) {
        if let Some(spectrum) = &mut self.spectrum {
            // 指定音源时，其他应用抢到媒体会话不能改变桌面频谱色彩。
            let accent = self
                .state
                .media
                .as_ref()
                .filter(|media| config.matches_media_source(&media.source_app))
                .and_then(|media| media.accent_rgb);
            spectrum.state.set_target_accent(accent, config);
        }
    }

    pub(crate) fn reset_spectrum_window(&mut self) {
        if let Some(spectrum) = &mut self.spectrum {
            let old_window = spectrum.window.take();
            if old_window.is_some() {
                drop(old_window);
                if let Some(device) = &self.device {
                    device.trim();
                }
            }
            spectrum.window_failed = false;
            spectrum.placement = None;
            spectrum.drag = None;
        }
    }

    pub(crate) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(crate) fn update_spectrum(
        &mut self,
        host: HWND,
        config: &AppConfig,
        bars: [f32; 64],
    ) -> WinResult<()> {
        self.state.update_spectrum(bars);
        if self.visible && self.state.mode() == IslandMode::Peek && !self.needs_frames() {
            self.redraw(host, &config.island)?;
        }
        let dragging = self.is_dragging();
        if let Some(spectrum) = &mut self.spectrum {
            let now = Instant::now();
            let elapsed = spectrum
                .tick
                .replace(now)
                .map_or_else(|| frame_interval(60), |tick| now - tick);
            spectrum.state.update_bars(bars, elapsed.as_secs_f32());
            spectrum.state.update_borderless(&bars, elapsed.as_secs_f32(), &config.visualizer);
            if dragging {
                // 灵动岛拖动期间合并频谱更新，不在随机相位打断主岛帧，
                // 统一在岛帧刚提交、下一帧预算最充裕的窗口内补绘。
                spectrum.mark_pending_audio_redraw();
            } else if spectrum.audio_frame_due(now, false) {
                self.redraw_spectrum(host, config);
            }
        }
        Ok(())
    }

    /// 在灵动岛帧刚提交后（距下一帧截止时间最充裕）补绘被延迟的桌面频谱。
    pub(crate) fn flush_deferred_spectrum(&mut self, host: HWND, config: &AppConfig) {
        let dragging = self.is_dragging();
        let now = Instant::now();
        let should_draw = self.spectrum.as_ref().is_some_and(|spectrum| {
            if !spectrum.has_pending_audio_redraw() || !spectrum.audio_frame_due(now, dragging) {
                return false;
            }
            if !dragging {
                return true;
            }
            // 仅当距下一岛帧仍有足够余量容纳桌面频谱绘制时才提交，避免拖慢主岛帧间隔。
            self.running_frames.as_ref().is_none_or(|timer| {
                let remaining = timer.remaining(now);
                let needed = spectrum.estimated_draw_cost() + Duration::from_micros(600);
                remaining >= needed
            })
        });
        if should_draw {
            self.redraw_spectrum(host, config);
        }
    }

    pub(crate) fn idle_spectrum(&mut self, host: HWND, config: &AppConfig) -> WinResult<()> {
        self.state.clear_spectrum();
        let Some(spectrum) = &mut self.spectrum else {
            return Ok(());
        };
        let was_active = spectrum.state.active;
        spectrum.state.enter_idle();
        spectrum.tick = None;
        self.redraw_spectrum(host, config);
        if let Some(device) = &self.device {
            device.trim();
        }
        if was_active {
            if self.visible {
                self.redraw(host, &config.island)?;
            } else if self.window.is_none() && self.spectrum.as_ref().is_none_or(|s| s.window.is_none()) {
                self.device = None;
            }
        }
        Ok(())
    }

    pub(crate) fn redraw_spectrum(&mut self, host: HWND, config: &AppConfig) {
        use crate::modules::visualizer::SPECTRUM_IDLE_TIMER;
        let allowed = self.spectrum_allowed
            && config.visualizer.enabled
            && config.visualizer.mount != "embedded_only";
        let breathing = !self.spectrum_battery && config.visualizer.idle_breathing;
        let poll_active = allowed && self.spectrum.as_ref().is_some_and(|s| !s.window_failed);
        let visible = allowed && self.spectrum.as_mut().is_some_and(|spectrum| {
            let show_idle =
                breathing || (config.visualizer.can_edit_layout() && spectrum.tools_visible());
            !spectrum.window_failed && spectrum.visible_at(show_idle, Instant::now())
        });
        if poll_active != self.spectrum_idle_timer {
            if poll_active {
                self.spectrum_idle_timer = set_timer(host, SPECTRUM_IDLE_TIMER, 40).is_ok();
            } else {
                let _ = unsafe { KillTimer(host, SPECTRUM_IDLE_TIMER) };
                self.spectrum_idle_timer = false;
            }
        }
        if !visible {
            if let Some(spectrum) = &mut self.spectrum {
                if !poll_active {
                    spectrum.hide_tools();
                }
                if let Some(window) = &mut spectrum.window {
                    window.set_visible(false);
                }
            }
            return;
        }
        let Some(spectrum) = &mut self.spectrum else {
            return;
        };
        if !spectrum.state.active {
            let now = Instant::now();
            let dt = spectrum.tick.replace(now).map_or(0.04, |last| (now - last).as_secs_f32().min(0.1));
            spectrum.state.update_idle_with_breathing(
                dt,
                &config.visualizer,
                breathing
                    || spectrum.editing()
                    || (config.visualizer.can_edit_layout() && spectrum.tools_visible()),
            );
        }
        if !spectrum.window_failed
            && let Err(error) = spectrum.draw(
                host,
                self.spectrum_monitor,
                config,
                &mut self.device,
                self.window.as_mut(),
                self.state.light_mode,
            )
        {
            eprintln!("Unable to render the desktop spectrum: {error}");
            spectrum.window = None;
            spectrum.window_failed = true;
            if self.spectrum_idle_timer {
                let _ = unsafe { KillTimer(host, SPECTRUM_IDLE_TIMER) };
                self.spectrum_idle_timer = false;
            }
            if self.window.is_none() {
                self.device = None;
            }
        }
    }

    pub(crate) fn tick_spectrum_idle(&mut self, host: HWND, config: &AppConfig) -> Option<Visualizer> {
        if !self.spectrum_idle_timer || self.is_dragging() {
            return None;
        }
        let monitor = self.spectrum_monitor;
        let spectrum = self.spectrum.as_mut()?;
        let update = spectrum.poll_tools(monitor, &config.visualizer, self.state.light_mode);
        // 播放时由音频帧驱动，悬停检查不得额外提交一帧。
        // 工具栏仍每 40ms 命中检测。稳定待机呼吸每两拍绘制，编辑与淡出保持原速。
        if !spectrum.state.active
            && (update.is_some()
                || spectrum.editing()
                || spectrum.tools_visible()
                || !config.visualizer.idle_breathing
                || self.spectrum_battery
                || spectrum.tick.is_none_or(|at| at.elapsed() >= Duration::from_millis(70)))
        {
            self.redraw_spectrum(host, config);
        }
        update
    }

    pub(crate) fn pin_desktop_spectrum(&self, editing: bool) {
        if let Some(window) = self
            .spectrum
            .as_ref()
            .and_then(|spectrum| spectrum.window.as_ref())
        {
            let _ = attach_to_desktop(window.hwnd(), editing);
        }
    }

    pub(crate) fn spectrum_matches(&self, source: WPARAM) -> bool {
        self.spectrum
            .as_ref()
            .and_then(|spectrum| spectrum.window.as_ref())
            .is_some_and(|window| window.hwnd().0 as usize == source.0)
    }

    pub(crate) fn island_frame(&self) -> Option<(IslandFrame, f32)> {
        let window = self
            .window
            .as_ref()
            .filter(|_| self.visible && self.island_allowed)?;
        let dpi = window.dpi();
        Some((
            IslandFrame::new(self.island_layout_monitor(), dpi, &self.state),
            96.0 / dpi as f32,
        ))
    }

    pub(crate) fn hit(&self, point: POINT) -> Option<IslandHit> {
        let (frame, scale) = self.island_frame()?;
        frame.hit_test(point.x as f32 * scale, point.y as f32 * scale, &self.state)
    }

    pub(crate) fn start_drag_at(&mut self, point: POINT) {
        let Some(window) = &self.window else {
            return;
        };
        let mut screen = point;
        if !unsafe { ClientToScreen(window.hwnd(), &mut screen) }.as_bool() {
            return;
        }
        let dpi = window.dpi();
        let bounds = self
            .island_bounds
            .unwrap_or_else(|| self.state.surface_bounds(self.monitor_bounds(), dpi));
        let (center_x, center_y) = if let Some((frame, _)) = self.island_frame() {
            (
                bounds.left + to_pixels(frame.x + frame.width / 2.0, dpi),
                bounds.top + to_pixels(frame.y + frame.height / 2.0, dpi),
            )
        } else {
            (
                bounds.left + (bounds.right - bounds.left) / 2,
                bounds.top + (bounds.bottom - bounds.top) / 2,
            )
        };
        self.drag = Some(Drag {
            origin: screen,
            grab_offset: POINT {
                x: screen.x - center_x,
                y: screen.y - center_y,
            },
            active: false,
            floating: None,
            last_center: (center_x as f32, center_y as f32),
            velocity_dips: (0.0, 0.0),
            hit_wall: 0,
            painted: None,
        });
    }

    pub(crate) fn press(
        &mut self,
        host: HWND,
        config: &Island,
        point: POINT,
        services: &Services,
    ) -> WinResult<()> {
        self.suppress_click = false;
        let hit = self.hit(point);
        // 规范 4.4：仅在按下命中 PokeRobot 区域时启动长按抚摸计时，不与拖岛逻辑冲突。
        self.timeline_signals
            .touch
            .press(hit == Some(IslandHit::PokeRobot), Instant::now());
        self.pressed_hit = hit.clone();
        if matches!(self.state.mode(), IslandMode::Idle | IslandMode::Peek) {
            if !self.avoidance.is_squeezed()
                && matches!(hit, Some(IslandHit::ToggleExpand))
            {
                self.start_drag_at(point);
                self.redraw(host, config)?;
            }
            return Ok(());
        }
        if self.state.mode() != IslandMode::Expanded {
            return Ok(());
        }
        match hit {
            Some(IslandHit::DragHandle) => {
                self.start_drag_at(point);
            }
            Some(IslandHit::SeekBar { fraction }) => {
                self.content_drag = Some(ContentDrag::Seek);
                self.state.preview_seek(fraction);
            }
            Some(IslandHit::SetOutputVolume { fraction }) => {
                self.content_drag = Some(ContentDrag::Volume);
                crate::providers::audio::set_music_or_output_volume(
                    &mut self.state,
                    services.smtc.as_ref(),
                    fraction,
                );
            }
            Some(IslandHit::PanelPage(_) | IslandHit::LyricOffset(_) | IslandHit::ToggleOutputMute) => {}
            _ => {
                if let Some((frame, scale)) = self.island_frame() {
                    let fx = point.x as f32 * scale;
                    let fy = point.y as f32 * scale;
                    if let Some(tier) = frame.local_drag_tier(fx, fy, &self.state) {
                        self.content_drag = Some(ContentDrag::LocalPager {
                            origin: point,
                            tier,
                            dx: 0.0,
                            locked: false,
                        });
                    } else if let Some(width) = frame.page_swipe_width(fx, fy, &self.state) {
                        self.content_drag = Some(ContentDrag::Page {
                            origin: point,
                            width_pixels: width / scale,
                            offset: self.state.page_offset(),
                            delta: None,
                        });
                    }
                }
            }
        }
        self.redraw(host, config)
    }

    pub(crate) fn update_content_drag(&mut self, point: POINT, services: &Services) -> bool {
        match self.content_drag {
            Some(ContentDrag::Seek) => self.island_frame().is_some_and(|(frame, scale)| {
                self.state
                    .preview_seek(frame.seek_fraction(point.x as f32 * scale, &self.state))
            }),
            Some(ContentDrag::Volume) => self
                .island_frame()
                .and_then(|(frame, scale)| frame.volume_fraction(point.x as f32 * scale, &self.state))
                .is_some_and(|fraction| {
                    crate::providers::audio::set_music_or_output_volume(
                        &mut self.state,
                        services.smtc.as_ref(),
                        fraction,
                    )
                }),
            Some(ContentDrag::LocalPager {
                origin,
                tier,
                mut locked,
                ..
            }) => {
                let scale = self.island_frame().map_or(1.0, |(_, s)| s);
                let cur_dx = (point.x - origin.x) as f32 * scale;
                let cur_dy = (point.y - origin.y) as f32 * scale;
                if !locked {
                    if cur_dy.abs() > 10.0 && cur_dy.abs() > cur_dx.abs() {
                        self.content_drag = None;
                        self.state.cancel_local_drag();
                        return false;
                    }
                    if cur_dx.abs() > 6.0 {
                        locked = true;
                    }
                }
                if !locked {
                    return false;
                }
                self.content_drag = Some(ContentDrag::LocalPager {
                    origin,
                    tier,
                    dx: cur_dx,
                    locked: true,
                });
                self.state.scrub_local_drag(cur_dx, tier);
                true
            }
            Some(ContentDrag::Page {
                origin,
                width_pixels,
                mut offset,
                delta,
            }) => {
                let dx = (origin.x - point.x) as f32;
                let dy = (origin.y - point.y) as f32;
                if delta.is_none() && dx.abs() < (width_pixels * 0.015).max(dy.abs()) {
                    return false;
                }
                if delta.is_none() {
                    offset = self.state.page_offset();
                }
                let next = dx / width_pixels;
                self.content_drag = Some(ContentDrag::Page {
                    origin,
                    width_pixels,
                    offset,
                    delta: Some(next),
                });
                if delta == Some(next) {
                    return false;
                }
                self.state.scrub_page(offset + next);
                true
            }
            None => false,
        }
    }

    pub(crate) fn finish_content_drag(
        &mut self,
        _host: HWND,
        point: POINT,
        services: &Services,
    ) -> WinResult<bool> {
        self.update_content_drag(point, services);
        Ok(match self.content_drag.take() {
            Some(ContentDrag::Seek) => {
                let duration = self.state.seek_duration();
                if let Some(seconds) = self.state.commit_seek(Instant::now()) {
                    if services.media_source != MediaSource::Smtc {
                        let accepted = self
                            .state
                            .media
                            .as_ref()
                            .is_some_and(|media| media.can_seek)
                            && services.seek_external(seconds, duration);
                        self.state.finish_seek(accepted);
                        return Ok(true);
                    }
                    self.seek_reply =
                        services
                            .smtc
                            .as_ref()
                            .and_then(|monitor| match monitor.seek(seconds) {
                                Ok(reply) => Some(reply),
                                Err(error) => {
                                    eprintln!("Unable to queue media seek: {error}");
                                    None
                                }
                            });
                    if self.seek_reply.is_none() {
                        self.state.finish_seek(false);
                    }
                }
                true
            }
            Some(ContentDrag::Volume) => true,
            Some(ContentDrag::LocalPager {
                tier,
                dx,
                locked: true,
                ..
            }) => {
                self.state.settle_local_drag(dx, tier);
                self.suppress_click = true;
                true
            }
            Some(ContentDrag::Page {
                delta: Some(delta), ..
            }) => {
                self.state.settle_page(delta);
                true
            }
            _ => false,
        })
    }

    pub(crate) fn cancel_content_drag(&mut self) {
        match self.content_drag.take() {
            Some(ContentDrag::Seek) => self.state.cancel_seek(),
            Some(ContentDrag::Volume) => {}
            Some(ContentDrag::LocalPager { locked: true, .. }) => self.state.cancel_local_drag(),
            Some(ContentDrag::LocalPager { locked: false, .. }) => {}
            Some(ContentDrag::Page { delta: Some(_), .. }) => {
                self.state.cancel_page_swipe();
            }
            Some(ContentDrag::Page { delta: None, .. }) => {}
            None => return,
        }
        self.suppress_click = true;
        if let Some(window) = &self.window
            && unsafe { GetCapture() } == window.hwnd()
        {
            let _ = unsafe { ReleaseCapture() };
        }
    }

    pub(crate) fn poll_content_drag(&mut self, host: HWND, services: &Services) -> WinResult<(bool, bool)> {
        // A nonactivating overlay can lose out-of-window mouse input to the foreground app.
        if self.content_drag.is_none() {
            return Ok((false, false));
        }
        let Some(window) = &self.window else {
            self.cancel_content_drag();
            return Ok((true, true));
        };
        let mut point = POINT::default();
        if unsafe { GetCursorPos(&mut point) }.is_err()
            || !unsafe { ScreenToClient(window.hwnd(), &mut point) }.as_bool()
        {
            return Ok((false, false));
        }
        if unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0 {
            return Ok((self.update_content_drag(point, services), false));
        }
        if let Some((frame, scale)) = self.island_frame()
            && frame.contains(point.x as f32 * scale, point.y as f32 * scale)
        {
            // Let the queued button-up use its exact coordinates for ordinary clicks.
            return Ok((false, false));
        }
        let hwnd = window.hwnd();
        self.finish_content_drag(host, point, services)?;
        self.hover(Some(point), services);
        self.suppress_click = true;
        if unsafe { GetCapture() } == hwnd {
            let _ = unsafe { ReleaseCapture() };
        }
        Ok((true, true))
    }

    pub(crate) fn poll_seek_reply(&mut self, _host: HWND) -> WinResult<bool> {
        let Some(reply) = &self.seek_reply else {
            return Ok(false);
        };
        let accepted = match reply.try_recv() {
            Ok(Ok(accepted)) => accepted,
            Err(mpsc::TryRecvError::Empty) => return Ok(false),
            Ok(Err(error)) => {
                eprintln!("Unable to seek media: {error}");
                false
            }
            Err(mpsc::TryRecvError::Disconnected) => false,
        };
        self.seek_reply = None;
        self.state.finish_seek(accepted);
        Ok(true)
    }

    pub(crate) fn edge_anchor_bounds(&self, monitor: RECT, edge: DockEdge, dpi: u32) -> (f32, f32, f32, f32) {
        let (cur_w, cur_h) = self.state.current_size_dips();
        let (span_px, origin_px, half_main_px) = match edge {
            DockEdge::Top | DockEdge::Bottom => (
                (monitor.right - monitor.left).max(1) as f32,
                monitor.left as f32,
                to_pixels(cur_w, dpi) as f32 * 0.5,
            ),
            DockEdge::Left | DockEdge::Right => (
                (monitor.bottom - monitor.top).max(1) as f32,
                monitor.top as f32,
                to_pixels(cur_h, dpi) as f32 * 0.5,
            ),
        };
        let min_anchor = (half_main_px / span_px).clamp(0.0, 0.5);
        let max_anchor = (1.0 - min_anchor).max(min_anchor);
        (origin_px, span_px, min_anchor, max_anchor)
    }

    pub(crate) fn advance_drag(&mut self, dt: Duration, config: &Island) -> bool {
        let Some(drag) = self.drag.take() else {
            return false;
        };
        let mut cursor = POINT::default();
        if unsafe { GetCursorPos(&mut cursor) }.is_err() {
            if drag.active {
                self.state.cancel_drag();
            }
            return true;
        }
        let held = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
        self.drag_sample(drag, cursor, held, dt, config)
    }

    fn drag_sample(
        &mut self,
        mut drag: Drag,
        cursor: POINT,
        held: bool,
        dt: Duration,
        config: &Island,
    ) -> bool {
        let moved = drag.active || passed_drag_threshold(drag.origin, cursor);
        if !held {
            if moved {
                self.finish_drag_with(drag, cursor, config);
                self.suppress_click = true;
            }
            self.timeline_signals.drag_last_vx_sign = 0;
            self.timeline_signals.drag_reversal_timestamps.clear();
            return moved;
        }
        if !moved {
            self.drag = Some(drag);
            return false;
        }
        if !drag.active {
            drag.active = true;
            self.state.begin_drag();
            drag.last_center = (
                (cursor.x - drag.grab_offset.x) as f32,
                (cursor.y - drag.grab_offset.y) as f32,
            );
        }

        let target_monitor = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        let monitor_changed = self.monitor != target_monitor;
        if monitor_changed {
            self.monitor = target_monitor;
            self.docked_by_drag = true;
        }
        let monitor = self.monitor_bounds();
        let dpi = self.dpi();
        let px_to_dip = 96.0 / dpi as f32;

        let desired_x = (cursor.x - drag.grab_offset.x) as f32;
        let desired_y = (cursor.y - drag.grab_offset.y) as f32;
        let dt_s = dt.as_secs_f32().clamp(0.001, 0.05);
        let inst_vx = (desired_x - drag.last_center.0) * px_to_dip / dt_s;
        let inst_vy = (desired_y - drag.last_center.1) * px_to_dip / dt_s;
        let alpha = (1.0 - (-dt_s * 24.0).exp()).clamp(0.18, 0.85);
        drag.velocity_dips.0 += (inst_vx - drag.velocity_dips.0) * alpha;
        drag.velocity_dips.1 += (inst_vy - drag.velocity_dips.1) * alpha;
        drag.last_center = (desired_x, desired_y);
        if drag.velocity_dips.0.abs() >= 120.0 {
            let sign = if drag.velocity_dips.0 > 0.0 { 1 } else { -1 };
            if self.timeline_signals.drag_last_vx_sign != 0
                && self.timeline_signals.drag_last_vx_sign != sign
            {
                self.timeline_signals
                    .drag_reversal_timestamps
                    .push_back(Instant::now());
            }
            self.timeline_signals.drag_last_vx_sign = sign;
        }

        let distances = [
            (
                (cursor.y - monitor.top).abs() as f32 * px_to_dip,
                DockEdge::Top,
            ),
            (
                (monitor.bottom - cursor.y).abs() as f32 * px_to_dip,
                DockEdge::Bottom,
            ),
            (
                (cursor.x - monitor.left).abs() as f32 * px_to_dip,
                DockEdge::Left,
            ),
            (
                (monitor.right - cursor.x).abs() as f32 * px_to_dip,
                DockEdge::Right,
            ),
        ];
        let current_edge = self.state.edge();
        let current_dist = distances
            .iter()
            .find(|&&(_, edge)| edge == current_edge)
            .map_or(f32::INFINITY, |&(dist, _)| dist);
        let &(nearest_dist, nearest_edge) =
            distances.iter().min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();

        let docked_edge = if drag.floating.is_none() && current_dist <= 140.0 && !monitor_changed {
            Some(current_edge)
        } else if nearest_dist <= 105.0 {
            Some(nearest_edge)
        } else {
            None
        };

        if let Some(edge) = docked_edge {
            let (origin_px, span_px, min_anchor, max_anchor) =
                self.edge_anchor_bounds(monitor, edge, dpi);
            let coord = match edge {
                DockEdge::Top | DockEdge::Bottom => desired_x,
                DockEdge::Left | DockEdge::Right => desired_y,
            };
            let raw_anchor = (coord - origin_px) / span_px;
            let wall = if raw_anchor < min_anchor {
                -1
            } else if raw_anchor > max_anchor {
                1
            } else {
                0
            };
            let v_tan = match edge {
                DockEdge::Top | DockEdge::Bottom => drag.velocity_dips.0,
                DockEdge::Left | DockEdge::Right => drag.velocity_dips.1,
            };
            if wall != 0 && drag.hit_wall != wall && v_tan.abs() > 140.0 {
                self.state.bounce_edge_wall(wall as f32, v_tan.abs());
                if let Some(motion) = &mut self.companion_motion {
                    motion.gaze.impact(matches!(edge, DockEdge::Left | DockEdge::Right), v_tan);
                }
                self.timeline_signals.island_drag_wall_hit = true;
            }
            drag.hit_wall = wall;
            let clamped = raw_anchor.clamp(min_anchor, max_anchor);
            // 按住时中心直接跟手，速度仍驱动果冻形变，松手后再由弹簧接管位置。
            drag.floating = None;
            self.docked_by_drag = true;
            self.state
                .drag_move(edge, &config.style, clamped, v_tan, true);
        } else {
            drag.hit_wall = 0;
            let frame = IslandFrame::new(monitor, dpi, &self.state);
            let frame_center_x = to_pixels(frame.x + frame.width / 2.0, dpi);
            let frame_center_y = to_pixels(frame.y + frame.height / 2.0, dpi);
            drag.floating = Some(POINT {
                x: desired_x.round() as i32 - frame_center_x,
                y: desired_y.round() as i32 - frame_center_y,
            });
            let v_tan = match current_edge {
                DockEdge::Top | DockEdge::Bottom => drag.velocity_dips.0,
                DockEdge::Left | DockEdge::Right => drag.velocity_dips.1,
            };
            self.state.drag_move(
                current_edge,
                &config.style,
                self.state.edge_anchor(),
                v_tan,
                false,
            );
        }

        self.state.hovered_hit = None;
        self.drag = Some(drag);
        true
    }

    pub(crate) fn finish_drag_with(&mut self, drag: Drag, cursor: POINT, config: &Island) {
        let monitor_handle = unsafe { MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST) };
        if self.monitor != monitor_handle {
            self.stop_frames();
            self.monitor = monitor_handle;
        }
        self.docked_by_drag = true;
        let monitor = self.monitor_bounds();
        let dpi = self.dpi();
        let px_to_dip = 96.0 / dpi as f32;
        let edge = [
            ((cursor.y - monitor.top).abs(), DockEdge::Top),
            ((monitor.bottom - cursor.y).abs(), DockEdge::Bottom),
            ((cursor.x - monitor.left).abs(), DockEdge::Left),
            ((monitor.right - cursor.x).abs(), DockEdge::Right),
        ]
        .into_iter()
        .min_by_key(|&(distance, _)| distance)
        .unwrap()
        .1;

        let desired_x = (cursor.x - drag.grab_offset.x) as f32;
        let desired_y = (cursor.y - drag.grab_offset.y) as f32;
        let (origin_px, span_px, min_anchor, max_anchor) =
            self.edge_anchor_bounds(monitor, edge, dpi);
        let coord = match edge {
            DockEdge::Top | DockEdge::Bottom => desired_x,
            DockEdge::Left | DockEdge::Right => desired_y,
        };
        let final_anchor = ((coord - origin_px) / span_px).clamp(min_anchor, max_anchor);
        let v_tan = match edge {
            DockEdge::Top | DockEdge::Bottom => drag.velocity_dips.0,
            DockEdge::Left | DockEdge::Right => drag.velocity_dips.1,
        };
        if let Some(motion) = &mut self.companion_motion {
            motion.gaze.impact(matches!(edge, DockEdge::Left | DockEdge::Right), v_tan);
            self.timeline_signals.cursor_rel = None;
        }
        self.state.end_drag(
            edge,
            &config.style,
            final_anchor,
            v_tan,
            span_px * px_to_dip,
        );
    }

    pub(crate) fn cancel_robot_press(&mut self) {
        self.pressed_hit = None;
        if self.timeline_signals.touch.cancel_press() {
            self.suppress_click = true;
        }
    }

    pub(crate) fn click(
        &mut self,
        host: HWND,
        config: &Island,
        point: POINT,
        services: &Services,
    ) -> WinResult<Option<IslandHit>> {
        let pressed = self.pressed_hit.take();
        // 规范 4.4：触发长按抚摸阈值（>= 450ms）后松手置位 suppress_click，避免误触发单击戳一戳。
        if self.timeline_signals.touch.release(Instant::now()) {
            self.suppress_click = true;
        }
        if self.finish_content_drag(host, point, services)? {
            self.hover(Some(point), services);
            return Ok(None);
        }
        if let Some(drag) = self.drag.take() {
            // 按下和松开可能落在同一帧内，用松开消息的位置补判，不采样事后移动的鼠标。
            let mut cursor = point;
            let located = self.window.as_ref().is_some_and(|window| {
                unsafe { ClientToScreen(window.hwnd(), &mut cursor) }.as_bool()
            });
            if !located {
                self.state.cancel_drag();
                return Ok(None);
            }
            if drag.active || passed_drag_threshold(drag.origin, cursor) {
                self.finish_drag_with(drag, cursor, config);
                return Ok(None);
            }
        }
        if std::mem::take(&mut self.suppress_click) {
            return Ok(None);
        }
        let hit = released_action(pressed, self.hit(point));
        if hit == Some(IslandHit::PokeRobot) {
            self.timeline_signals.poke_pulse = true;
            if config.robot_expressions {
                if self.timeline_registry.has_domain("poke_combo") {
                    // 立即补帧 tick，保证零延迟响应 poke_combo 时间线。
                    let _ = self.poll_robot_activity(host, config);
                } else {
                    let now = Instant::now();
                    let was_dizzy =
                        self.state.robot.current_reaction_expression() == Some(Expression::Dizzy);
                    if was_dizzy
                        && config.companion_style()
                            == lumi_core::config::RobotCompanionStyle::Playful
                    {
                        self.poke_count = 0;
                        self.last_poke = Some(now);
                        self.state.robot.react(Expression::Angry, 2.0);
                    } else {
                        if self
                            .last_poke
                            .is_none_or(|last| now.duration_since(last) > Duration::from_millis(650))
                        {
                            self.poke_count = 0;
                        }
                        self.last_poke = Some(now);
                        self.poke_count = (self.poke_count % 4) + 1;
                        let (face, secs) = match self.poke_count {
                            2 => (Expression::Shy, 1.6),
                            3 => (Expression::Love, 1.6),
                            4 => (Expression::Dizzy, 2.2),
                            _ => (Expression::Happy, 1.4),
                        };
                        self.state.robot.react(face, secs);
                    }
                }
                self.state.robot.trigger_poke_fx();
            } else {
                self.state.robot.celebrate();
            }
            if config.robot_bubbles && !self.timeline_registry.has_domain("poke_combo") {
                self.respond_to_poke(host, config)?;
            }
            self.state.trigger_poke_burst();
        }
        Ok(hit)
    }

    /// 直接轻戳已有自己的表情动画，只补语言，不重复触发动作。
    fn respond_to_poke(&mut self, host: HWND, config: &Island) -> WinResult<()> {
        if self.timeline_signals.dnd_enabled
            || self.foreground.state == ForegroundState::Fullscreen
        {
            return Ok(());
        }
        let intent = BubbleIntent::Custom {
            domain: "poke_react".into(),
            fallback: "嗯？".into(),
        };
        let slots = BubbleSlots {
            style: config.companion_style(),
            ..Default::default()
        };
        let persona = config.bubble_ai.personas.current();
        if let Some(rule) = persona.and_then(|p| p.events.get("poke_react"))
            && let Some(face) = rule.face
        {
            let gesture = if rule.suppress_gesture {
                lumi_island::GestureOverride::Suppress
            } else {
                lumi_island::GestureOverride::Auto
            };
            self.state.robot.react_with_details(
                face.expression(),
                1.6,
                lumi_island::ReactionPriority::Interactive,
                gesture,
                None,
                false,
                None,
            );
        }
        if let Some(text) = self
            .bubble_copy
            .decide(&intent, &slots, None, persona, false)
        {
            self.bubble_ai.cancel_pending();
            let req = BubbleRequest::companion(text)
                .with_priority(lumi_island::ReactionPriority::Interactive);
            let req_text = req.text.clone();
            if self.emit_bubble(host, config, req)? {
                self.record_companion_bubble(config, &intent, &req_text);
            }
        }
        Ok(())
    }

    pub(crate) fn hover(&mut self, point: Option<POINT>, services: &Services) -> bool {
        if self.content_drag.is_some() {
            return point.is_some_and(|point| self.update_content_drag(point, services));
        }
        let hit = if self.drag.as_ref().is_some_and(|drag| drag.active) {
            None
        } else {
            point.and_then(|point| self.hit(point))
        };
        let gaze_opt = point.and_then(|point| {
            let (frame, scale) = self.island_frame()?;
            let x = point.x as f32 * scale;
            let y = point.y as f32 * scale;
            frame.contains(x, y).then(|| {
                if self.state.mode() == IslandMode::Expanded
                    && self.state.current_page() == IslandPage::Companion
                {
                    frame.companion_gaze(x, y, &self.state)
                } else {
                    [
                        (x - frame.x) / frame.width * 2.0 - 1.0,
                        (y - frame.y) / frame.height * 2.0 - 1.0,
                    ]
                }
            })
        });
        let now = Instant::now();
        if let Some(pt) = point {
            if let Some((prev_pt, prev_t)) = self.timeline_signals.last_cursor {
                let dt = now.saturating_duration_since(prev_t).as_secs_f32();
                if dt > 0.002 {
                    let dx = (pt.x - prev_pt.x) as f32;
                    let dy = (pt.y - prev_pt.y) as f32;
                    self.timeline_signals.cursor_speed_px_s = (dx * dx + dy * dy).sqrt() / dt;
                }
            }
            self.timeline_signals.last_cursor = Some((pt, now));
        } else {
            self.timeline_signals.last_cursor = None;
            self.timeline_signals.cursor_speed_px_s = 0.0;
        }
        self.timeline_signals.cursor_rel = gaze_opt.map(|g| (g[0], g[1]));
        if self.robot_activity_timer {
            let in_zone = gaze_opt.is_some_and(|[x, y]| x.abs() <= 1.2 && (-1.2..=0.8).contains(&y));
            let moving = point.filter(|_| in_zone && self.drag.is_none());
            self.timeline_signals
                .touch
                .track(moving.map(|p| (p.x, p.y)), now);
        }
        let previous_gaze = self.state.gaze;
        if self.companion_motion.is_some() {
            self.advance_gaze(Duration::ZERO);
        } else {
            self.state.gaze = gaze_opt.unwrap_or_default();
        }
        let changed = self.state.hovered_hit != hit || self.state.gaze != previous_gaze
            || self.companion_motion.as_ref().is_some_and(|m| m.gaze.moving());
        self.state.hovered_hit = hit;
        changed
    }

    pub(crate) fn show_toast(
        &mut self,
        host: HWND,
        config: &Island,
        title: &str,
        detail: String,
    ) -> WinResult<()> {
        self.state.show_toast(IslandToast {
            title: title.into(),
            detail,
            expires_at: Instant::now() + Duration::from_millis(u64::from(config.toast_duration_ms)),
        });
        self.arm_toast(host)
    }

    pub(crate) fn arm_toast(&self, host: HWND) -> WinResult<()> {
        if let Some(toast) = &self.state.toast {
            let remaining = toast.expires_at.saturating_duration_since(Instant::now());
            set_timer(host, TOAST_TIMER, remaining.as_millis().max(1) as u32)?;
        }
        Ok(())
    }
}

#[path = "scene_bubble.rs"]
mod scene_bubble;

#[cfg(test)]
mod pointer_tests {
    use super::*;

    #[test]
    fn release_requires_the_original_action() {
        use IslandHit::*;
        assert_eq!(
            released_action(Some(OpenChat), Some(OpenChat)),
            Some(OpenChat)
        );
        assert_eq!(released_action(Some(OpenChat), Some(OpenSettings)), None);
        assert_eq!(
            released_action(Some(PanelPage(1)), Some(PanelPage(2))),
            None
        );
        assert_eq!(released_action(Some(PokeRobot), Some(ToggleExpand)), None);
        assert_eq!(released_action(None, Some(MediaNext)), None);
        assert_eq!(released_action(Some(MediaNext), None), None);
    }

    #[test]
    fn fast_release_uses_the_same_threshold_on_negative_monitors() {
        let start = POINT { x: -100, y: 3 };
        assert!(!passed_drag_threshold(start, POINT { x: -105, y: -2 }));
        assert!(passed_drag_threshold(start, POINT { x: -106, y: 3 }));
        assert!(passed_drag_threshold(start, POINT { x: -100, y: -3 }));
    }
}

