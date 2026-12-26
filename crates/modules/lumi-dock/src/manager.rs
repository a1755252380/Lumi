use std::{
    cell::RefCell,
    path::Path,
    rc::Rc,
    time::{Duration, Instant},
};

use lumi_core::{
    avoidance::{ForegroundState, ForegroundWindow, foreground_window, is_taskbar_window},
    config::{AppConfig, DockAutoHideSpeed, DockBarConfig, DockEdge, DockHideMode, DockItemConfig, DockWidgetKind},
    display::{Monitor, ScreenEdge, primary_monitor, to_pixels, topology},
    event::PluginDockWidget,
    spring::SpringSolver,
    theme,
};
use lumi_render::{
    anim::FrameTimer,
    canvas::Canvas,
    device::Device,
    window::{
        OVERLAY_CAPTURE_LOST, OVERLAY_DPI_CHANGED, OVERLAY_MOUSE_CLICK, OVERLAY_MOUSE_LEAVE,
        OVERLAY_MOUSE_MOVE, OverlayWindow, monitor_refresh_hz, overlay_point,
    },
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Direct2D::{
            Common::{D2D1_COLOR_F, D2D_RECT_F}, D2D1_ROUNDED_RECT,
        },
        Graphics::Gdi::{
            ClientToScreen, MONITOR_DEFAULTTONEAREST, MonitorFromPoint, ScreenToClient,
        },
        UI::{
            HiDpi::GetSystemMetricsForDpi,
            Input::KeyboardAndMouse::{
                GetCapture, GetDoubleClickTime, GetKeyState, ReleaseCapture, SetCapture, VK_MENU,
            },
            Shell::{DefSubclassProc, HDROP, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, Result},
};

use crate::{
    appbar,
    container::{
        DockLayout, DrawData, Insertion, ItemPosition, ResizeEdges, SHADOW_PAD,
        draw_drag_ghost_plate, is_vertical,
    },
    desktop_sync,
    edge_hint::{EdgeHint, HintParams, Placement},
    icons::{Icons, RETRY_DELAY},
    shell::{self, DropQueue, DropRegistration, RunningWindow, WindowTracker},
    widgets::{self, VolumeMonitor, Widgets},
};

#[path = "edits.rs"]
mod edits;

const ICON_READY: u32 = WM_APP + 40;
const WINDOW_CHANGED: u32 = WM_APP + 41;
pub(crate) const DROP_FILES: u32 = WM_APP + 42;
pub(crate) const DROP_HOVER: u32 = WM_APP + 124;
const EDGE_CHANGED: u32 = WM_APP + 43;
const CONTEXT_MENU: u32 = WM_APP + 46;
const DOCK_WHEEL: u32 = WM_APP + 47;
const VOLUME_CHANGED: u32 = WM_APP + 48;
const WINDOWS_READY: u32 = WM_APP + 125;
const POINTER_DOWN: u32 = WM_APP + 120;
const POINTER_ALT_DOWN: u32 = WM_APP + 121;
const POINTER_DRAG: u32 = WM_APP + 122;
const POINTER_UP: u32 = WM_APP + 123;
const PERF_TIMER: usize = 41;
const REVEAL_TIMER: usize = 42;
const ICON_RETRY_TIMER: usize = 43;
const ICON_AVOID_TIMER: usize = 44;
const ICON_AVOID_MS: u32 = 2000;
struct EdgeTiming {
    reveal: Duration,
    seam: Duration,
    hide: Duration,
    frequency: f32,
}

fn edge_timing(speed: DockAutoHideSpeed) -> EdgeTiming {
    // 跨屏交界处保留更长驻留，避免指针穿过相邻显示器时误唤出。
    let (reveal, seam, hide, frequency) = match speed {
        DockAutoHideSpeed::UltraFast => (0, 35, 10, 54.0),
        DockAutoHideSpeed::VeryFast => (15, 75, 15, 46.0),
        DockAutoHideSpeed::Fast => (35, 120, 110, 38.0),
        DockAutoHideSpeed::Normal => (75, 230, 220, 30.0),
        DockAutoHideSpeed::Slow => (150, 450, 400, 22.0),
    };
    EdgeTiming {
        reveal: Duration::from_millis(reveal),
        seam: Duration::from_millis(seam),
        hide: Duration::from_millis(hide),
        frequency,
    }
}
// 保留原有收起距离，恢复时额外留出空间，防止拖窗时在临界点反复开合。
const AVOIDANCE_GAP: f32 = 18.0;
const RESTORE_GAP: f32 = 24.0;
const EDGE_DETACH_DISTANCE: f32 = 96.0;
const ITEM_DRAG_THRESHOLD: f32 = 6.0;
const ITEM_REMOVE_DISTANCE: f32 = 32.0;
const PERF_MS: u32 = 2000;

pub struct DockManager {
    host: HWND,
    runtime: Option<Runtime>,
    retiring: bool,
    plugin_widgets: Vec<PluginDockWidget>,
}

impl DockManager {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            runtime: None,
            retiring: false,
            plugin_widgets: Vec::new(),
        }
    }

    pub fn configure(&mut self, config: &AppConfig) -> Result<()> {
        if config.dock.enabled && !config.dock.bars.is_empty() {
            self.configure_displays(config, topology())?;
        } else if let Some(runtime) = &mut self.runtime {
            self.retiring = true;
            runtime.environment(false, runtime.light, runtime.capture, false, false)?;
        }
        Ok(())
    }

    fn configure_displays(&mut self, config: &AppConfig, displays: Vec<Monitor>) -> Result<()> {
        self.disable();
        let mut runtime = Runtime::new(self.host, config, displays)?;
        runtime.set_plugin_widgets(&self.plugin_widgets)?;
        self.runtime = Some(runtime);
        Ok(())
    }

    pub fn refresh_displays(&mut self, config: &AppConfig) -> Result<bool> {
        let Some(runtime) = self.runtime.as_ref().filter(|_| !self.retiring) else {
            return Ok(false);
        };
        let displays = topology();
        if same_display_layout(&runtime.displays, &displays) {
            return Ok(false);
        }
        self.configure_displays(config, displays)?;
        Ok(true)
    }

    pub fn update_plugin_widgets(&mut self, widgets: Vec<PluginDockWidget>) -> Result<()> {
        self.plugin_widgets = widgets;
        if let Some(runtime) = &mut self.runtime {
            runtime.set_plugin_widgets(&self.plugin_widgets)?;
        }
        Ok(())
    }

    pub fn disable(&mut self) {
        self.runtime = None;
        self.retiring = false;
    }

    pub fn refresh_work_areas(&mut self) -> Result<()> {
        if let Some(runtime) = &mut self.runtime {
            for bar in &mut runtime.bars {
                bar.reposition()?;
            }
            runtime.update_visibility()?;
        }
        Ok(())
    }

    pub fn uses_audio(&self) -> bool {
        !self.retiring
            && self
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.has_widget(DockWidgetKind::MiniAudio))
    }

    pub fn uses_spectrum(&self) -> bool {
        !self.retiring
            && self
                .runtime
                .as_ref()
                .is_some_and(|runtime| runtime.has_widget(DockWidgetKind::MiniSpectrum))
    }

    pub fn environment(
        &mut self,
        visible: bool,
        light: bool,
        capture: bool,
        foreground: bool,
        suspend_fullscreen: bool,
    ) -> Result<()> {
        if let Some(runtime) = &mut self.runtime {
            runtime.environment(visible && !self.retiring, light, capture, foreground, suspend_fullscreen)?;
        }
        Ok(())
    }

    pub fn set_island_regions(&mut self, visible: Option<RECT>, trigger: Option<RECT>) {
        if let Some(runtime) = &mut self.runtime {
            runtime.island_regions = [visible, trigger];
        }
    }

    pub fn holds_pointer(&self, point: POINT) -> bool {
        self.runtime.as_ref().is_some_and(|runtime| runtime.bars.iter().any(|bar| {
            bar.drag.is_some()
                || (bar.promoted && in_rect(bar.sensor(), point))
                || (bar.contains_visible_point(point)
                    && unsafe { WindowFromPoint(point) } == bar.window.hwnd())
        }))
    }

    pub fn on_audio(&mut self, config: &AppConfig) {
        if self.uses_audio()
            && let Some(runtime) = &mut self.runtime
            && runtime.refresh_audio(config)
        {
            runtime.dirty_widgets(DockWidgetKind::MiniAudio);
        }
    }

    pub fn on_volume(&mut self, volume: f32, muted: bool) {
        if let Some(runtime) = &mut self.runtime
            && runtime.widgets.update_volume(volume, muted)
        {
            runtime.dirty_widgets(DockWidgetKind::MiniAudio);
        }
    }

    pub fn on_spectrum(&mut self, bars: Option<[f32; 64]>) {
        if self.uses_spectrum()
            && let Some(runtime) = &mut self.runtime
            && runtime.widgets.set_spectrum(bars)
        {
            runtime.dirty_widgets(DockWidgetKind::MiniSpectrum);
        }
    }

    pub fn message(&mut self, message: &MSG, path: &Path, config: &AppConfig) -> Result<bool> {
        let Some(runtime) = &mut self.runtime else {
            return Ok(false);
        };
        if message.hwnd != self.host {
            return Ok(false);
        }
        let handled = runtime.handle(message, path, config)?;
        if handled && !runtime.saved_bars.is_empty() {
            // 跨栏撤销反向落盘，先恢复原栏，再删除目标栏中的副本。
            runtime.undo = runtime.saved_bars.iter().rev().filter_map(|after| {
                config.dock.bars.iter().find(|before| before.id == after.id).cloned()
            }).collect();
        }
        Ok(handled)
    }

    pub fn take_bar_update(&mut self) -> Option<DockBarConfig> {
        self.runtime.as_mut()?.saved_bars.pop_front()
    }

    pub fn frame_handle(&self) -> Option<HANDLE> {
        Some(self.runtime.as_ref()?.animation.as_ref()?.timer.handle())
    }

    pub fn frame(&mut self) -> Result<()> {
        if let Some(runtime) = &mut self.runtime {
            runtime.frame()?;
        }
        Ok(())
    }

    pub fn flush(&mut self, device: &mut Option<Device>) -> Result<()> {
        if let Some(runtime) = &mut self.runtime {
            runtime.flush(device)?;
            if self.retiring && runtime.bars.iter().all(|bar| !bar.shown) {
                self.disable();
            }
        }
        Ok(())
    }
}

struct Runtime {
    host: HWND,
    bars: Vec<DockBar>,
    icons: Option<Icons>,
    drop_queue: DropQueue,
    tracker: Option<WindowTracker>,
    edges: Option<EdgeHook>,
    windows: Vec<RunningWindow>,
    window_scan_pending: bool,
    window_scan_again: bool,
    widgets: Widgets,
    app_click: Option<AppClick>,
    volume: Option<VolumeMonitor>,
    tracked_foreground: HWND,
    last_app_foreground: HWND,
    light: bool,
    real_backdrop_blur: bool,
    glass_refraction: bool,
    glass_blur_strength: u32,
    unified_material: String,
    capture: bool,
    visible: bool,
    animation: Option<Animation>,
    perf_timer: bool,
    icon_avoid_timer: bool,
    reveal_timer: Option<Instant>,
    suspend_fullscreen: bool,
    island_regions: [Option<RECT>; 2],
    displays: Vec<Monitor>,
    pending_edit: Option<edits::Pending>,
    undo: Vec<DockBarConfig>,
    saved_bars: std::collections::VecDeque<DockBarConfig>,
    desktop_watcher: Option<desktop_sync::DesktopWatcher>,
    desktop_snapshot: Option<desktop_sync::DesktopSnapshot>,
    drag_ghost: Option<DragGhost>,
}

struct DragGhostSpec {
    source_hwnd: HWND,
    target: String,
    screen: POINT,
    grab_px: [f32; 2],
    half_dip: f32,
    fit: f32,
}

/// 跨 Dock 拖拽时跟随光标的置顶鼠标穿透浮层窗口，确保拖出源 Dock 边界后仍可见。
struct DragGhost {
    window: OverlayWindow,
    target: String,
    bounds: RECT,
    dpi: u32,
    light: bool,
    capture: bool,
    half_dip: f32,
    fit: f32,
    has_bitmap: bool,
}

impl DragGhost {
    fn new(host: HWND, bounds: RECT) -> Result<Self> {
        let mut window = OverlayWindow::new(host, bounds)?;
        window.set_visible(false);
        Ok(Self {
            window,
            target: String::new(),
            bounds,
            dpi: 0,
            light: false,
            capture: false,
            half_dip: 0.0,
            fit: 1.0,
            has_bitmap: false,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn sync(
        &mut self,
        device: &Device,
        bounds: RECT,
        dpi: u32,
        target: &str,
        half_dip: f32,
        fit: f32,
        light: bool,
        capture: bool,
        icons: &mut Option<Icons>,
    ) -> Result<()> {
        if self.capture != capture {
            self.window.capture_excluded(capture)?;
            self.capture = capture;
        }
        if self.bounds != bounds {
            self.window.set_bounds(bounds)?;
            self.bounds = bounds;
        }
        let needs_draw = self.target != target
            || self.dpi != dpi
            || self.light != light
            || (self.half_dip - half_dip).abs() > 0.01
            || (self.fit - fit).abs() > 0.01
            || !self.has_bitmap;
        if needs_draw {
            let drawn = std::cell::Cell::new(false);
            let drawn_ref = &drawn;
            let target_owned = target.to_owned();
            self.window.draw(device, move |canvas, width, height| {
                let ok = draw_drag_ghost_plate(
                    canvas,
                    &target_owned,
                    [width * 0.5, height * 0.5],
                    half_dip,
                    fit,
                    light,
                    icons,
                )?;
                drawn_ref.set(ok);
                Ok(())
            })?;
            self.target.clear();
            self.target.push_str(target);
            self.dpi = dpi;
            self.light = light;
            self.half_dip = half_dip;
            self.fit = fit;
            self.has_bitmap = drawn.get();
        }
        self.window.set_topmost(true)?;
        self.window.set_visible(true);
        Ok(())
    }
}

struct AppClick {
    hwnd: HWND,
    slot: (usize, usize),
    target: String,
    screen: POINT,
    time: u32,
}

impl AppClick {
    /// 用消息时间和屏幕像素判定同一图标的两次有效点击，双击后消费这一对。
    fn register(
        previous: Option<Self>,
        current: Self,
        interval: u32,
        tolerance: [u32; 2],
    ) -> Option<Self> {
        let matched = previous.is_some_and(|first| {
            first.hwnd == current.hwnd
                && first.slot == current.slot
                && first.target == current.target
                && current.time.wrapping_sub(first.time) <= interval
                && current.screen.x.abs_diff(first.screen.x) <= tolerance[0]
                && current.screen.y.abs_diff(first.screen.y) <= tolerance[1]
        });
        (!matched).then_some(current)
    }
}

struct Animation {
    timer: FrameTimer,
    refresh_hz: u32,
    previous: Instant,
}

fn icon_resolution(bars: &[DockBar]) -> usize {
    let required = bars.iter().map(|bar| {
        to_pixels(bar.config.icon_size * bar.config.magnification, bar.monitor.dpi)
    }).max().unwrap_or_default();
    crate::icons::raster_edge(required)
}

impl Runtime {
    fn new(host: HWND, config: &AppConfig, displays: Vec<Monitor>) -> Result<Self> {
        let queue = DropQueue::default();
        let mut bars = Vec::new();
        for bar in &config.dock.bars {
            if let Some(monitor) = choose_monitor(&displays, bar) {
                let current = monitor.current();
                let monitor = current.as_ref().unwrap_or(monitor);
                bars.push(DockBar::new(host, bar, monitor, queue.clone())?);
            }
        }
        let has_apps = bars.iter().any(|bar| {
            bar.layout
                .containers
                .iter()
                .any(|c| c.items.iter().any(|i| i.identity.is_some()))
        });
        let icons = if has_apps {
            match Icons::start(host, ICON_READY, icon_resolution(&bars)) {
                Ok(icons) => Some(icons),
                Err(error) => {
                    eprintln!("Unable to start Dock icon worker: {error}");
                    None
                }
            }
        } else {
            None
        };
        let tracker = has_apps
            .then(|| WindowTracker::new(host, WINDOW_CHANGED, WINDOWS_READY))
            .transpose()?;
        let edges = bars
            .iter()
            .any(DockBar::has_edge_sensor)
            .then(|| EdgeHook::new(host))
            .transpose()?;
        let desktop_sync_bars: Vec<&lumi_core::config::DockDesktopSyncConfig> = bars
            .iter()
            .filter_map(|bar| bar.config.desktop_sync.as_ref().filter(|s| s.enabled))
            .collect();
        let desktop_watcher = (!desktop_sync_bars.is_empty()).then(|| {
            let include_public = desktop_sync_bars
                .iter()
                .any(|sync| sync.include_public_desktop);
            desktop_sync::DesktopWatcher::start(host, include_public)
        });
        let mut runtime = Self {
            host,
            bars,
            icons,
            drop_queue: queue,
            tracker,
            edges,
            windows: Vec::new(),
            window_scan_pending: false,
            window_scan_again: false,
            widgets: Widgets::default(),
            app_click: None,
            volume: None,
            tracked_foreground: HWND::default(),
            last_app_foreground: HWND::default(),
            light: theme::is_apps_light_theme(),
            real_backdrop_blur: config.aesthetics.real_backdrop_blur,
            glass_refraction: config.aesthetics.glass_refraction,
            glass_blur_strength: config.aesthetics.glass_blur_strength,
            unified_material: config.aesthetics.unified_material.clone(),
            capture: false,
            visible: false,
            animation: None,
            perf_timer: false,
            icon_avoid_timer: false,
            reveal_timer: None,
            suspend_fullscreen: false,
            island_regions: [None; 2],
            displays,
            pending_edit: None,
            undo: Vec::new(),
            saved_bars: Default::default(),
            desktop_watcher,
            desktop_snapshot: None,
            drag_ghost: None,
        };
        if runtime.has_widget(DockWidgetKind::MiniAudio) {
            runtime.refresh_audio(config);
        }
        runtime.sync_icons();
        Ok(runtime)
    }

    fn sync_icons(&mut self) {
        if let Some(icons) = &mut self.icons {
            let targets = self
                .bars
                .iter()
                .flat_map(|bar| {
                    bar.config
                        .containers
                        .iter()
                        .flat_map(|container| container.items.iter())
                        .chain(bar.synced_items.iter())
                })
                .filter_map(|item| match item {
                    DockItemConfig::App { target, .. } => Some(target.as_str()),
                    _ => None,
                });
            icons.sync_targets(targets);
        }
    }

    fn apply_desktop_snapshot(&mut self, config_path: &Path) -> Result<()> {
        let Some(snapshot) = self.desktop_snapshot.clone() else {
            return Ok(());
        };
        let mut any_changed = false;
        for bar in &mut self.bars {
            let Some(sync_cfg) = bar.config.desktop_sync.clone().filter(|s| s.enabled) else {
                if bar.apply_synced_items(Vec::new())? {
                    any_changed = true;
                }
                continue;
            };
            let state_path = AppConfig::desktop_sync_state_path(config_path, &bar.config.id);
            let state = desktop_sync::load_or_init_state(&state_path, &snapshot);
            let items = desktop_sync::resolve_synced_items(&snapshot, &sync_cfg, &state);
            if bar.apply_synced_items(items)? {
                any_changed = true;
            }
        }
        if any_changed {
            self.refresh_pin_services()?;
            self.update_visibility()?;
        }
        Ok(())
    }

    pub(super) fn hide_desktop_synced_item(
        &mut self,
        config_path: &Path,
        bar_id: &str,
        target: &str,
    ) -> Result<()> {
        let state_path = AppConfig::desktop_sync_state_path(config_path, bar_id);
        let snapshot = self.desktop_snapshot.clone().unwrap_or_default();
        let mut state = desktop_sync::load_or_init_state(&state_path, &snapshot);
        let key = desktop_sync::normalize_path_key(Path::new(target));
        if state.ignored.insert(key) {
            let _ = desktop_sync::save_state(&state_path, &state);
            crate::sounds::removed();
            self.apply_desktop_snapshot(config_path)?;
        }
        Ok(())
    }

    pub(super) fn restore_desktop_synced_ignored(
        &mut self,
        config_path: &Path,
        bar_id: &str,
    ) -> Result<()> {
        let state_path = AppConfig::desktop_sync_state_path(config_path, bar_id);
        let snapshot = self.desktop_snapshot.clone().unwrap_or_default();
        let mut state = desktop_sync::load_or_init_state(&state_path, &snapshot);
        if !state.ignored.is_empty() {
            state.ignored.clear();
            let _ = desktop_sync::save_state(&state_path, &state);
            self.apply_desktop_snapshot(config_path)?;
        }
        Ok(())
    }

    pub(super) fn reset_desktop_synced_baseline(
        &mut self,
        config_path: &Path,
        bar_id: &str,
    ) -> Result<()> {
        let state_path = AppConfig::desktop_sync_state_path(config_path, bar_id);
        let snapshot = self.desktop_snapshot.clone().unwrap_or_default();
        let mut state = desktop_sync::load_or_init_state(&state_path, &snapshot);
        state.baseline = snapshot.entries.iter().map(|e| e.key.clone()).collect();
        let _ = desktop_sync::save_state(&state_path, &state);
        self.apply_desktop_snapshot(config_path)?;
        Ok(())
    }

    fn has_widget(&self, kind: DockWidgetKind) -> bool {
        self.bars.iter().any(|bar| bar.layout.has_widget(kind))
    }

    fn refresh_audio(&mut self, config: &AppConfig) -> bool {
        let changed = self.widgets.refresh_audio(&config.audio);
        let id = self.widgets.audio.as_ref().map(|device| device.id.as_str());
        if self.volume.as_ref().map(|monitor| monitor.id.as_str()) != id {
            self.volume = id.and_then(|id| VolumeMonitor::new(id, self.host, VOLUME_CHANGED).ok());
        }
        changed
    }

    fn dirty_widgets(&mut self, kind: DockWidgetKind) {
        for bar in &mut self.bars {
            bar.dirty |= bar.shown && bar.layout.has_widget(kind);
        }
    }

    fn refresh_windows(&mut self) {
        let Some(tracker) = self.tracker.as_ref().filter(|_| self.visible) else {
            return;
        };
        if self.window_scan_pending {
            self.window_scan_again = true;
            return;
        }
        let need_aumid = self.bars.iter().any(|bar| {
            bar.layout
                .containers
                .iter()
                .flat_map(|container| &container.items)
                .any(|item| {
                    item.identity
                        .as_ref()
                        .is_some_and(shell::AppIdentity::needs_aumid)
                })
        });
        self.window_scan_pending = tracker.request(need_aumid);
    }

    fn collect_windows(&mut self) {
        let Some(windows) = self.tracker.as_ref().and_then(WindowTracker::snapshot) else {
            return;
        };
        self.window_scan_pending = false;
        for bar in &mut self.bars {
            bar.dirty |= bar
                .layout
                .containers
                .iter()
                .flat_map(|container| &container.items)
                .any(|item| {
                    let indicator = |windows: &[RunningWindow]| {
                        item.running(windows).map(|window| window.active)
                    };
                    indicator(&self.windows) != indicator(&windows)
                });
        }
        self.windows = windows;
        if std::mem::take(&mut self.window_scan_again) {
            self.refresh_windows();
        }
    }

    fn environment(
        &mut self,
        visible: bool,
        light: bool,
        capture: bool,
        foreground: bool,
        suspend_fullscreen: bool,
    ) -> Result<()> {
        let changed = self.visible != visible;
        self.visible = visible;
        self.suspend_fullscreen = suspend_fullscreen;
        let active = unsafe { GetForegroundWindow() };
        if visible && (changed || (foreground && self.tracked_foreground != active)) {
            self.refresh_windows();
        }
        self.tracked_foreground = active;
        for bar in &mut self.bars {
            if self.capture != capture {
                bar.window.capture_excluded(capture)?;
                bar.capture_excluded = capture;
                if let Some(layer) = &bar.backdrop {
                    layer.window.capture_excluded(capture)?;
                }
            }
            bar.dirty |= self.light != light;
            if !visible && changed {
                bar.reserve_enabled = false;
                bar.reservation.clear();
                bar.cancel_drag()?;
                bar.reset_edge_reveal();
                bar.set_revealed(false);
            }
        }
        self.sync_icon_avoid_timer();
        self.light = light;
        self.capture = capture;
        self.update_visibility()
    }

    fn sync_icon_avoid_timer(&mut self) {
        let need = self.visible && self.bars.iter().any(|bar| bar.reserve_enabled);
        if need && !self.icon_avoid_timer {
            self.icon_avoid_timer = arm(self.host, ICON_AVOID_TIMER, ICON_AVOID_MS).is_ok();
        } else if !need && self.icon_avoid_timer {
            let _ = unsafe { KillTimer(self.host, ICON_AVOID_TIMER) };
            self.icon_avoid_timer = false;
        }
    }

    fn update_visibility(&mut self) -> Result<()> {
        if self.visible {
            let active = unsafe { GetForegroundWindow() };
            let effective = if is_taskbar_window(active) {
                // 点击任务栏切换窗口时，若原前景应用窗口仍可见且未最小化，沿用其前景状态，
                // 避免误判为回到桌面导致已收起的 Dock 闪现并在鼠标上移时被置顶。
                if !self.last_app_foreground.is_invalid()
                    && unsafe {
                        IsWindow(self.last_app_foreground).as_bool()
                            && IsWindowVisible(self.last_app_foreground).as_bool()
                            && !IsIconic(self.last_app_foreground).as_bool()
                    }
                {
                    self.last_app_foreground
                } else {
                    active
                }
            } else {
                self.last_app_foreground = active;
                active
            };
            let foreground = foreground_window(effective);
            let cursor = cursor();
            let island_owns_pointer = cursor.is_some_and(|point| self.island_regions.iter()
                .flatten().any(|&region| in_rect(region, point)));
            let now = Instant::now();
            let cross_drag_active = self.bars.iter().any(|b| {
                b.drag
                    .as_ref()
                    .is_some_and(|d| d.active && matches!(d.kind, DragKind::Item { .. }))
            });
            for bar in &mut self.bars {
                let offline = !bar.config.fallback_primary && bar.config.monitor_device_id.as_ref()
                    .is_some_and(|id| !self.displays.iter().any(|m| m.physical_displays.iter()
                        .any(|d| d.id.eq_ignore_ascii_case(id))));
                let reserve = !offline && bar.config.reserve_work_area;
                if reserve != bar.reserve_enabled {
                    bar.reserve_enabled = reserve;
                    bar.reposition()?;
                }
                let suspended = offline || (self.suspend_fullscreen
                    && foreground.fullscreen_on_dock_monitor(bar.monitor.handle, self.displays.len() == 1));
                if suspended {
                    if !bar.suspended {
                        bar.cancel_drag()?;
                        bar.reset_edge_reveal();
                        bar.reveal = SpringSolver::new(0.0, edge_timing(bar.config.auto_hide_speed).frequency, 0.002);
                        bar.finish_exit();
                    }
                } else {
                    bar.update_target(
                        foreground,
                        cursor,
                        island_owns_pointer,
                        cross_drag_active,
                        now,
                    );
                }
                bar.suspended = suspended;
            }
        }
        self.sync_icon_avoid_timer();
        self.update_sensors();
        Ok(())
    }

    fn update_sensors(&self) {
        if let Some(edges) = &self.edges {
            edges.update(
                self.bars
                    .iter()
                    .filter(|bar| self.visible && !bar.suspended && bar.has_edge_sensor())
                    .flat_map(|bar| {
                        bar.reveal_sensors()
                            .flat_map(|sensor| std::iter::once(sensor).chain(bar.seam_sensors(sensor)))
                            .chain(bar.hint_placement().map(|placement| placement.proximity))
                    })
                    .collect(),
            );
        }
    }

    fn handle(&mut self, msg: &MSG, config_path: &Path, config: &AppConfig) -> Result<bool> {
        let hwnd = HWND(msg.wParam.0 as *mut _);
        match msg.message {
            appbar::REFRESH if self.bar(hwnd).is_some() => {
                if let Some(bar) = self.bar_mut(hwnd).filter(|bar| bar.reserve_enabled) {
                    if msg.lParam.0 != 0 {
                        bar.reservation.clear();
                    }
                    bar.reposition()?;
                }
                self.update_visibility()?;
            }
            edits::EDIT_READY => self.complete_edit()?,
            ICON_READY => {
                if self.icons.as_mut().is_some_and(Icons::collect) {
                    for bar in &mut self.bars {
                        bar.dirty |= bar.shown;
                    }
                    if let Some(ghost) = &mut self.drag_ghost {
                        ghost.has_bitmap = false;
                    }
                    if self.icons.as_ref().is_some_and(Icons::has_failed) {
                        arm(
                            self.host,
                            ICON_RETRY_TIMER,
                            (RETRY_DELAY.as_millis() + 100) as u32,
                        )?;
                    }
                }
            }
            WM_TIMER if msg.wParam.0 == ICON_RETRY_TIMER => {
                let _ = unsafe { KillTimer(self.host, ICON_RETRY_TIMER) };
                if let Some(icons) = &mut self.icons {
                    icons.retry_failed();
                }
            }
            WM_TIMER if msg.wParam.0 == ICON_AVOID_TIMER => {
                if self.visible {
                    for bar in &mut self.bars {
                        if bar.reserve_enabled && bar.drag.is_none() {
                            bar.reservation.sync(bar.bounds, bar.monitor.work, bar.config.edge);
                        }
                    }
                }
            }
            WINDOW_CHANGED => {
                if let Some(tracker) = &self.tracker {
                    tracker.acknowledge();
                }
                self.refresh_windows();
                self.update_visibility()?;
            }
            WINDOWS_READY => self.collect_windows(),
            EDGE_CHANGED => self.update_visibility()?,
            WM_TIMER if msg.wParam.0 == REVEAL_TIMER => {
                let _ = unsafe { KillTimer(self.host, REVEAL_TIMER) };
                self.reveal_timer = None;
                self.update_visibility()?;
            }
            VOLUME_CHANGED => {
                if let Some((volume, muted)) = self
                    .volume
                    .as_ref()
                    .and_then(|monitor| monitor.current().ok())
                    && self.widgets.update_volume(volume, muted)
                {
                    self.dirty_widgets(DockWidgetKind::MiniAudio);
                }
            }
            DROP_FILES => self.pin_drops(config_path)?,
            desktop_sync::DESKTOP_SYNC_READY => {
                if let Some(snapshot) = self
                    .desktop_watcher
                    .as_ref()
                    .and_then(desktop_sync::DesktopWatcher::latest_snapshot)
                {
                    self.desktop_snapshot = Some(snapshot);
                    self.apply_desktop_snapshot(config_path)?;
                }
            }
            DROP_HOVER if self.bar(hwnd).is_some() => {
                let bar = self.bar_mut(hwnd).unwrap();
                bar.hover(None);
                bar.dirty = true;
                self.update_visibility()?;
            }
            WM_TIMER if msg.wParam.0 == PERF_TIMER => {
                if self.perf_timer && self.widgets.perf.sample(Instant::now()) {
                    self.dirty_widgets(DockWidgetKind::SystemPerf);
                }
            }
            OVERLAY_DPI_CHANGED if self.bar(hwnd).is_some() => {
                if let Some(bar) = self.bar_mut(hwnd) {
                    bar.reposition()?;
                }
                self.update_visibility()?;
            }
            POINTER_DOWN | POINTER_ALT_DOWN if self.pending_edit.is_some() => return Ok(true),
            POINTER_DOWN | POINTER_ALT_DOWN if self.bar(hwnd).is_some() => {
                if msg.message == POINTER_ALT_DOWN {
                    self.app_click = None;
                }
                let screen = overlay_point(msg.lParam);
                let bar = self.bar_mut(hwnd).unwrap();
                if let Some(point) = client_point(hwnd, screen) {
                    bar.begin_drag(screen, point, msg.message == POINTER_ALT_DOWN);
                }
            }
            POINTER_DRAG if self.bar(hwnd).is_some() => {
                let screen = overlay_point(msg.lParam);
                let is_item_drag = {
                    let bar = self
                        .bars
                        .iter_mut()
                        .find(|bar| bar.window.hwnd() == hwnd)
                        .unwrap();
                    bar.drag_to(screen, &self.displays)?;
                    bar.drag.as_ref().is_some_and(|drag| {
                        drag.active && matches!(drag.kind, DragKind::Item { .. })
                    })
                };
                if is_item_drag {
                    self.sync_cross_drag(hwnd, screen)?;
                    self.update_visibility()?;
                }
            }
            POINTER_UP if self.bar(hwnd).is_some() => {
                let screen = overlay_point(msg.lParam);
                // Windows 可能合并移动消息，松手坐标也要参与拖动阈值和跨栏判定。
                let bar = self
                    .bars
                    .iter_mut()
                    .find(|bar| bar.window.hwnd() == hwnd)
                    .unwrap();
                bar.drag_to(screen, &self.displays)?;
                if self.cross_drop(config_path, hwnd, screen)? {
                    self.app_click = None;
                    return Ok(true);
                }
                let over_other_bar = self
                    .bars
                    .iter()
                    .any(|bar| bar.window.hwnd() != hwnd && bar.contains_visible_point(screen));
                let bar = self
                    .bars
                    .iter_mut()
                    .find(|bar| bar.window.hwnd() == hwnd)
                    .unwrap();
                let point = client_point(hwnd, screen);
                let hit = point.and_then(|point| {
                    let (x, y) = bar.local_point(point);
                    bar.layout.hit(x, y)
                });
                let mut click = bar.take_widget_click(hit);
                if bar.drag.is_some() {
                    click = bar.drag.as_ref().is_some_and(|drag| {
                        !drag.active && matches!(
                            drag.kind,
                            DragKind::Item { container, index, .. }
                                if hit == Some((container, Some(index)))
                        )
                    });
                    match bar.finish_drag(config_path, screen, over_other_bar)? {
                        DragOutcome::SavedBar => {
                            let updated = bar.config.clone();
                            self.saved_bars.push_back(updated);
                            self.sync_icons();
                        }
                        DragOutcome::HideSynced { bar_id, target } => {
                            self.hide_desktop_synced_item(config_path, &bar_id, &target)?;
                        }
                        DragOutcome::None => {}
                    }
                    self.clear_cross_drag();
                    self.update_visibility()?;
                }
                if click && let Some(point) = point {
                    let click = MSG {
                        message: OVERLAY_MOUSE_CLICK,
                        lParam: pack_point(point),
                        ..*msg
                    };
                    self.input(&click, hwnd, config_path, config)?;
                } else {
                    self.app_click = None;
                }
            }
            OVERLAY_CAPTURE_LOST if self.bar(hwnd).is_some() => {
                if unsafe { GetCapture() } != hwnd {
                    if self.bar(hwnd).is_some_and(|bar| bar.drag.is_some()) {
                        self.app_click = None;
                    }
                    self.bar_mut(hwnd).unwrap().cancel_drag()?;
                    self.clear_cross_drag();
                    self.update_visibility()?;
                }
            }
            OVERLAY_MOUSE_MOVE | OVERLAY_MOUSE_LEAVE if self.bar(hwnd).is_some() => {
                let bar = self.bar_mut(hwnd).unwrap();
                let cursor = (msg.message == OVERLAY_MOUSE_MOVE)
                    .then(|| bar.local_point(overlay_point(msg.lParam)));
                if bar.drag.is_some() {
                    return Ok(true);
                }
                if cursor.is_some() {
                    let mut screen = overlay_point(msg.lParam);
                    unsafe {
                        let _ = ClientToScreen(hwnd, &mut screen);
                    }
                    if bar.hover_reset_point == Some(screen) {
                        return Ok(true);
                    }
                    bar.hover_reset_point = None;
                    bar.update_cursor(cursor);
                }
                bar.pointer_over = cursor.is_some();
                bar.hover_pending = true;
            }
            OVERLAY_MOUSE_CLICK | CONTEXT_MENU | DOCK_WHEEL if self.bar(hwnd).is_some() => {
                self.input(msg, hwnd, config_path, config)?;
                self.update_visibility()?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn bar(&self, hwnd: HWND) -> Option<&DockBar> {
        self.bars.iter().find(|bar| bar.window.hwnd() == hwnd)
    }

    fn bar_mut(&mut self, hwnd: HWND) -> Option<&mut DockBar> {
        self.bars.iter_mut().find(|bar| bar.window.hwnd() == hwnd)
    }

    fn sync_cross_drag(&mut self, source_hwnd: HWND, screen: POINT) -> Result<()> {
        let Some(target) = self
            .bar(source_hwnd)
            .and_then(DockBar::dragged_item_target)
        else {
            self.clear_cross_drag();
            return Ok(());
        };
        for bar in &mut self.bars {
            let next = if bar.window.hwnd() == source_hwnd {
                None
            } else {
                bar.insertion_at(screen)
                    .filter(|slot| bar.can_accept_external_target(slot.container, &target))
            };
            if bar.external_insertion != next {
                bar.external_insertion = next;
                bar.dirty = true;
            }
        }
        Ok(())
    }

    fn clear_cross_drag(&mut self) {
        for bar in &mut self.bars {
            if bar.external_insertion.take().is_some() {
                bar.dirty = true;
            }
        }
        self.drag_ghost = None;
    }

    fn pin_drops(&mut self, path: &Path) -> Result<()> {
        let drops = std::mem::take(&mut *self.drop_queue.borrow_mut());
        for drop in drops {
            let Some(bar) = self.bar(drop.hwnd) else {
                continue;
            };
            if let Some(slot) = bar.insertion_at(drop.screen) {
                self.edit_pins(
                    path,
                    drop.hwnd,
                    slot.container,
                    drop.files,
                    None,
                    Some(slot.index),
                )?;
            }
        }
        Ok(())
    }

    fn edit_pins(
        &mut self,
        path: &Path,
        hwnd: HWND,
        container: usize,
        add: Vec<String>,
        remove: Option<&str>,
        insertion: Option<usize>,
    ) -> Result<()> {
        if self.pending_edit.is_some() { return Ok(()); }
        let bar = self.bar_mut(hwnd).unwrap();
        if bar.drag.is_some() || bar.config.locked {
            return Ok(());
        }
        let mut updated = bar.config.clone();
        let items = &mut updated.containers[container];
        let mut changed = false;
        let mut index = insertion
            .unwrap_or(items.items.len())
            .min(items.items.len());
        for target in add {
            if items.pin(target) {
                let item = items.items.pop().unwrap();
                items.items.insert(index, item);
                index += 1;
                changed = true;
            }
        }
        if let Some(target) = remove {
            let previous = items.items.len();
            items.items.retain(|item| !matches!(item,
                DockItemConfig::App { target: existing, .. } if existing.eq_ignore_ascii_case(target)
            ));
            changed |= items.items.len() != previous;
        }
        if !changed || !bar.save_items(path, updated.clone(), None)? {
            return Ok(());
        }
        if remove.is_some() {
            crate::sounds::removed();
        }
        self.saved_bars.push_back(updated);
        self.refresh_pin_services()
    }

    fn refresh_pin_services(&mut self) -> Result<()> {
        if self.icons.is_none() {
            match Icons::start(self.host, ICON_READY, icon_resolution(&self.bars)) {
                Ok(icons) => self.icons = Some(icons),
                Err(error) => eprintln!("Unable to start Dock icon worker: {error}"),
            }
        }
        self.sync_icons();
        if self.tracker.is_none() {
            self.tracker = Some(WindowTracker::new(self.host, WINDOW_CHANGED, WINDOWS_READY)?);
        }
        self.refresh_windows();
        self.update_sensors();
        Ok(())
    }

    fn input(&mut self, msg: &MSG, hwnd: HWND, path: &Path, config: &AppConfig) -> Result<()> {
        let previous_click = self.app_click.take();
        let bar = self.bar(hwnd).unwrap();
        let point = if msg.message == DOCK_WHEEL {
            let Some(point) = cursor().and_then(|point| client_point(hwnd, point)) else {
                return Ok(());
            };
            point
        } else {
            overlay_point(msg.lParam)
        };
        let (x, y) = bar.local_point(point);
        let Some((container, item_index)) = bar.layout.hit(x, y) else {
            return Ok(());
        };
        let mut screen = point;
        let _ = unsafe { ClientToScreen(hwnd, &mut screen) };
        if msg.message == CONTEXT_MENU && (item_index.is_none() || item_index.is_some_and(|i| {
            matches!(bar.layout.containers[container].items[i].config, DockItemConfig::App { .. })
        })) {
            return self.edit_menu(path, hwnd, screen, container, item_index);
        }
        let Some(index) = item_index else { return Ok(()) };
        let item = &bar.layout.containers[container].items[index];
        match &item.config {
            DockItemConfig::App { target, .. } if msg.message == OVERLAY_MOUSE_CLICK => {
                let target = target.clone();
                let identity = item.identity.clone();
                let window = item.running(&self.windows).cloned();
                let dpi = bar.window.dpi();
                let interval = unsafe { GetDoubleClickTime() };
                let tolerance = [SM_CXDOUBLECLK, SM_CYDOUBLECLK].map(|metric| {
                    (unsafe { GetSystemMetricsForDpi(metric, dpi) }.max(1) / 2) as u32
                });
                let click = AppClick {
                    hwnd,
                    slot: (container, index),
                    target: target.clone(),
                    screen,
                    time: msg.time,
                };
                self.app_click = AppClick::register(previous_click, click, interval, tolerance);
                if self.app_click.is_some() {
                    return Ok(());
                }
                self.bar_mut(hwnd).unwrap().animate_launch(screen, container, index);
                shell::activate(&target, identity.as_ref(), window.as_ref());
            }
            DockItemConfig::Widget {
                kind: DockWidgetKind::MiniAudio,
                ..
            } => {
                match msg.message {
                    OVERLAY_MOUSE_CLICK => self.widgets.click_audio(&config.audio),
                    DOCK_WHEEL => self.widgets.wheel_audio(&config.audio, msg.lParam.0 as i16),
                    CONTEXT_MENU => {
                        if shell::menu(hwnd, screen, &[(1, "切换静音")]) == 1
                            && let Some(device) = &self.widgets.audio
                        {
                            let _ = lumi_audio::set_mute(&device.id, !device.muted);
                            self.widgets.refresh_audio(&config.audio);
                        }
                    }
                    _ => {}
                }
                self.refresh_audio(config);
                self.dirty_widgets(DockWidgetKind::MiniAudio);
            }
            DockItemConfig::Widget {
                kind: DockWidgetKind::FolderStack,
                path: folder,
            } => {
                if let Some(folder) = widgets::folder_base(folder.as_deref()) {
                    match msg.message {
                        OVERLAY_MOUSE_CLICK => widgets::open_stack(hwnd, screen, &folder),
                        CONTEXT_MENU => {
                            match shell::menu(hwnd, screen, &[(1, "固定文件夹"), (2, "打开文件夹")])
                            {
                                1 => self.edit_pins(
                                    path,
                                    hwnd,
                                    container,
                                    vec![folder.to_string_lossy().into_owned()],
                                    None,
                                    None,
                                )?,
                                2 => shell::launch(hwnd, &folder.to_string_lossy()),
                                _ => {}
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn sort_pins(&mut self, path: &Path, hwnd: HWND, container: usize) -> Result<()> {
        let bar = self.bar_mut(hwnd).unwrap();
        if bar.drag.is_some() {
            return Ok(());
        }
        let mut updated = bar.config.clone();
        let items = &mut updated.containers[container].items;
        let mut apps = items
            .iter()
            .filter_map(|item| match item {
                DockItemConfig::App { target, label } => {
                    Some((shell::app_label(target, label).to_lowercase(), item.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        apps.sort_by(|a, b| a.0.cmp(&b.0));
        for (slot, (_, item)) in items
            .iter_mut()
            .filter(|item| matches!(item, DockItemConfig::App { .. }))
            .zip(apps)
        {
            *slot = item;
        }
        self.submit(path, vec![updated]);
        Ok(())
    }

    fn set_plugin_widgets(&mut self, widgets: &[PluginDockWidget]) -> Result<()> {
        for (index, bar) in self.bars.iter_mut().enumerate() {
            let next: Vec<_> = widgets.iter().filter(|widget| {
                widget.target_bar.as_ref().map_or(index == 0, |id| id == &bar.config.id)
            }).cloned().collect();
            if bar.plugin_widgets != next {
                bar.plugin_widgets = next;
                bar.dirty = true;
                bar.reposition()?;
            }
        }
        self.update_sensors();
        Ok(())
    }

    fn frame(&mut self) -> Result<()> {
        let Some(animation) = &mut self.animation else {
            return Ok(());
        };
        let now = Instant::now();
        let dt = now - std::mem::replace(&mut animation.previous, now);
        animation.timer.schedule_next(now)?;
        let point = cursor();
        let mut visibility_changed = false;
        for bar in &mut self.bars {
            if let Some(hint) = &mut bar.edge_hint {
                hint.update_pointer(point);
                hint.advance(dt);
            }
            if !bar.animating() {
                continue;
            }
            let was_shown = bar.shown;
            if bar.pointer_over || bar.hover_pending {
                let local = point
                    .filter(|_| bar.pointer_over)
                    .and_then(|point| client_point(bar.window.hwnd(), point))
                    .map(|point| bar.local_point(point));
                bar.hover(local);
            }
            bar.step(dt);
            visibility_changed |= was_shown != bar.shown;
        }
        if visibility_changed {
            self.update_sensors();
        }
        Ok(())
    }

    fn flush(&mut self, device: &mut Option<Device>) -> Result<()> {
        let deadline = self.bars.iter().filter_map(|bar| bar.edge_deadline.map(|edge| edge.at)).min();
        if self.reveal_timer != deadline {
            if let Some(deadline) = deadline {
                let millis = deadline.saturating_duration_since(Instant::now()).as_nanos().div_ceil(1_000_000);
                arm(self.host, REVEAL_TIMER, millis.max(1) as u32)?;
            } else {
                let _ = unsafe { KillTimer(self.host, REVEAL_TIMER) };
            }
            self.reveal_timer = deadline;
        }
        let perf = self.visible
            && self
                .bars
                .iter()
                .any(|bar| bar.shown && bar.layout.has_widget(DockWidgetKind::SystemPerf));
        if perf != self.perf_timer {
            if perf {
                self.widgets.perf.sample(Instant::now());
                self.dirty_widgets(DockWidgetKind::SystemPerf);
                arm(self.host, PERF_TIMER, PERF_MS)?;
            } else {
                let _ = unsafe { KillTimer(self.host, PERF_TIMER) };
                self.widgets.perf.reset();
            }
            self.perf_timer = perf;
        }
        let point = (self.visible && self.bars.iter().any(|bar| bar.hint_placement().is_some()))
            .then(cursor)
            .flatten();
        let ghost_spec = self.bars.iter().find_map(|bar| {
            let drag = bar.drag.as_ref().filter(|d| d.active)?;
            let DragKind::Item {
                container,
                index,
                point,
                grab,
                ..
            } = drag.kind
            else {
                return None;
            };
            let target = bar.dragged_item_target()?;
            let (half_dip, fit) = bar.layout.drag_ghost_metrics(container, index)?;
            let (_, scale_px) = bar.layout_transform();
            Some(DragGhostSpec {
                source_hwnd: bar.window.hwnd(),
                target,
                screen: point,
                grab_px: [grab[0] * scale_px, grab[1] * scale_px],
                half_dip,
                fit,
            })
        });
        let mut ghost_source = None;
        if let Some(spec) = ghost_spec {
            let dpi = self
                .displays
                .iter()
                .find(|monitor| in_rect(monitor.area, spec.screen))
                .map_or(96, |monitor| monitor.dpi.max(96));
            let center_x = spec.screen.x + spec.grab_px[0].round() as i32;
            let center_y = spec.screen.y + spec.grab_px[1].round() as i32;
            let pad_dip = 6.0 * spec.fit;
            let side_px = to_pixels((spec.half_dip + pad_dip) * 2.0, dpi).max(16);
            let left = center_x - side_px / 2;
            let top = center_y - side_px / 2;
            let bounds = RECT {
                left,
                top,
                right: left + side_px,
                bottom: top + side_px,
            };
            let ghost_result = (|| -> Result<()> {
                if device.is_none() {
                    *device = Some(Device::new()?);
                }
                if self.drag_ghost.is_none() {
                    self.drag_ghost = Some(DragGhost::new(self.host, bounds)?);
                }
                self.drag_ghost.as_mut().unwrap().sync(
                    device.as_ref().unwrap(),
                    bounds,
                    dpi,
                    &spec.target,
                    spec.half_dip,
                    spec.fit,
                    self.light,
                    self.capture,
                    &mut self.icons,
                )
            })();
            match ghost_result {
                Ok(()) => ghost_source = Some(spec.source_hwnd),
                Err(error) => {
                    eprintln!("Unable to update Dock drag ghost: {error}");
                    self.drag_ghost = None;
                }
            }
        } else {
            self.drag_ghost = None;
        }
        for bar in &mut self.bars {
            let placement = self.visible.then(|| bar.hint_placement()).flatten();
            if let Some(placement) = placement {
                if bar.edge_hint.is_none() {
                    bar.edge_hint = Some(EdgeHint::new(self.host, placement)?);
                }
                let hint = bar.edge_hint.as_mut().unwrap();
                let params = HintParams::from_config(&bar.config);
                hint.update(placement, params, point, self.light, self.capture)?;
                if hint.needs_draw() {
                    if device.is_none() {
                        *device = Some(Device::new()?);
                    }
                    hint.draw(device.as_ref().unwrap())?;
                }
            } else {
                bar.edge_hint = None;
            }
            if bar.shown && bar.dirty {
                if device.is_none() {
                    *device = Some(Device::new()?);
                }
                bar.draw(
                    device.as_ref().unwrap(),
                    self.light,
                    self.real_backdrop_blur,
                    self.glass_refraction,
                    self.glass_blur_strength,
                    &self.unified_material,
                    ghost_source == Some(bar.window.hwnd()),
                    &mut self.icons,
                    &self.windows,
                    &self.widgets,
                )?;
            }
        }
        if self.bars.iter().all(|bar| !bar.shown)
            && let Some(icons) = &mut self.icons
        {
            icons.clear_bitmaps();
        }
        let refresh_hz = self
            .bars
            .iter()
            .filter_map(|bar| {
                if bar.animating() {
                    Some(bar.refresh_hz)
                } else if bar.edge_hint.as_ref().is_some_and(EdgeHint::animating) {
                    Some(60)
                } else {
                    None
                }
            })
            .max();
        if refresh_hz != self.animation.as_ref().map(|animation| animation.refresh_hz) {
            self.animation = if let Some(refresh_hz) = refresh_hz {
                let now = Instant::now();
                Some(Animation {
                    timer: FrameTimer::new(refresh_hz, now)?,
                    refresh_hz,
                    previous: self
                        .animation
                        .as_ref()
                        .map_or(now, |animation| animation.previous),
                })
            } else {
                None
            };
        }
        Ok(())
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = unsafe { KillTimer(self.host, PERF_TIMER) };
        let _ = unsafe { KillTimer(self.host, REVEAL_TIMER) };
        let _ = unsafe { KillTimer(self.host, ICON_RETRY_TIMER) };
        let _ = unsafe { KillTimer(self.host, ICON_AVOID_TIMER) };
    }
}

fn persist_bar(path: &Path, bar: &DockBarConfig) -> bool {
    match AppConfig::save_dock_bar(path, bar) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("Unable to save Dock bar {}: {error}", bar.id);
            false
        }
    }
}

fn move_item(
    bar: &mut DockBarConfig,
    source: usize,
    index: usize,
    destination: usize,
    slot: usize,
) {
    let DockItemConfig::App { target, .. } = &bar.containers[source].items[index] else {
        return;
    };
    if source != destination && bar.containers[destination].items.iter().any(|item| {
        matches!(item, DockItemConfig::App { target: existing, .. } if existing.eq_ignore_ascii_case(target))
    }) {
        return;
    }
    let slot = slot - usize::from(source == destination && index < slot);
    let item = bar.containers[source].items.remove(index);
    bar.containers[destination].items.insert(slot, item);
}

fn arm(host: HWND, timer: usize, interval: u32) -> Result<()> {
    if unsafe { SetTimer(host, timer, interval, None) } == 0 {
        Err(Error::from_win32())
    } else {
        Ok(())
    }
}

fn resize_dimensions(
    initial: [usize; 2],
    steps: [i32; 2],
    edges: ResizeEdges,
    count: usize,
) -> Option<[u32; 2]> {
    let wanted_cols = (initial[0] as i32 + steps[0]).clamp(1, 24) as u32;
    let wanted_rows = (initial[1] as i32 + steps[1]).clamp(1, 12) as u32;
    (1u32..=24)
        .flat_map(|cols| (1u32..=12).map(move |rows| [cols, rows]))
        .filter(|&[cols, rows]| {
            (edges.x != 0 || cols as usize == initial[0])
                && (edges.y != 0 || rows as usize == initial[1])
                && (cols * rows) as usize >= count
        })
        .min_by_key(|&[cols, rows]| {
            cols.abs_diff(wanted_cols).pow(2) + rows.abs_diff(wanted_rows).pow(2)
        })
}

enum DragKind {
    Item {
        container: usize,
        index: usize,
        point: POINT,
        grab: [f32; 2],
        redraw: bool,
    },
    Move {
        anchor: [f32; 2],
    },
    Resize {
        container: usize,
        edges: ResizeEdges,
        dimensions: [usize; 2],
        step: f32,
        fixed: [i32; 2],
    },
}

enum DragOutcome {
    None,
    SavedBar,
    HideSynced { bar_id: String, target: String },
}

/// 将持久化配置与运行时动态桌面同步项合并为渲染视图配置，绝不修改磁盘持久化源。
fn merge_effective_config(
    persisted: &DockBarConfig,
    synced_items: &[DockItemConfig],
) -> DockBarConfig {
    let mut effective = persisted.clone();
    if !synced_items.is_empty()
        && let Some(first) = effective.containers.first_mut()
    {
        first.items.extend(synced_items.iter().cloned());
    }
    effective
}

struct Drag {
    kind: DragKind,
    origin: POINT,
    config: DockBarConfig,
    monitor: Monitor,
    active: bool,
}

#[path = "backdrop.rs"]
mod backdrop;

struct DockBar {
    // Drop registrations and subclass before destroying the HWND.
    reservation: appbar::Reservation,
    reserve_enabled: bool,
    _drop: DropRegistration,
    _subclass: Subclass,
    backdrop: Option<backdrop::Backdrop>,
    capture_excluded: bool,
    window: OverlayWindow,
    edge_hint: Option<EdgeHint>,
    config: DockBarConfig,
    synced_items: Vec<DockItemConfig>,
    monitor: Monitor,
    refresh_hz: u32,
    layout: DockLayout,
    plugin_widgets: Vec<PluginDockWidget>,
    bounds: RECT,
    promoted: bool,
    dodging: bool,
    applied_layer: Option<bool>,
    suspended: bool,
    edge_deadline: Option<EdgeDeadline>,
    edge_anchor: Option<i32>,
    drag: Option<Drag>,
    external_insertion: Option<Insertion>,
    pressed_widget: Option<(usize, usize)>,
    hover: Option<(usize, Option<usize>)>,
    pointer_over: bool,
    hover_pending: bool,
    hover_reset_point: Option<POINT>,
    reveal: SpringSolver,
    reveal_requested: bool,
    shown: bool,
    dirty: bool,
}

impl DockBar {
    fn new(host: HWND, config: &DockBarConfig, monitor: &Monitor, queue: DropQueue) -> Result<Self> {
        let layout = DockLayout::new(config, monitor_size_dips(monitor));
        let bounds = place_bar(config, monitor.work, layout.size(), monitor.dpi);
        let window_bounds = overlay_bounds(padded_bounds(bounds, monitor.dpi), monitor.area);
        let mut window = OverlayWindow::new_interactive_desktop(host, window_bounds)?;
        window.set_visible(false);
        let hwnd = window.hwnd();
        let subclass = Subclass::new(hwnd, host, queue.clone())?;
        let drop = DropRegistration::new(hwnd, host, queue, subclass.state.drop_regions.clone());
        Ok(Self {
            reservation: Default::default(),
            reserve_enabled: false,
            _drop: drop,
            _subclass: subclass,
            backdrop: None,
            capture_excluded: false,
            window,
            edge_hint: None,
            config: config.clone(),
            synced_items: Vec::new(),
            monitor: monitor.clone(),
            refresh_hz: monitor_refresh_hz(monitor.handle),
            layout,
            plugin_widgets: Vec::new(),
            bounds,
            promoted: false,
            dodging: false,
            applied_layer: None,
            suspended: false,
            edge_deadline: None,
            edge_anchor: None,
            drag: None,
            external_insertion: None,
            pressed_widget: None,
            hover: None,
            pointer_over: false,
            hover_pending: false,
            hover_reset_point: None,
            reveal: SpringSolver::new(0.0, edge_timing(config.auto_hide_speed).frequency, 0.002),
            reveal_requested: false,
            shown: false,
            dirty: true,
        })
    }

    fn reposition(&mut self) -> Result<()> {
        if self.drag.is_some() {
            return Ok(());
        }
        if !self.reserve_enabled {
            self.reservation.clear();
        }
        let monitor = self
            .monitor
            .current()
            .unwrap_or_else(|| self.monitor.clone());
        if monitor.dpi != self.monitor.dpi || monitor.work != self.monitor.work {
            self.layout.reflow(self.config.edge, monitor_size_dips(&monitor));
            self.dirty = true;
        }
        let size = self.size_for(&monitor);
        let bounds = place_bar(&self.config, monitor.work, size, monitor.dpi);
        self.refresh_hz = monitor_refresh_hz(monitor.handle);
        self.monitor = monitor;
        if bounds != self.bounds {
            self.bounds = bounds;
            self.dirty = true;
        }
        if self.reserve_enabled {
            self.reservation.sync(self.bounds, self.monitor.work, self.config.edge);
        }
        self.update_window_bounds()
    }

    fn wake_edge(&self) -> DockEdge {
        wake_edge(&self.config, self.bounds, self.monitor.work, self.monitor.dpi)
    }

    fn has_edge_sensor(&self) -> bool {
        matches!(
            self.config.hide_mode,
            DockHideMode::AutoHide | DockHideMode::AlwaysHide
        ) || (self.wake_edge() != DockEdge::Floating && self.config.hide_on_maximized)
    }

    fn sensor(&self) -> RECT {
        self.reveal_sensor(self.monitor.area)
    }

    fn reveal_sensors(&self) -> impl Iterator<Item = RECT> {
        let primary = self.sensor();
        let hint_trigger = (!self.promoted && self.has_edge_hint())
            .then(|| {
                Placement::for_dock_with_length(
                    self.wake_edge(),
                    self.bounds,
                    &self.monitor,
                    self.config.edge_hint_length,
                )
            })
            .flatten()
            .map(|hint| hint.trigger);
        // 仅使用物理屏幕边缘与提示条触发，避免工作区边缘（任务栏上沿/最大化窗口底边）误唤出 Dock。
        std::iter::once(primary).chain(hint_trigger)
    }

    fn has_edge_hint(&self) -> bool {
        self.config.edge_hint && self.wake_edge() != DockEdge::Floating
    }

    fn hint_placement(&self) -> Option<Placement> {
        if self.shown || self.suspended || !self.has_edge_hint() {
            return None;
        }
        Placement::for_dock_with_length(
            self.wake_edge(),
            self.bounds,
            &self.monitor,
            self.config.edge_hint_length,
        )
    }

    fn reveal_sensor(&self, edge_area: RECT) -> RECT {
        let strip = to_pixels(3.0, self.monitor.dpi).max(1);
        let rect = reveal_region(self.wake_edge(), self.bounds, edge_area, strip, self.promoted);
        intersection(rect, self.monitor.area).unwrap_or_default()
    }

    fn seam_sensors(&self, sensor: RECT) -> impl Iterator<Item = RECT> + '_ {
        let area = self.monitor.area;
        self.monitor.shared_seams.iter().filter_map(move |seam| {
            let mut segment = sensor;
            match (self.wake_edge(), seam.edge) {
                (DockEdge::Left, ScreenEdge::Left) if sensor.left == area.left => {
                    segment.top = segment.top.max(seam.span.start);
                    segment.bottom = segment.bottom.min(seam.span.end);
                }
                (DockEdge::Right, ScreenEdge::Right) if sensor.right == area.right => {
                    segment.top = segment.top.max(seam.span.start);
                    segment.bottom = segment.bottom.min(seam.span.end);
                }
                (DockEdge::Top, ScreenEdge::Top) if sensor.top == area.top => {
                    segment.left = segment.left.max(seam.span.start);
                    segment.right = segment.right.min(seam.span.end);
                }
                (DockEdge::Bottom, ScreenEdge::Bottom) if sensor.bottom == area.bottom => {
                    segment.left = segment.left.max(seam.span.start);
                    segment.right = segment.right.min(seam.span.end);
                }
                _ => return None,
            }
            (segment.left < segment.right && segment.top < segment.bottom).then_some(segment)
        })
    }

    fn update_target(
        &mut self,
        active: ForegroundWindow,
        cursor: Option<POINT>,
        island_owns_pointer: bool,
        cross_drag_active: bool,
        now: Instant,
    ) {
        if self.drag.is_some() || self._drop.hover().is_some() {
            self.edge_deadline = None;
            return;
        }
        if self.external_insertion.is_some() {
            self.edge_deadline = None;
            self.set_promoted(true);
            self.set_revealed(true);
            return;
        }
        let maximized = self.config.hide_on_maximized
            && active.maximized && active.monitor == Some(self.monitor.handle);
        let smart_dodge = self.config.hide_mode == DockHideMode::AutoHide;
        let always_hide = self.config.hide_mode == DockHideMode::AlwaysHide;
        let previously_hidden = self.dodging;
        self.dodging = smart_dodge && active.state != ForegroundState::Desktop && active
            .visible_bounds
            .and_then(|area| intersection(area, self.monitor.area))
            .is_some_and(|area| approaches_dock(self.bounds, area, self.monitor.dpi, previously_hidden));
        let hidden = always_hide
            || (active.state != ForegroundState::Desktop
                && (maximized || self.dodging));

        let may_reveal = self.has_edge_sensor()
            && hover_can_reveal(self.config.hide_mode, self.wake_edge(), maximized);
        if hidden && may_reveal {
            // 面板在指针下由常显转为避让时保留操作权。隐藏后仍必须从窄边缘唤醒。
            if self.reveal_requested && !self.promoted && !island_owns_pointer
                && cursor.is_some_and(|point| in_rect(self.bounds, point))
            {
                self.set_promoted(true);
                self.edge_deadline = None;
            }
            let hit = cursor.and_then(|point| {
                self.reveal_sensors()
                    .find(|&sensor| in_rect(sensor, point))
                    .map(|sensor| (sensor, point))
                    .or_else(|| {
                        (cross_drag_active && in_rect(self.bounds, point))
                            .then_some((self.bounds, point))
                    })
            });
            let wants_reveal = hit.is_some() && (self.promoted || !island_owns_pointer);
            let timing = edge_timing(self.config.auto_hide_speed);
            // 与系统任务栏同边时使用较长的交界驻留时间，减少划向任务栏切换窗口时的误唤出。
            let on_taskbar_edge =
                has_taskbar_on_edge(self.wake_edge(), self.monitor.area, self.monitor.work);
            let delay = if !wants_reveal {
                timing.hide
            } else if cross_drag_active {
                Duration::ZERO
            } else if on_taskbar_edge
                || hit.is_some_and(|(sensor, point)| {
                    self.seam_sensors(sensor).any(|segment| in_rect(segment, point))
                })
            {
                timing.seam
            } else {
                timing.reveal
            };
            // 在已有触边事件和到期检查时比较沿边位移，无需逐帧轮询鼠标。
            // 快速沿边掠过时重新驻留，垂直靠边、微小抖动与极速档不受影响。
            if wants_reveal && !self.promoted && !delay.is_zero() {
                let axis = cursor.and_then(|point| match self.wake_edge() {
                    DockEdge::Left | DockEdge::Right => Some(point.y),
                    DockEdge::Top | DockEdge::Bottom => Some(point.x),
                    DockEdge::Floating => None,
                });
                if self.edge_deadline.is_none_or(|pending| pending.delay != delay)
                    || self.edge_anchor.zip(axis).is_some_and(|(from, to)| {
                        from.abs_diff(to) > to_pixels(12.0, self.monitor.dpi) as u32
                    })
                {
                    self.edge_anchor = axis;
                    self.edge_deadline = None;
                }
            }
            if edge_transition_due(&mut self.edge_deadline, self.promoted, wants_reveal, delay, now) {
                self.set_promoted(wants_reveal);
            }
        } else {
            self.reset_edge_reveal();
        }
        self.set_revealed(!hidden || self.promoted);
    }

    fn reset_edge_reveal(&mut self) {
        self.edge_deadline = None;
        self.edge_anchor = None;
        self.dodging = false;
        self.set_promoted(false);
    }

    fn set_promoted(&mut self, promoted: bool) {
        self.dirty |= self.promoted != promoted;
        self.promoted = promoted;
    }

    fn contains_visible_point(&self, point: POINT) -> bool {
        self.shown && client_point(self.window.hwnd(), point).is_some_and(|point| {
            self._subclass.state.hit_regions.borrow().iter().any(|&bounds| in_rect(bounds, point))
        })
    }

    fn set_revealed(&mut self, show: bool) {
        self.reveal_requested = show;
        self.reveal.target(if show { 1.0 } else { 0.0 });
        if show && !self.shown {
            self.shown = true;
            self.dirty = true;
        } else if self.shown && !show && !self.reveal.is_active() && self.progress() <= 0.005 {
            self.finish_exit();
        }
    }

    fn show_at_layer(&mut self) -> Result<()> {
        // Keep the current layer while retracting so the exit animation remains visible.
        let topmost = if self.reveal_requested {
            self.promoted
        } else {
            self.applied_layer.unwrap_or(false)
        };
        if self.applied_layer != Some(topmost) {
            self.window.set_topmost(topmost)?;
            self.applied_layer = Some(topmost);
        }
        self.window.set_visible(true);
        Ok(())
    }

    fn finish_exit(&mut self) {
        self.pressed_widget = None;
        self.backdrop = None;
        self.window.set_visible(false);
        self._subclass.state.hit_regions.borrow_mut().clear();
        self._subclass.state.drop_regions.borrow_mut().clear();
        self.shown = false;
        self.reveal_requested = false;
        self.applied_layer = None;
        self.hover(None);
        self.layout.step(Duration::from_secs(2));
    }

    fn effective_config(&self) -> DockBarConfig {
        merge_effective_config(&self.config, &self.synced_items)
    }

    pub(super) fn has_desktop_sync(&self) -> bool {
        self.config
            .desktop_sync
            .as_ref()
            .is_some_and(|sync| sync.enabled)
    }

    pub(super) fn synced_item_target(&self, container: usize, index: usize) -> Option<&str> {
        if container != 0 {
            return None;
        }
        let pinned_len = self.config.containers.first().map_or(0, |c| c.items.len());
        let rel = index.checked_sub(pinned_len)?;
        match self.synced_items.get(rel) {
            Some(DockItemConfig::App { target, .. }) => Some(target.as_str()),
            _ => None,
        }
    }

    fn is_synced_slot(&self, container: usize, index: usize) -> bool {
        container == 0
            && index >= self.config.containers.first().map_or(0, |c| c.items.len())
    }

    fn dragged_item_target(&self) -> Option<String> {
        let drag = self.drag.as_ref().filter(|d| d.active)?;
        let DragKind::Item {
            container, index, ..
        } = drag.kind
        else {
            return None;
        };
        if let Some(target) = self.synced_item_target(container, index) {
            return Some(target.to_owned());
        }
        match self.config.containers.get(container)?.items.get(index)? {
            DockItemConfig::App { target, .. } => Some(target.clone()),
            _ => None,
        }
    }

    fn can_accept_external_target(&self, container: usize, target: &str) -> bool {
        if self.config.locked || self.suspended || !self.shown {
            return false;
        }
        let Some(group) = self.config.containers.get(container) else {
            return false;
        };
        !group.items.iter().any(|entry| {
            matches!(entry, DockItemConfig::App { target: existing, .. } if existing.eq_ignore_ascii_case(target))
        })
    }

    fn apply_items_update(&mut self, updated: DockBarConfig) -> Result<()> {
        let (old_origin, old_scale) = self.layout_transform();
        let effective = merge_effective_config(&updated, &self.synced_items);
        let starts = self
            .layout
            .replace_items(&effective, monitor_size_dips(&self.monitor), None);
        self.hover(None);
        self.dirty = true;
        self.config = updated;
        self.reposition()?;
        let (new_origin, new_scale) = self.layout_transform();
        for mut pose in starts {
            for axis in 0..2 {
                pose.center[axis] = (old_origin[axis] + pose.center[axis] * old_scale
                    - new_origin[axis])
                    / new_scale;
            }
            self.layout.slide_from(pose);
        }
        Ok(())
    }

    fn apply_synced_items(&mut self, items: Vec<DockItemConfig>) -> Result<bool> {
        if self.synced_items == items {
            return Ok(false);
        }
        self.synced_items = items;
        let effective = self.effective_config();
        let (old_origin, old_scale) = self.layout_transform();
        let starts = self
            .layout
            .replace_items(&effective, monitor_size_dips(&self.monitor), None);
        self.hover(None);
        self.dirty = true;
        self.reposition()?;
        let (new_origin, new_scale) = self.layout_transform();
        for mut pose in starts {
            for axis in 0..2 {
                pose.center[axis] = (old_origin[axis] + pose.center[axis] * old_scale
                    - new_origin[axis])
                    / new_scale;
            }
            self.layout.slide_from(pose);
        }
        Ok(true)
    }

    fn rebuild(&mut self) {
        self.pressed_widget = None;
        self.layout = DockLayout::new(&self.effective_config(), monitor_size_dips(&self.monitor));
        self.hover = None;
        self.dirty = true;
    }

    fn save_items(
        &mut self,
        path: &Path,
        updated: DockBarConfig,
        drag: Option<ItemPosition>,
    ) -> Result<bool> {
        if updated == self.config || !persist_bar(path, &updated) {
            if let Some(drag) = drag {
                self.layout.slide_from(drag);
            }
            return Ok(false);
        }
        let (old_origin, old_scale) = self.layout_transform();
        let effective = merge_effective_config(&updated, &self.synced_items);
        let starts = self
            .layout
            .replace_items(&effective, monitor_size_dips(&self.monitor), drag);
        self.hover(None);
        self.dirty = true;
        self.config = updated;
        self.reposition()?;
        let (new_origin, new_scale) = self.layout_transform();
        for mut pose in starts {
            for axis in 0..2 {
                pose.center[axis] = (old_origin[axis] + pose.center[axis] * old_scale
                    - new_origin[axis])
                    / new_scale;
            }
            self.layout.slide_from(pose);
        }
        Ok(true)
    }

    fn insertion_at(&self, screen: POINT) -> Option<Insertion> {
        if !self.shown || self.suspended {
            return None;
        }
        let point = client_point(self.window.hwnd(), screen)?;
        let (x, y) = self.local_point(point);
        self.layout.insertion(x, y)
    }

    fn update_cursor(&self, point: Option<(f32, f32)>) {
        let point = point.filter(|_| !self.config.locked);
        let edges = self
            .drag
            .as_ref()
            .and_then(|drag| match drag.kind {
                DragKind::Resize { edges, .. } => Some(edges),
                DragKind::Move { .. } | DragKind::Item { .. } => None,
            })
            .or_else(|| {
                point.and_then(|(x, y)| self.layout.resize_edge(x, y).map(|(_, edges)| edges))
            });
        let id = match edges {
            Some(ResizeEdges { x: 0, .. }) => IDC_SIZENS,
            Some(ResizeEdges { y: 0, .. }) => IDC_SIZEWE,
            Some(ResizeEdges { x, y }) if x == y => IDC_SIZENWSE,
            Some(_) => IDC_SIZENESW,
            None => IDC_ARROW,
        };
        if let Ok(cursor) = unsafe { LoadCursorW(None, id) } {
            unsafe { SetCursor(cursor) };
        }
    }

    // 捕获丢失或按下落在穿透间隙时，单独的松手消息不能触发组件。
    fn take_widget_click(&mut self, hit: Option<(usize, Option<usize>)>) -> bool {
        self.pressed_widget
            .take()
            .is_some_and(|(group, index)| hit == Some((group, Some(index))))
    }

    fn begin_drag(&mut self, origin: POINT, client: POINT, alt: bool) {
        self.pressed_widget = None;
        if self.reveal.is_active() {
            return;
        }
        let (x, y) = self.local_point(client);
        let resize = (!alt && !self.config.locked).then(|| self.layout.resize_edge(x, y)).flatten();
        let kind = resize.map(|(container, edges)| {
            self.hover(None);
            self.layout.step(Duration::from_secs(2));
            let target = &self.layout.containers[container];
            let b = target.bounds;
            let dpi = self.window.dpi();
            DragKind::Resize {
                container,
                edges,
                dimensions: target.dimensions(self.config.edge),
                step: self.layout.slot_step(container) * dpi as f32 / 96.0,
                fixed: [
                    self.bounds.left + to_pixels(if edges.x < 0 { b.right } else { b.left }, dpi),
                    self.bounds.top + to_pixels(if edges.y < 0 { b.bottom } else { b.top }, dpi),
                ],
            }
        });
        let hit = self.layout.hit(x, y);
        let item = if !alt
            && kind.is_none()
            && let Some((container, Some(index))) = hit
        {
            if matches!(
                self.layout.containers[container].items[index].config,
                DockItemConfig::Widget { .. }
            ) {
                self.pressed_widget = Some((container, index));
                return;
            }
            let [cx, cy] = self.layout.item_center(container, index);
            Some(DragKind::Item {
                container,
                index,
                point: origin,
                grab: [cx - x, cy - y],
                redraw: false,
            })
        } else {
            None
        };
        let kind = kind.or(item).or_else(|| {
            (alt || hit.is_some_and(|(_, item)| item.is_none())).then(|| {
                let width = (self.bounds.right - self.bounds.left).max(1);
                let height = (self.bounds.bottom - self.bounds.top).max(1);
                DragKind::Move {
                    anchor: [
                        (origin.x - self.bounds.left) as f32 / width as f32,
                        (origin.y - self.bounds.top) as f32 / height as f32,
                    ],
                }
            })
        });
        if let Some(kind) = kind {
            let is_item = matches!(kind, DragKind::Item { .. });
            // 离线屏幕暂借主屏时不能把临时坐标写回原显示器。
            let borrowed = self.config.monitor_device_id.as_ref().is_some_and(|id| {
                !self.monitor.physical_displays.iter().any(|d| d.id.eq_ignore_ascii_case(id))
            });
            if !is_item && (self.config.locked || borrowed) { return; }
            self.drag = Some(Drag {
                kind,
                origin,
                config: self.config.clone(),
                monitor: self.monitor.clone(),
                active: false,
            });
            if !is_item {
                self.hover(None);
                self.layout.step(Duration::from_secs(2));
                self.dirty = true;
            }
        }
    }

    fn drag_to(&mut self, screen: POINT, displays: &[Monitor]) -> Result<()> {
        let Some(drag) = &mut self.drag else {
            return Ok(());
        };
        if self.config.locked {
            return Ok(());
        }
        let dx = screen.x - drag.origin.x;
        let dy = screen.y - drag.origin.y;
        if let DragKind::Item { point, redraw, .. } = &mut drag.kind {
            if !drag.active
                && (dx as f32).hypot(dy as f32)
                    < to_pixels(ITEM_DRAG_THRESHOLD, self.window.dpi()) as f32
            {
                return Ok(());
            }
            let started = !drag.active;
            drag.active = true;
            *redraw |= !started && *point != screen;
            *point = screen;
            if started {
                self.hover(None);
                self.dirty = true;
            }
            return Ok(());
        }
        let size;
        let area;
        let (left, top) = match drag.kind {
            DragKind::Item { .. } => unreachable!(),
            DragKind::Move { anchor } => {
                if !drag.active && (dx as f32).hypot(dy as f32) <= 4.0 {
                    return Ok(());
                }
                let handle = unsafe { MonitorFromPoint(screen, MONITOR_DEFAULTTONEAREST) };
                let monitor = if handle == self.monitor.handle {
                    self.monitor.clone()
                } else {
                    displays.iter().find(|monitor| monitor.handle == handle)
                        .and_then(Monitor::current)
                        .unwrap_or_else(|| self.monitor.clone())
                };
                if monitor.handle != self.monitor.handle {
                    // 换屏时不能把旧屏预留的物理坐标套用到新屏。
                    self.reservation.clear();
                }
                let stay_docked = drag.config.edge != DockEdge::Floating
                    && drag.monitor.handle == monitor.handle
                    && {
                        let detach = to_pixels(EDGE_DETACH_DISTANCE, monitor.dpi);
                        match drag.config.edge {
                            DockEdge::Left => screen.x - monitor.work.left <= detach,
                            DockEdge::Right => monitor.work.right - screen.x <= detach,
                            DockEdge::Top => screen.y - monitor.work.top <= detach,
                            DockEdge::Bottom => monitor.work.bottom - screen.y <= detach,
                            DockEdge::Floating => false,
                        }
                    };
                let target_edge = if stay_docked {
                    drag.config.edge
                } else {
                    DockEdge::Floating
                };
                let rebuild = !drag.active
                    || self.config.edge != target_edge
                    || self.monitor.dpi != monitor.dpi
                    || self.monitor.work != monitor.work;
                self.config.edge = target_edge;
                self.config.monitor = if drag.monitor.handle == monitor.handle {
                    drag.config.monitor.clone()
                } else {
                    monitor.name.clone()
                };
                self.config.monitor_device_id = if drag.monitor.handle == monitor.handle {
                    drag.config.monitor_device_id.clone()
                } else if let [display] = monitor.physical_displays.as_slice() {
                    Some(display.id.clone())
                } else {
                    None
                };
                self.monitor = monitor;
                area = self.monitor.work;
                if rebuild {
                    self.layout
                        .reflow(self.config.edge, monitor_size_dips(&self.monitor));
                }
                size = self
                    .layout
                    .size()
                    .map(|dips| to_pixels(dips, self.monitor.dpi).max(1));
                let gap = to_pixels(self.config.offset, self.monitor.dpi);
                let free_left = screen.x - (anchor[0] * size[0] as f32).round() as i32;
                let free_top = screen.y - (anchor[1] * size[1] as f32).round() as i32;
                match self.config.edge {
                    DockEdge::Left => (area.left + gap, free_top),
                    DockEdge::Right => (area.right - size[0] - gap, free_top),
                    DockEdge::Top => (free_left, area.top + gap),
                    DockEdge::Bottom => (free_left, area.bottom - size[1] - gap),
                    DockEdge::Floating => (free_left, free_top),
                }
            }
            DragKind::Resize {
                container,
                edges,
                dimensions,
                step,
                fixed,
            } => {
                let initial = &drag.config.containers[container];
                let steps = [
                    (edges.x as f32 * dx as f32 / step).round() as i32,
                    (edges.y as f32 * dy as f32 / step).round() as i32,
                ];
                let (columns, rows) = if steps == [0, 0] {
                    (initial.columns, initial.rows)
                } else {
                    let Some([cols, rows]) =
                        resize_dimensions(dimensions, steps, edges, initial.items.len())
                    else {
                        return Ok(());
                    };
                    if [cols as usize, rows as usize] == dimensions {
                        (initial.columns, initial.rows)
                    } else {
                        (Some(cols), rows)
                    }
                };
                let style = &mut self.config.containers[container];
                if (style.columns, style.rows) == (columns, rows) {
                    return Ok(());
                }
                (style.columns, style.rows) = (columns, rows);
                let style = &mut self.layout.containers[container].style;
                (style.columns, style.rows) = (columns, rows);
                area = self.monitor.work;
                self.layout
                    .reflow(self.config.edge, monitor_size_dips(&self.monitor));
                size = self
                    .layout
                    .size()
                    .map(|dips| to_pixels(dips, self.monitor.dpi).max(1));
                let b = self.layout.containers[container].bounds;
                (
                    fixed[0]
                        - to_pixels(if edges.x < 0 { b.right } else { b.left }, self.monitor.dpi),
                    fixed[1]
                        - to_pixels(if edges.y < 0 { b.bottom } else { b.top }, self.monitor.dpi),
                )
            }
        };
        self.drag.as_mut().unwrap().active = true;
        self.bounds = clamped_bounds(area, size, left, top);
        self.dirty = true;
        self.update_window_bounds()
    }

    fn finish_drag(&mut self, path: &Path, screen: POINT, over_other_bar: bool) -> Result<DragOutcome> {
        let Some(drag) = self.drag.take() else {
            return Ok(DragOutcome::None);
        };
        self.dirty = true;
        if !drag.active {
            return Ok(DragOutcome::None);
        }
        if let DragKind::Item {
            container,
            index,
            grab,
            ..
        } = drag.kind
        {
            if self.is_synced_slot(container, index) {
                let preview = self.drag_preview((container, index), screen, grab, true);
                let outside = !over_other_bar
                    && self.insertion_at(screen).is_none()
                    && !in_rect(
                        padded_bounds_by(
                            self.bounds,
                            to_pixels(ITEM_REMOVE_DISTANCE, self.window.dpi()),
                        ),
                        screen,
                    );
                if outside
                    && let Some(target) = self.synced_item_target(container, index).map(str::to_owned)
                {
                    return Ok(DragOutcome::HideSynced {
                        bar_id: self.config.id.clone(),
                        target,
                    });
                }
                if let Some(pose) = preview {
                    self.layout.slide_from(pose);
                }
                return Ok(DragOutcome::None);
            }
            let mut updated = self.config.clone();
            let mut removed = false;
            if let Some(slot) = self.insertion_at(screen) {
                let clamped = slot.index.min(updated.containers[slot.container].items.len());
                move_item(&mut updated, container, index, slot.container, clamped);
            } else if !over_other_bar
                && !in_rect(
                    padded_bounds_by(
                        self.bounds,
                        to_pixels(ITEM_REMOVE_DISTANCE, self.window.dpi()),
                    ),
                    screen,
                )
            {
                updated.containers[container].items.remove(index);
                removed = true;
            }
            let drag = self.drag_preview((container, index), screen, grab, true);
            let saved = self.save_items(path, updated, drag)?;
            if saved && removed {
                crate::sounds::removed();
            }
            return Ok(if saved {
                DragOutcome::SavedBar
            } else {
                DragOutcome::None
            });
        }
        let moved = matches!(drag.kind, DragKind::Move { .. });
        if moved && drag.config.monitor_device_id.is_some() && self.config.monitor_device_id.is_none() {
            self.restore_drag(drag)?;
            return Ok(DragOutcome::None);
        }
        if !moved && self.config == drag.config {
            self.reposition()?;
            return Ok(DragOutcome::None);
        }
        if self.config.edge == DockEdge::Floating {
            // 计算悬浮坐标前释放原预留，否则会把旧的工作区偏移写入配置。
            self.reservation.clear();
            if moved {
                self.monitor = self
                    .monitor
                    .current()
                    .unwrap_or_else(|| self.monitor.clone());
            }
            self.config.position =
                Some(floating_position(self.bounds, self.monitor.work, self.monitor.dpi));
        } else if moved {
            self.config.edge_align = edge_alignment(self.config.edge, self.bounds, self.monitor.work);
        }
        if self.config == drag.config {
            self.reposition()?;
            return Ok(DragOutcome::None);
        }
        if !persist_bar(path, &self.config) {
            self.restore_drag(drag)?;
            return Ok(DragOutcome::None);
        }
        self.reposition()?;
        Ok(DragOutcome::SavedBar)
    }

    fn cancel_drag(&mut self) -> Result<()> {
        self.pressed_widget = None;
        if let Some(drag) = self.drag.take() {
            if let DragKind::Item {
                container,
                index,
                point,
                grab,
                ..
            } = drag.kind
            {
                if drag.active
                    && let Some(pose) = self.drag_preview((container, index), point, grab, true)
                {
                    self.layout.slide_from(pose);
                }
                self.dirty = true;
                return Ok(());
            }
            self.restore_drag(drag)?;
        }
        Ok(())
    }

    fn restore_drag(&mut self, drag: Drag) -> Result<()> {
        self.config = drag.config;
        self.monitor = drag.monitor;
        self.rebuild();
        self.reposition()
    }

    fn hover(&mut self, cursor: Option<(f32, f32)>) {
        let cursor=cursor.filter(|_| !lumi_core::desktop_layout::editing());
        self.pointer_over = cursor.is_some();
        self.hover_pending = false;
        let hover = cursor.and_then(|(x, y)| self.layout.hit(x, y));
        self.layout.track(cursor.filter(|_| hover.is_some()));
        self.layout.focus_item(hover.and_then(|(container, index)| Some((container, index?))));
        self.dirty |= self.hover != hover;
        self.hover = hover;
    }

    fn animate_launch(&mut self, screen: POINT, container: usize, index: usize) {
        self.hover_reset_point = Some(screen);
        self.hover(None);
        self.layout.bounce_item(container, index);
        self.dirty = true;
    }

    fn animating(&self) -> bool {
        let drag_moved = self.drag.as_ref().is_some_and(|drag| {
            matches!(drag.kind, DragKind::Item { redraw: true, .. })
        });
        self.reveal.is_active()
            || (self.shown && (self.hover_pending || self.layout.active() || drag_moved))
    }

    fn step(&mut self, dt: Duration) {
        if self.animating() {
            if let Some(Drag {
                kind: DragKind::Item { redraw, .. },
                ..
            }) = &mut self.drag
            {
                *redraw = false;
            }
            self.reveal.advance(dt);
            self.layout.step(dt);
            if !self.reveal.is_active() && self.progress() <= 0.005 {
                self.finish_exit();
            } else {
                self.dirty = true;
            }
        }
    }

    fn progress(&self) -> f32 {
        self.reveal.position().clamp(0.0, 1.0)
    }

    fn plugin_geometry(&self, monitor: &Monitor) -> (usize, f32, usize) {
        let axis = if is_vertical(self.config.edge) { 1 } else { 0 };
        let base = self.layout.size();
        let max = monitor_size_dips(monitor);
        let stride = if axis == 0 { 128.0 } else { 42.0 };
        let count = ((max[axis] - base[axis]).max(0.0) / stride).floor() as usize;
        (axis, stride, count.min(self.plugin_widgets.len()))
    }

    fn size_for(&self, monitor: &Monitor) -> [f32; 2] {
        let mut size = self.layout.size();
        let (axis, stride, count) = self.plugin_geometry(monitor);
        size[axis] += stride * count as f32;
        size
    }

    fn plugin_draw_geometry(&self) -> PluginDrawGeometry {
        let (axis, stride, count) = self.plugin_geometry(&self.monitor);
        PluginDrawGeometry {
            axis,
            stride,
            count,
            size: self.layout.size(),
        }
    }

    fn draw_plugin_widgets(
        canvas: &Canvas,
        widgets: &[PluginDockWidget],
        geometry: &PluginDrawGeometry,
        light: bool,
        alpha: f32,
    ) -> Result<()> {
        let PluginDrawGeometry {
            axis,
            stride,
            count,
            size: [width, height],
        } = *geometry;
        let fill = if light { 0.94 } else { 0.14 };
        let ink = if light { 0.13 } else { 0.95 };
        for (index, widget) in widgets.iter().take(count).enumerate() {
            let offset = index as f32 * stride + 4.0;
            let (x, y, right, bottom) = if axis == 0 {
                (width + offset, 3.0, width + offset + stride - 8.0, height - 3.0)
            } else {
                (3.0, height + offset, width - 3.0, height + offset + stride - 8.0)
            };
            let rect = |left, top, right, bottom| D2D_RECT_F { left, top, right, bottom };
            let rounded = |rect, radius| D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius };
            let gray = |value| D2D1_COLOR_F { r: value, g: value, b: value, a: alpha };
            let accent = widget.accent_rgb.map_or(D2D1_COLOR_F { r: 0.34, g: 0.61, b: 0.90, a: alpha }, |[r, g, b]| D2D1_COLOR_F {
                r: f32::from(r) / 255.0, g: f32::from(g) / 255.0, b: f32::from(b) / 255.0, a: alpha,
            });
            canvas.solid_round_rect(rounded(rect(x, y, right, bottom), 9.0), gray(fill))?;
            let middle = (y + bottom) / 2.0;
            canvas.label(&widget.title, rect(x + 4.0, y + 2.0, right - 4.0, middle + 1.0), 10.0, gray(ink))?;
            canvas.label_regular(&widget.subtitle, rect(x + 4.0, middle, right - 4.0, bottom - 4.0), 9.0, gray(ink))?;
            if let Some(progress) = widget.progress.filter(|&progress| progress > 0.0) {
                let start = x + 6.0;
                let end = start + (right - 6.0 - start) * progress;
                canvas.solid_round_rect(rounded(rect(start, bottom - 4.0, end, bottom - 2.0), 1.0), accent)?;
            }
        }
        Ok(())
    }

    /// 只扩展透明绘图表面。使用固定宽度，避免移过每个图标时重建交换链。
    fn render_bounds(&self, mut desired: RECT) -> RECT {
        if self.config.show_hover_name {
            let space = to_pixels(crate::container::NAME_SPACE, self.monitor.dpi);
            let extra = space - to_pixels(SHADOW_PAD, self.monitor.dpi);
            let v_extra = (to_pixels(crate::container::NAME_VERTICAL_SPACE, self.monitor.dpi)
                - to_pixels(SHADOW_PAD, self.monitor.dpi))
            .max(0);
            match self.config.edge {
                DockEdge::Left => desired.right += extra,
                DockEdge::Right => desired.left -= extra,
                DockEdge::Top => {
                    desired.bottom += v_extra;
                    let missing = (space - (desired.right - desired.left)).max(0);
                    desired.left -= missing / 2;
                    desired.right += missing - missing / 2;
                }
                DockEdge::Bottom => {
                    desired.top -= v_extra;
                    let missing = (space - (desired.right - desired.left)).max(0);
                    desired.left -= missing / 2;
                    desired.right += missing - missing / 2;
                }
                DockEdge::Floating => {
                    desired.top -= v_extra;
                    desired.bottom += v_extra;
                    let missing = (space - (desired.right - desired.left)).max(0);
                    desired.left -= missing / 2;
                    desired.right += missing - missing / 2;
                }
            }
        }
        overlay_bounds(desired, self.monitor.area)
    }

    fn update_window_bounds(&mut self) -> Result<()> {
        let desired = self.animation_bounds();
        self.window.set_bounds(self.render_bounds(desired))
    }

    fn animation_bounds(&self) -> RECT {
        let [x, y] = reveal_offset(self.wake_edge(), self.size_for(&self.monitor), self.progress())
            .map(|dips| to_pixels(dips, self.monitor.dpi));
        let mut bounds = padded_bounds(self.bounds, self.monitor.dpi);
        bounds.left += x;
        bounds.right += x;
        bounds.top += y;
        bounds.bottom += y;
        bounds
    }

    fn frame(&self) -> RevealFrame {
        let [width, height] = self.size_for(&self.monitor);
        let progress = self.progress();
        let scale = 0.94 + 0.06 * progress;
        let desired = self.animation_bounds();
        let actual = self.render_bounds(desired);
        let dip = 96.0 / self.window.dpi() as f32;
        let pad = to_pixels(SHADOW_PAD, self.monitor.dpi);
        RevealFrame {
            scale,
            origin: [
                ((desired.left - actual.left) + pad) as f32 * dip + width * (1.0 - scale) / 2.0,
                ((desired.top - actual.top) + pad) as f32 * dip + height * (1.0 - scale) / 2.0,
            ],
            alpha: progress.powf(0.85),
            client: RECT {
                left: 0,
                top: 0,
                right: actual.right - actual.left,
                bottom: actual.bottom - actual.top,
            },
        }
    }

    fn local_point(&self, point: POINT) -> (f32, f32) {
        let dip = 96.0 / self.window.dpi() as f32;
        let frame = self.frame();
        (
            (point.x as f32 * dip - frame.origin[0]) / frame.scale,
            (point.y as f32 * dip - frame.origin[1]) / frame.scale,
        )
    }

    fn layout_transform(&self) -> ([f32; 2], f32) {
        let frame = self.frame();
        let window = self.render_bounds(self.animation_bounds());
        let pixels_per_dip = self.window.dpi() as f32 / 96.0;
        (
            [
                window.left as f32 + frame.origin[0] * pixels_per_dip,
                window.top as f32 + frame.origin[1] * pixels_per_dip,
            ],
            frame.scale * pixels_per_dip,
        )
    }

    fn drag_preview(
        &self,
        item: (usize, usize),
        screen: POINT,
        grab: [f32; 2],
        clamp: bool,
    ) -> Option<ItemPosition> {
        let mut point = client_point(self.window.hwnd(), screen)?;
        if clamp {
            let client = self.frame().client;
            point.x = point.x.clamp(client.left, client.right);
            point.y = point.y.clamp(client.top, client.bottom);
        }
        let (x, y) = self.local_point(point);
        Some(ItemPosition {
            item,
            center: [x + grab[0], y + grab[1]],
        })
    }

    fn hover_name_target(&self) -> Option<(usize, usize)> {
        if !self.config.show_hover_name
            || !self.reveal_requested
            || self.reveal.is_active()
            || self.drag.is_some()
            || self._drop.hover().is_some()
        {
            return None;
        }
        let (group, index) = self.hover?;
        Some((group, index?))
    }

    fn update_hit_regions(&self, frame: &RevealFrame, dpi: u32) {
        let state = &self._subclass.state;
        let mut drops = state.drop_regions.borrow_mut();
        let mut hits = state.hit_regions.borrow_mut();
        drops.clear();
        hits.clear();
        if frame.alpha <= 0.005 {
            return;
        }
        drops.extend(
            self.layout
                .containers
                .iter()
                .filter_map(|c| frame.hit_rect(c.bounds, dpi)),
        );
        if self.config.click_through_gaps {
            self.layout.pointer_rects(self.config.locked, |rect| {
                hits.extend(frame.hit_rect(rect, dpi));
            });
        } else {
            hits.extend_from_slice(&drops);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &mut self,
        device: &Device,
        light: bool,
        real_backdrop_blur: bool,
        glass_refraction: bool,
        glass_blur_strength: u32,
        unified_material: &str,
        hide_drag_preview: bool,
        icons: &mut Option<Icons>,
        windows: &[RunningWindow],
        widgets: &Widgets,
    ) -> Result<()> {
        self.update_window_bounds()?;
        let frame = self.frame();
        let plugin_geometry = self.plugin_draw_geometry();
        let dpi = self.window.dpi();
        self.update_hit_regions(&frame, dpi);
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let dip_factor = 96.0 / dpi.max(1) as f32;
        let mut win_rect = RECT::default();
        let dock_wallpaper = if !live_wallpaper && unsafe { GetWindowRect(self.window.hwnd(), &mut win_rect).is_ok() } {
            let monitor_size = [
                ((self.monitor.area.right - self.monitor.area.left) as f32 * dip_factor).max(1.0),
                ((self.monitor.area.bottom - self.monitor.area.top) as f32 * dip_factor).max(1.0),
            ];
            let win_origin = [
                (win_rect.left - self.monitor.area.left) as f32 * dip_factor,
                (win_rect.top - self.monitor.area.top) as f32 * dip_factor,
            ];
            Some(lumi_render::wallpaper::WallpaperViewport {
                monitor_size,
                card_origin: [win_origin[0] + frame.origin[0], win_origin[1] + frame.origin[1]],
                card_scale: frame.scale.max(0.05),
            })
        } else {
            None
        };
        let layout = &self.layout;
        let resizing = self.drag.as_ref().and_then(|drag| match drag.kind {
            DragKind::Resize { container, .. } => Some(container),
            DragKind::Move { .. } | DragKind::Item { .. } => None,
        });
        let insertion = self
            .drag
            .as_ref()
            .and_then(|drag| match drag.kind {
                DragKind::Item { point, .. } if drag.active => Some(point),
                _ => None,
            })
            .or_else(|| self._drop.hover())
            .and_then(|point| self.insertion_at(point))
            .or(self.external_insertion);
        let dragging = self.drag.as_ref().and_then(|drag| match drag.kind {
            DragKind::Item {
                container,
                index,
                point,
                grab,
                ..
            } if drag.active => self.drag_preview((container, index), point, grab, false),
            _ => None,
        });
        let hover = self.hover;
        let name_target = self.hover_name_target();
        let plugin_widgets = &self.plugin_widgets;
        self.window.draw(device, move |canvas, width, height| {
            canvas.with_translation(frame.origin[0], frame.origin[1], || {
                canvas.with_jelly_transform(0.0, 0.0, frame.scale, frame.scale, 0.0, 0.0, || {
                    layout.draw(
                        canvas,
                        &mut DrawData {
                            light,
                            real_backdrop_blur,
                            glass_refraction,
                            unified_material,
                            glass_intensity: glass_blur_strength,
                            wallpaper: dock_wallpaper,
                            reveal_alpha: frame.alpha,
                            resizing,
                            hover,
                            dragging,
                            hide_drag_preview,
                            icons,
                            windows,
                            widgets,
                        },
                    )?;
                    if let Some(insertion) = insertion {
                        layout.draw_insertion(canvas, insertion, frame.alpha)?;
                    }
                    Self::draw_plugin_widgets(
                        canvas,
                        plugin_widgets,
                        &plugin_geometry,
                        light,
                        frame.alpha,
                    )?;
                    if let Some(target) = name_target {
                        let [x, y] = frame.origin;
                        let view = crate::container::rect(-x, -y, width - x, height - y);
                        layout.draw_hover_name(canvas, target, view)?;
                    }
                    Ok(())
                })
            })
        })?;
        // 只公布容器边界，排除悬停提示和阴影预留区。
        lumi_core::desktop_layout::publish(self.window.hwnd(),self.bounds);
        self.show_at_layer()?;
        let active = if real_backdrop_blur && frame.alpha > 0.0 {
            backdrop::sync(self, &frame, light, glass_blur_strength, unified_material)
                .unwrap_or_else(|error| {
                    eprintln!("Dock backdrop unavailable: {error}");
                    false
                })
        } else {
            false
        };
        if !active {
            self.backdrop = None;
        }
        self.dirty = false;
        Ok(())
    }
}

#[derive(Clone, Copy)]
struct PluginDrawGeometry {
    axis: usize,
    stride: f32,
    count: usize,
    size: [f32; 2],
}

struct RevealFrame {
    scale: f32,
    origin: [f32; 2],
    alpha: f32,
    client: RECT,
}

impl RevealFrame {
    fn hit_rect(
        &self,
        bounds: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F,
        dpi: u32,
    ) -> Option<RECT> {
        let x = |value| to_pixels(self.origin[0] + value * self.scale, dpi);
        let y = |value| to_pixels(self.origin[1] + value * self.scale, dpi);
        intersection(RECT {
            left: x(bounds.left),
            top: y(bounds.top),
            right: x(bounds.right),
            bottom: y(bounds.bottom),
        }, self.client)
    }
}

fn padded_bounds(bounds: RECT, dpi: u32) -> RECT {
    padded_bounds_by(bounds, to_pixels(SHADOW_PAD, dpi))
}

fn padded_bounds_by(mut bounds: RECT, pad: i32) -> RECT {
    bounds.left -= pad;
    bounds.right += pad;
    bounds.top -= pad;
    bounds.bottom += pad;
    bounds
}

fn overlay_bounds(desired: RECT, area: RECT) -> RECT {
    // Keep the HWND on its monitor during a reveal. Shift the content inside it
    // instead of letting the window cross a seam and pick up the adjacent DPI.
    let width = (desired.right - desired.left).min(area.right - area.left).max(1);
    let height = (desired.bottom - desired.top).min(area.bottom - area.top).max(1);
    clamped_bounds(area, [width, height], desired.left, desired.top)
}

fn reveal_offset(edge: DockEdge, [width, height]: [f32; 2], progress: f32) -> [f32; 2] {
    let hidden = 1.0 - progress;
    match edge {
        DockEdge::Top => [0.0, -height * hidden],
        DockEdge::Left => [-width * hidden, 0.0],
        DockEdge::Right => [width * hidden, 0.0],
        DockEdge::Bottom => [0.0, height * hidden],
        DockEdge::Floating => [0.0, 16.0 * hidden],
    }
}

fn in_rect(rect: RECT, point: POINT) -> bool {
    (rect.left..rect.right).contains(&point.x) && (rect.top..rect.bottom).contains(&point.y)
}

// 仅推导悬浮面板收起和唤醒的方向，不改写位置或重排网格。
// 角落等距时横向面板优先上下边，纵向面板优先左右边。
fn wake_edge(config: &DockBarConfig, bounds: RECT, work: RECT, dpi: u32) -> DockEdge {
    if config.edge != DockEdge::Floating || config.hide_mode == DockHideMode::AlwaysVisible {
        return config.edge;
    }
    nearest_edge(bounds, work, to_pixels(12.0, dpi))
}

fn nearest_edge(bounds: RECT, work: RECT, limit: i32) -> DockEdge {
    let horizontal = bounds.right - bounds.left >= bounds.bottom - bounds.top;
    [
        (bounds.top - work.top, !horizontal, DockEdge::Top),
        (work.bottom - bounds.bottom, !horizontal, DockEdge::Bottom),
        (bounds.left - work.left, horizontal, DockEdge::Left),
        (work.right - bounds.right, horizontal, DockEdge::Right),
    ]
    .into_iter()
    .filter(|(gap, _, _)| (0..=limit).contains(gap))
    .min_by_key(|&(gap, secondary, _)| (gap, secondary))
    .map_or(DockEdge::Floating, |(_, _, edge)| edge)
}

fn has_taskbar_on_edge(edge: DockEdge, area: RECT, work: RECT) -> bool {
    match edge {
        DockEdge::Bottom => work.bottom < area.bottom,
        DockEdge::Top => work.top > area.top,
        DockEdge::Left => work.left > area.left,
        DockEdge::Right => work.right < area.right,
        DockEdge::Floating => false,
    }
}

fn hover_can_reveal(mode: DockHideMode, edge: DockEdge, maximized: bool) -> bool {
    mode == DockHideMode::AlwaysHide || edge != DockEdge::Floating || !maximized
}

fn reveal_region(edge: DockEdge, mut bounds: RECT, area: RECT, strip: i32, promoted: bool) -> RECT {
    match edge {
        DockEdge::Bottom => {
            bounds.bottom = area.bottom;
            if !promoted {
                bounds.top = area.bottom - strip;
            }
        }
        DockEdge::Top => {
            bounds.top = area.top;
            if !promoted {
                bounds.bottom = area.top + strip;
            }
        }
        DockEdge::Left => {
            bounds.left = area.left;
            if !promoted {
                bounds.right = area.left + strip;
            }
        }
        DockEdge::Right => {
            bounds.right = area.right;
            if !promoted {
                bounds.left = area.right - strip;
            }
        }
        DockEdge::Floating => {}
    }
    bounds
}

#[derive(Clone, Copy)]
struct EdgeDeadline {
    at: Instant,
    delay: Duration,
}

fn edge_transition_due(
    deadline: &mut Option<EdgeDeadline>,
    revealed: bool,
    wants_reveal: bool,
    delay: Duration,
    now: Instant,
) -> bool {
    if wants_reveal == revealed {
        *deadline = None;
        return false;
    }
    if deadline.is_none_or(|deadline| deadline.delay != delay) {
        *deadline = Some(EdgeDeadline { at: now + delay, delay });
    }
    if deadline.is_some_and(|deadline| now < deadline.at) {
        return false;
    }
    *deadline = None;
    true
}

fn approaches_dock(dock: RECT, window: RECT, dpi: u32, dodging: bool) -> bool {
    let gap = to_pixels(if dodging { RESTORE_GAP } else { AVOIDANCE_GAP }, dpi);
    intersects(RECT {
        left: dock.left - gap,
        top: dock.top - gap,
        right: dock.right + gap,
        bottom: dock.bottom + gap,
    }, window)
}

fn intersects(a: RECT, b: RECT) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

fn intersection(a: RECT, b: RECT) -> Option<RECT> {
    let rect = RECT {
        left: a.left.max(b.left),
        top: a.top.max(b.top),
        right: a.right.min(b.right),
        bottom: a.bottom.min(b.bottom),
    };
    (rect.left < rect.right && rect.top < rect.bottom).then_some(rect)
}

fn cursor() -> Option<POINT> {
    let mut point = POINT::default();
    unsafe { GetCursorPos(&mut point) }.ok().map(|()| point)
}

fn pack_point(point: POINT) -> LPARAM {
    LPARAM(((point.x as u16 as u32) | ((point.y as u16 as u32) << 16)) as isize)
}

fn client_point(hwnd: HWND, mut point: POINT) -> Option<POINT> {
    unsafe { ScreenToClient(hwnd, &mut point) }
        .as_bool()
        .then_some(point)
}

fn monitor_size_dips(monitor: &Monitor) -> [f32; 2] {
    let scale = 96.0 / monitor.dpi as f32;
    [
        (monitor.work.right - monitor.work.left).max(1) as f32 * scale,
        (monitor.work.bottom - monitor.work.top).max(1) as f32 * scale,
    ]
}

fn same_display_layout(previous: &[Monitor], current: &[Monitor]) -> bool {
    // AppBar reservations change work areas without changing the display topology.
    previous.len() == current.len() && previous.iter().zip(current).all(|(old, new)| {
        old.handle == new.handle
            && old.area == new.area
            && old.dpi == new.dpi
            && old.primary == new.primary
            && old.name == new.name
            && old.physical_displays == new.physical_displays
    })
}

fn choose_monitor<'a>(monitors: &'a [Monitor], config: &DockBarConfig) -> Option<&'a Monitor> {
    if let Some(id) = &config.monitor_device_id {
        return monitors.iter().find(|monitor| {
            monitor.physical_displays.iter().any(|display| display.id.eq_ignore_ascii_case(id))
        }).or_else(|| config.fallback_primary.then(|| primary_monitor(monitors)).flatten());
    }
    let name = &config.monitor;
    if name.eq_ignore_ascii_case("primary") {
        return primary_monitor(monitors).or_else(|| monitors.first());
    }
    monitors.iter().find(|monitor| monitor.matches_name(name))
        .or_else(|| {
            name.parse::<usize>()
                .ok()
                .and_then(|index| monitors.get(index.saturating_sub(1)))
        })
        .or_else(|| primary_monitor(monitors))
        .or_else(|| monitors.first())
}

fn place_bar(config: &DockBarConfig, area: RECT, size: [f32; 2], dpi: u32) -> RECT {
    let [width, height] = size.map(|dips| to_pixels(dips, dpi).max(1));
    let gap = to_pixels(config.offset, dpi);
    let align = config.edge_align.clamp(0.0, 1.0);
    let along_x =
        area.left + ((area.right - area.left - width).max(0) as f32 * align).round() as i32;
    let along_y =
        area.top + ((area.bottom - area.top - height).max(0) as f32 * align).round() as i32;
    let (left, top) = match config.edge {
        DockEdge::Bottom => (along_x, area.bottom - height - gap),
        DockEdge::Top => (along_x, area.top + gap),
        DockEdge::Left => (area.left + gap, along_y),
        DockEdge::Right => (area.right - width - gap, along_y),
        DockEdge::Floating => match config.position {
            Some(position) => (
                area.left + to_pixels(position[0], dpi),
                area.top + to_pixels(position[1], dpi),
            ),
            None => (
                area.left + (area.right - area.left - width) / 2,
                area.top + (area.bottom - area.top - height) / 2,
            ),
        },
    };
    clamped_bounds(area, [width, height], left, top)
}

fn edge_alignment(edge: DockEdge, bounds: RECT, area: RECT) -> f32 {
    match edge {
        DockEdge::Left | DockEdge::Right => {
            let span = (area.bottom - area.top - (bounds.bottom - bounds.top)).max(0);
            if span == 0 {
                0.5
            } else {
                ((bounds.top - area.top) as f32 / span as f32).clamp(0.0, 1.0)
            }
        }
        DockEdge::Top | DockEdge::Bottom => {
            let span = (area.right - area.left - (bounds.right - bounds.left)).max(0);
            if span == 0 {
                0.5
            } else {
                ((bounds.left - area.left) as f32 / span as f32).clamp(0.0, 1.0)
            }
        }
        DockEdge::Floating => 0.5,
    }
}

fn floating_position(bounds: RECT, work: RECT, dpi: u32) -> [f32; 2] {
    let size = [bounds.right - bounds.left, bounds.bottom - bounds.top];
    let bounds = clamped_bounds(work, size, bounds.left, bounds.top);
    let scale = 96.0 / dpi as f32;
    [
        (bounds.left - work.left) as f32 * scale,
        (bounds.top - work.top) as f32 * scale,
    ]
}

fn clamped_bounds(area: RECT, [width, height]: [i32; 2], left: i32, top: i32) -> RECT {
    let left = left.clamp(area.left, (area.right - width).max(area.left));
    let top = top.clamp(area.top, (area.bottom - height).max(area.top));
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

struct SubclassState {
    taskbar_created: u32,
    host: HWND,
    drop_queue: DropQueue,
    drop_regions: Rc<RefCell<Vec<RECT>>>,
    hit_regions: RefCell<Vec<RECT>>,
}

struct Subclass {
    window: HWND,
    state: Box<SubclassState>,
}

impl Subclass {
    fn new(window: HWND, host: HWND, drop_queue: DropQueue) -> Result<Self> {
        let state = Box::new(SubclassState {
            taskbar_created: unsafe { RegisterWindowMessageW(windows::core::w!("TaskbarCreated")) },
            host,
            drop_queue,
            drop_regions: Rc::default(),
            hit_regions: RefCell::default(),
        });
        let data = (&*state as *const SubclassState) as usize;
        if !unsafe { SetWindowSubclass(window, Some(window_proc), 1, data) }.as_bool() {
            return Err(Error::from_win32());
        }
        Ok(Self { window, state })
    }
}

impl Drop for Subclass {
    fn drop(&mut self) {
        let _ = unsafe { RemoveWindowSubclass(self.window, Some(window_proc), 1) };
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    let state = unsafe { &*(data as *const SubclassState) };
    let restart = msg != 0 && msg == state.taskbar_created;
    if restart {
        // Explorer 重启后重新同步桌面图标避让。
        let _ = unsafe {
            PostMessageW(
                state.host,
                appbar::REFRESH,
                WPARAM(hwnd.0 as usize),
                LPARAM(1),
            )
        };
        return LRESULT(0);
    }
    if msg == WM_NCHITTEST {
        let hit = client_point(hwnd, overlay_point(lp)).is_some_and(|point| {
            // Alt 拖动与文件拖放仍可使用整个容器，普通点击只命中实际控件。
            let regions = if unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
                &*state.drop_regions
            } else {
                &state.hit_regions
            };
            regions
                .borrow()
                .iter()
                .any(|&bounds| in_rect(bounds, point))
        });
        if !hit {
            return LRESULT(HTTRANSPARENT as isize);
        }
    }
    let (notice, value) = match msg {
        WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE
            if msg != WM_MOUSEMOVE || unsafe { GetCapture() } == hwnd =>
        {
            let mut point = overlay_point(lp);
            let _ = unsafe { ClientToScreen(hwnd, &mut point) };
            let notice = match msg {
                WM_LBUTTONDOWN => {
                    unsafe { SetCapture(hwnd) };
                    if unsafe { GetKeyState(VK_MENU.0 as i32) } < 0 {
                        POINTER_ALT_DOWN
                    } else {
                        POINTER_DOWN
                    }
                }
                WM_LBUTTONUP => POINTER_UP,
                _ => POINTER_DRAG,
            };
            let _ = unsafe {
                PostMessageW(
                    state.host,
                    notice,
                    WPARAM(hwnd.0 as usize),
                    pack_point(point),
                )
            };
            if msg == WM_MOUSEMOVE {
                return unsafe { DefSubclassProc(hwnd, msg, wp, lp) };
            }
            if msg == WM_LBUTTONUP && unsafe { GetCapture() } == hwnd {
                let _ = unsafe { ReleaseCapture() };
            }
            return LRESULT(0);
        }
        WM_DROPFILES => {
            if let Some(dropped) = shell::extract_drop(hwnd, HDROP(wp.0 as *mut _)) {
                state.drop_queue.borrow_mut().push(dropped);
                let _ = unsafe { PostMessageW(state.host, DROP_FILES, WPARAM(0), LPARAM(0)) };
            }
            return LRESULT(0);
        }
        WM_RBUTTONUP => (CONTEXT_MENU, lp),
        WM_MOUSEWHEEL => (DOCK_WHEEL, LPARAM((wp.0 >> 16) as i16 as isize)),
        _ => return unsafe { DefSubclassProc(hwnd, msg, wp, lp) },
    };
    let _ = unsafe { PostMessageW(state.host, notice, WPARAM(hwnd.0 as usize), value) };
    LRESULT(0)
}

struct Edges {
    host: HWND,
    regions: Vec<(RECT, bool)>,
}

thread_local! {
    static EDGES: RefCell<Option<Edges>> = const { RefCell::new(None) };
}

struct EdgeHook(HHOOK);

impl EdgeHook {
    fn new(host: HWND) -> Result<Self> {
        let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(edge_proc), None, 0)? };
        EDGES.set(Some(Edges {
            host,
            regions: Vec::new(),
        }));
        Ok(Self(hook))
    }

    fn update(&self, regions: Vec<RECT>) {
        EDGES.with_borrow_mut(|edges| {
            if let Some(edges) = edges {
                let point = cursor();
                edges.regions = regions.into_iter().map(|area| {
                    (area, point.is_some_and(|point| in_rect(area, point)))
                }).collect();
            }
        });
    }
}

impl Drop for EdgeHook {
    fn drop(&mut self) {
        EDGES.set(None);
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn edge_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && wp.0 == WM_MOUSEMOVE as usize {
        let point = unsafe { (*(lp.0 as *const MSLLHOOKSTRUCT)).pt };
        EDGES.with_borrow_mut(|edges| {
            if let Some(edges) = edges {
                let mut changed = false;
                for (area, inside) in &mut edges.regions {
                    let hit = in_rect(*area, point);
                    changed |= std::mem::replace(inside, hit) != hit;
                }
                if changed {
                    let _ = unsafe { PostMessageW(edges.host, EDGE_CHANGED, WPARAM(0), LPARAM(0)) };
                }
            }
        });
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_double_click_requires_the_same_icon_within_system_limits() {
        let click = |dock, slot, target: &str, x, y, time| AppClick {
            hwnd: HWND(dock as *mut _),
            slot,
            target: target.into(),
            screen: POINT { x, y },
            time,
        };
        let first = || click(1, (0, 0), "app.exe", 100, 100, 1_000);
        let register = |previous, next| AppClick::register(previous, next, 500, [2, 2]);
        let pending = register(None, first());
        assert!(pending.is_some());
        let completed = register(pending, click(1, (0, 0), "app.exe", 102, 98, 1_500));
        assert!(completed.is_none());
        assert!(register(completed, click(1, (0, 0), "app.exe", 100, 100, 1_510)).is_some());

        for next in [
            click(2, (0, 0), "app.exe", 100, 100, 1_100),
            click(1, (0, 1), "app.exe", 100, 100, 1_100),
            click(1, (0, 0), "other.exe", 100, 100, 1_100),
            click(1, (0, 0), "app.exe", 103, 100, 1_100),
            click(1, (0, 0), "app.exe", 100, 100, 1_501),
        ] {
            assert!(register(Some(first()), next).is_some());
        }
        assert!(register(
            Some(click(1, (0, 0), "app.exe", 100, 100, u32::MAX - 50)),
            click(1, (0, 0), "app.exe", 100, 100, 49),
        ).is_none());
    }

    #[test]
    fn corner_grid_wakes_only_at_the_edge_then_stays_open_over_the_grid() {
        let mut config = DockBarConfig {
            edge: DockEdge::Floating,
            hide_mode: DockHideMode::AlwaysHide,
            ..Default::default()
        };
        let work = RECT { left: 0, top: 0, right: 2560, bottom: 1392 };
        let grid = RECT { right: 420, bottom: 184, ..work };
        let edge = wake_edge(&config, grid, work, 96);
        assert_eq!(edge, DockEdge::Top);
        let inside = POINT { x: 200, y: 150 };
        assert!(!in_rect(reveal_region(edge, grid, work, 3, false), inside));
        assert!(in_rect(reveal_region(edge, grid, work, 3, true), inside));
        config.hide_mode = DockHideMode::AutoHide;
        let tall = RECT { right: 90, ..grid };
        assert_eq!(wake_edge(&config, tall, work, 96), DockEdge::Left);
        let inset = RECT { top: 18, left: 100, ..grid };
        assert_eq!(wake_edge(&config, inset, work, 144), DockEdge::Top);
        assert_eq!(wake_edge(&config, inset, work, 96), DockEdge::Floating);
        config.hide_mode = DockHideMode::AlwaysVisible;
        assert_eq!(wake_edge(&config, grid, work, 96), DockEdge::Floating);
        config.edge = DockEdge::Left;
        assert_eq!(wake_edge(&config, grid, work, 96), DockEdge::Left);
    }

    #[test]
    fn floating_auto_hide_remains_hoverable_over_a_maximized_window() {
        assert!(hover_can_reveal(DockHideMode::AlwaysHide, DockEdge::Floating, true));
        assert!(!hover_can_reveal(DockHideMode::AlwaysVisible, DockEdge::Floating, true));
        assert!(hover_can_reveal(DockHideMode::AlwaysVisible, DockEdge::Bottom, true));
        let bounds = RECT { left: 100, top: 200, right: 400, bottom: 270 };
        assert_eq!(
            reveal_region(DockEdge::Floating, bounds, RECT::default(), 3, false),
            bounds,
        );
    }

    #[test]
    fn bottom_dock_wakes_only_at_physical_edge_and_stays_open_across_the_taskbar_gap() {
        let screen = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        let work = RECT { bottom: 1032, ..screen };
        let dock = RECT { left: 600, top: 940, right: 1320, bottom: 1024 };
        let physical_edge = reveal_region(DockEdge::Bottom, dock, screen, 3, false);
        let open_region = reveal_region(DockEdge::Bottom, dock, screen, 3, true);
        assert!(in_rect(physical_edge, POINT { x: 960, y: 1079 }));
        // 最大化窗口底边 / 任务栏上沿不再触发底部 Dock 唤醒。
        assert!(!in_rect(physical_edge, POINT { x: 960, y: 1031 }));
        assert!(in_rect(open_region, POINT { x: 960, y: 1055 }));
        assert!(in_rect(open_region, POINT { x: 960, y: 990 }));
        assert!(has_taskbar_on_edge(DockEdge::Bottom, screen, work));
        assert!(!has_taskbar_on_edge(DockEdge::Top, screen, work));
        assert!(!has_taskbar_on_edge(DockEdge::Bottom, screen, screen));
    }

    #[test]
    fn moving_items_keeps_insertion_order_and_avoids_cross_container_duplicates() {
        let mut bar = DockBarConfig::default();
        bar.containers[0].items.clear();
        for name in ["a.exe", "b.exe", "c.exe"] {
            assert!(bar.containers[0].pin(name.into()));
        }
        let original = bar.containers[0].items.clone();
        move_item(&mut bar, 0, 0, 0, 3);
        assert_eq!(
            bar.containers[0].items,
            [
                original[1].clone(),
                original[2].clone(),
                original[0].clone()
            ]
        );
        move_item(&mut bar, 0, 2, 0, 0);
        assert_eq!(bar.containers[0].items, original);
        bar.containers.push(Default::default());
        assert!(bar.containers[1].pin("A.EXE".into()));
        let unchanged = bar.clone();
        move_item(&mut bar, 0, 0, 1, 0);
        assert_eq!(bar, unchanged);
        move_item(&mut bar, 0, 1, 1, 0);
        assert_eq!(bar.containers[1].items[0], original[1]);
        assert_eq!(bar.containers[0].items.len(), 2);
    }

    #[test]
    fn stable_binding_sleeps_while_offline_and_ignores_changed_gdi_names() {
        let monitor = |name: &str, primary, id: &str| Monitor {
            handle: Default::default(),
            area: RECT::default(),
            work: RECT::default(),
            dpi: 96,
            primary,
            name: name.into(),
            physical_displays: vec![lumi_core::display::PhysicalDisplay { id: id.into(), name: name.into() }],
            shared_seams: Vec::new(),
        };
        let primary = monitor(r"\\.\DISPLAY2", true, "primary-id");
        let secondary = monitor(r"\\.\DISPLAY3", false, "secondary-id");
        let mut config = DockBarConfig {
            monitor: "DISPLAY2".into(),
            monitor_device_id: Some("SECONDARY-ID".into()),
            ..Default::default()
        };
        assert!(choose_monitor(std::slice::from_ref(&primary), &config).is_none());
        config.fallback_primary = true;
        assert!(choose_monitor(std::slice::from_ref(&primary), &config).unwrap().primary);
        let monitors = [primary, secondary];
        assert_eq!(choose_monitor(&monitors, &config).unwrap().name, monitors[1].name);
        config.monitor_device_id = None;
        assert_eq!(choose_monitor(&monitors, &config).unwrap().name, monitors[0].name);
        config.monitor = "2".into();
        assert_eq!(choose_monitor(&monitors, &config).unwrap().name, monitors[1].name);
        assert!(choose_monitor(&monitors, &DockBarConfig::default()).unwrap().primary);
    }

    #[test]
    fn avoidance_triggers_near_the_dock_and_clears_beyond_the_dpi_scaled_gap() {
        let dock = RECT { left: -100, top: 300, right: -10, bottom: 700 };
        let window = RECT { left: -500, top: 150, right: -120, bottom: 400 };
        assert!(!approaches_dock(dock, window, 96, false));
        assert!(approaches_dock(dock, window, 144, false));
        assert!(!approaches_dock(dock, RECT { top: 730, bottom: 900, ..window }, 144, false));
    }

    #[test]
    fn new_dock_presets_reduce_both_waits_and_allow_immediate_reveal() {
        let fast = edge_timing(DockAutoHideSpeed::Fast);
        let faster = edge_timing(DockAutoHideSpeed::VeryFast);
        let fastest = edge_timing(DockAutoHideSpeed::UltraFast);
        assert_eq!(fastest.hide, Duration::from_millis(10));
        assert_eq!(faster.hide, Duration::from_millis(15));
        for (slow, quick) in [(&fast, &faster), (&faster, &fastest)] {
            assert!(quick.reveal < slow.reveal);
            assert!(quick.seam < slow.seam);
            assert!(quick.hide < slow.hide);
            assert!(quick.frequency > slow.frequency);
        }
        assert!(edge_transition_due(&mut None, false, true, fastest.reveal, Instant::now()));
    }

    #[test]
    fn a_shared_seam_restarts_the_longer_reveal_delay() {
        let timing = edge_timing(DockAutoHideSpeed::Slow);
        let start = Instant::now();
        let mut deadline = None;
        assert!(!edge_transition_due(&mut deadline, false, true, timing.reveal, start));
        let entered = start + Duration::from_millis(20);
        assert!(!edge_transition_due(&mut deadline, false, true, timing.seam, entered));
        assert!(!edge_transition_due(
            &mut deadline, false, true, timing.seam, entered + timing.reveal,
        ));
        assert!(edge_transition_due(
            &mut deadline, false, true, timing.seam, entered + timing.seam,
        ));
    }

    #[test]
    fn passing_the_edge_cancels_reveal_and_reentering_cancels_exit() {
        let timing = edge_timing(DockAutoHideSpeed::Fast);
        let start = Instant::now();
        let mut deadline = None;
        assert!(!edge_transition_due(&mut deadline, false, true, timing.reveal, start));
        let pass = start + Duration::from_millis(80);
        assert!(!edge_transition_due(&mut deadline, false, false, timing.hide, pass));
        assert!(deadline.is_none());
        assert!(!edge_transition_due(&mut deadline, false, true, timing.reveal, pass));
        let entered = pass + timing.reveal;
        assert!(edge_transition_due(&mut deadline, false, true, timing.reveal, entered));
        assert!(!edge_transition_due(&mut deadline, true, false, timing.hide, entered));
        let returned = entered + Duration::from_millis(100);
        assert!(!edge_transition_due(&mut deadline, true, true, timing.reveal, returned));
        assert!(deadline.is_none());
        assert!(!edge_transition_due(&mut deadline, true, false, timing.hide, returned));
        assert!(edge_transition_due(&mut deadline, true, false, timing.hide, returned + timing.hide));
    }

    #[test]
    fn reveal_moves_from_the_edge_and_keeps_padding_outside_the_content() {
        assert_eq!(
            reveal_offset(DockEdge::Bottom, [200.0, 70.0], 0.0),
            [0.0, 70.0]
        );
        assert_eq!(
            reveal_offset(DockEdge::Top, [200.0, 70.0], 0.5),
            [0.0, -35.0]
        );
        assert_eq!(
            reveal_offset(DockEdge::Floating, [200.0, 70.0], 0.0),
            [0.0, 16.0]
        );
        assert_eq!(
            reveal_offset(DockEdge::Right, [200.0, 70.0], 1.0),
            [0.0, 0.0]
        );

        let content = RECT {
            left: -1000,
            top: 100,
            right: -700,
            bottom: 205,
        };
        let padded = padded_bounds(content, 144);
        assert_eq!(
            padded,
            RECT {
                left: -1042,
                top: 58,
                right: -658,
                bottom: 247
            }
        );
        let frame = RevealFrame {
            scale: 0.94,
            origin: [34.0, 30.0],
            alpha: 0.5,
            client: RECT { left: 0, top: 0, right: 384, bottom: 189 },
        };
        let hit = frame.hit_rect(crate::container::rect(0.0, 0.0, 200.0, 70.0), 144).unwrap();
        assert!(!in_rect(hit, POINT { x: 30, y: 30 }));
        assert!(in_rect(hit, POINT { x: 60, y: 50 }));
    }

    #[test]
    fn overlay_keeps_its_size_and_hit_targets_inside_the_target_monitor() {
        let screen = RECT { left: -1920, top: 0, right: 0, bottom: 1080 };
        let desired = RECT { left: -60, top: 100, right: 140, bottom: 400 };
        let actual = overlay_bounds(desired, screen);
        assert_eq!(actual, RECT { left: -200, top: 100, right: 0, bottom: 400 });
        let frame = RevealFrame {
            scale: 1.0,
            origin: [140.0, 0.0],
            alpha: 0.5,
            client: RECT { left: 0, top: 0, right: 200, bottom: 300 },
        };
        let hit = frame.hit_rect(crate::container::rect(0.0, 0.0, 100.0, 80.0), 96).unwrap();
        assert_eq!(hit, RECT { left: 140, top: 0, right: 200, bottom: 80 });
    }

    #[test]
    fn floating_position_clamps_to_the_monitor_work_area_in_dips() {
        let work = RECT {
            left: -1600,
            top: -100,
            right: 0,
            bottom: 800,
        };
        let bounds = RECT {
            left: -1720,
            top: 740,
            right: -1360,
            bottom: 860,
        };
        let position = floating_position(bounds, work, 144);
        assert_eq!(position, [0.0, 520.0]);
        let bar = DockBarConfig {
            edge: DockEdge::Floating,
            position: Some(position),
            ..Default::default()
        };
        assert_eq!(
            place_bar(&bar, work, [240.0, 80.0], 144),
            RECT {
                left: -1600,
                top: 680,
                right: -1240,
                bottom: 800,
            }
        );
        let centered = DockBarConfig {
            edge: DockEdge::Floating,
            position: None,
            ..Default::default()
        };
        assert_eq!(
            place_bar(&centered, work, [240.0, 80.0], 96),
            RECT {
                left: -920,
                top: 310,
                right: -680,
                bottom: 390,
            }
        );
    }

    #[test]
    fn anchors_to_negative_coordinate_monitors_and_respects_dpi() {
        let monitor = RECT {
            left: -1600,
            top: -100,
            right: 0,
            bottom: 800,
        };
        let bar = DockBarConfig {
            edge: DockEdge::Bottom,
            ..Default::default()
        };
        assert_eq!(
            place_bar(&bar, monitor, [400.0, 64.0], 144),
            RECT {
                left: -1100,
                top: 692,
                right: -500,
                bottom: 788,
            }
        );

        let top_left = DockBarConfig {
            edge: DockEdge::Left,
            edge_align: 0.0,
            ..Default::default()
        };
        let top_bounds = place_bar(&top_left, monitor, [64.0, 200.0], 96);
        assert_eq!(top_bounds.top, monitor.top);
        assert_eq!(edge_alignment(DockEdge::Left, top_bounds, monitor), 0.0);

        let bottom_left = DockBarConfig {
            edge: DockEdge::Left,
            edge_align: 1.0,
            ..Default::default()
        };
        let bottom_bounds = place_bar(&bottom_left, monitor, [64.0, 200.0], 96);
        assert_eq!(bottom_bounds.bottom, monitor.bottom);
        assert_eq!(edge_alignment(DockEdge::Left, bottom_bounds, monitor), 1.0);
    }
}

#[cfg(test)]
#[path = "replay.rs"]
mod replay;
