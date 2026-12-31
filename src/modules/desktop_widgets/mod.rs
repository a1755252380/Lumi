mod chrome;

use std::time::{Duration, Instant};

use lumi_core::{
    config::{AppConfig, DesktopWidgets},
    desktop_layout::{self, Area},
    display::Monitor,
    event::{LumiEvent, MediaControlCommand, MediaProgress, MediaSessionInfo, WeatherSnapshot},
    lyrics::SharedLyrics,
    theme,
};
use std::sync::Arc;
use lumi_render::{
    canvas::Canvas,
    device::Device,
    widgets::{self, rgba},
    window::{
        OVERLAY_CAPTURE_LOST, OVERLAY_DPI_CHANGED, OVERLAY_MOUSE_CLICK, OVERLAY_MOUSE_LEAVE,
        OVERLAY_MOUSE_MOVE, OVERLAY_MOUSE_PRESS, OVERLAY_MOUSE_RCLICK, OverlayWindow,
    },
};
use windows::{
    Win32::{
        Foundation::{BOOL, FILETIME, HWND, LPARAM, POINT, RECT, SYSTEMTIME, WPARAM},
        Graphics::Direct2D::Common::D2D_POINT_2F,
        System::{
            SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
        UI::{
            Input::KeyboardAndMouse::{
                GetAsyncKeyState, GetCapture, ReleaseCapture, VK_ESCAPE, VK_LBUTTON, VK_MENU,
            },
            WindowsAndMessaging::{
                EnumWindows, FindWindowExW, GA_ROOT, GW_HWNDNEXT, GW_HWNDPREV, GWL_EXSTYLE,
                GetAncestor, GetClassNameW, GetCursorPos, GetShellWindow, GetWindow,
                GetWindowLongPtrW, HWND_BOTTOM, IDC_ARROW, IDC_HAND, IDC_SIZEALL, IDC_SIZENWSE,
                LoadCursorW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE, SetCursor,
                SetWindowPos, WS_EX_TOPMOST, WindowFromPoint,
            },
        },
    },
    core::w,
};

use self::chrome::{ChromeHit, ChromeLayout, draw_chrome};
use crate::runtime::{FeatureModule, RuntimeContext};

const HISTORY_CAP: usize = 60;

#[derive(Clone, Debug, PartialEq)]
struct CardActionHit {
    slot: usize,
    action_id: String,
    area_dip: Area,
    rect_px: RECT,
}

struct MonitorCanvas {
    name: String,
    work: RECT,
    // 窗口可只覆盖组件，布局、壁纸和命中区域仍以完整工作区为基准。
    viewport: RECT,
    full: RECT,
    dpi: u32,
    window: OverlayWindow,
    particle_target: bool,
    blocks: Vec<Area>,
    layout_size: Option<[f32; 2]>,
    positions: [Area; desktop_layout::CAPACITY],
    action_hits: Vec<CardActionHit>,
    hit_regions: Vec<RECT>,
    passthrough: bool,
    visible: bool,
}

/// 一次按静态布局取并集，预留缩放、阴影、悬停抬升及编辑胶囊的空间。
/// 全屏粒子和跨屏拖拽需要完整画布，避免逐帧改交换链尺寸。
fn widget_viewport(
    work: RECT,
    dpi: u32,
    positions: &[Area],
    cfg: &DesktopWidgets,
    full: bool,
) -> RECT {
    if full {
        return work;
    }
    let scale = dpi as f32 / 96.0;
    let mut bounds = RECT {
        left: work.right,
        top: work.bottom,
        right: work.left,
        bottom: work.top,
    };
    for (index, area) in positions.iter().enumerate() {
        if area.w <= 0.0 || area.h <= 0.0 {
            continue;
        }
        let zoom = area.w / cfg.base_size(index)[0].max(1.);
        let padding = (48. * zoom).max(40.) + 0.02 * area.w.max(area.h) + 8.;
        let left_pad = padding.max(chrome::PILL_W + 16. - area.w);
        bounds.left = bounds.left.min(work.left + ((area.x - left_pad) * scale).floor() as i32);
        bounds.top = bounds.top.min(work.top + ((area.y - padding) * scale).floor() as i32);
        bounds.right = bounds.right.max(work.left + ((area.x + area.w + padding) * scale).ceil() as i32);
        bounds.bottom = bounds.bottom.max(work.top + ((area.y + area.h + padding) * scale).ceil() as i32);
    }
    // 原点同时对齐物理像素和整数 DIP，避免分数缩放时文字基线的二次取整。
    let mut step = dpi.max(1);
    let mut divisor = 96;
    while divisor != 0 {
        (step, divisor) = (divisor, step % divisor);
    }
    let grid = (dpi.max(1) / step) as i32;
    bounds.left = work.left + (bounds.left - work.left).max(0) / grid * grid;
    bounds.top = work.top + (bounds.top - work.top).max(0) / grid * grid;
    bounds.right = bounds.right.min(work.right);
    bounds.bottom = bounds.bottom.min(work.bottom);
    if bounds.left >= bounds.right || bounds.top >= bounds.bottom {
        return work;
    }
    bounds
}

impl MonitorCanvas {
    fn draw_viewport(
        &mut self,
        device: &Device,
        bounds: RECT,
        draw: impl FnOnce(&Canvas) -> windows::core::Result<()>,
    ) -> windows::core::Result<()> {
        let factor = 96.0 / self.dpi as f32;
        let dx = ((self.work.left - bounds.left) as f32 * factor).round();
        let dy = ((self.work.top - bounds.top) as f32 * factor).round();
        let result = self.window.draw_in_bounds(bounds, self.dpi, device, |canvas, _, _| {
            canvas.with_translation(dx, dy, || draw(canvas))
        });
        if result.is_ok() {
            self.viewport = bounds;
        }
        result
    }

    fn hide(&mut self) {
        self.window.set_visible(false);
        self.visible = false;
    }

    fn screen_dip(&self) -> [f32; 2] {
        let factor = 96.0 / self.dpi.max(1) as f32;
        [
            ((self.work.right - self.work.left) as f32 * factor).max(1.0),
            ((self.work.bottom - self.work.top) as f32 * factor).max(1.0),
        ]
    }

    fn screen_to_dip(&self, pt: POINT) -> [f32; 2] {
        let factor = 96.0 / self.dpi.max(1) as f32;
        [
            (pt.x - self.work.left) as f32 * factor,
            (pt.y - self.work.top) as f32 * factor,
        ]
    }

    fn dip_to_screen(&self, x: f32, y: f32) -> POINT {
        let scale = self.dpi.max(96) as f32 / 96.0;
        POINT {
            x: self.work.left + (x * scale).round() as i32,
            y: self.work.top + (y * scale).round() as i32,
        }
    }

    fn sync_hit_regions(&mut self, cfg: &DesktopWidgets, dragging: bool, pill_visible: &[bool]) {
        let mut rects = Vec::new();
        if cfg.enabled {
            let screen = self.screen_dip();
            for (i, &area) in self.positions.iter().enumerate() {
                if area.w <= 0.0 || area.h <= 0.0 {
                    continue;
                }
                let chrome = ChromeLayout::for_card(area, screen);
                let show_pill = pill_visible.get(i).copied().unwrap_or(false);
                chrome.push_hit_rects(
                    area,
                    cfg.card(i).locked,
                    show_pill,
                    self.work,
                    self.dpi,
                    &mut rects,
                );
            }
            // 已锁定卡片本体继续 100% 穿透桌面图标，但保留卡片内部 ActionHit 按钮热区可点击。
            for hit in &self.action_hits {
                let area = self.positions[hit.slot];
                if area.w > 0.0 && area.h > 0.0 {
                    rects.push(hit.rect_px);
                }
            }
        }
        // 跨屏后原画布可能暂时没有卡片。保持捕获窗口的消息转发直到收到松手。
        let want_passthrough = rects.is_empty() && !dragging;
        if want_passthrough != self.passthrough {
            let _ = self.window.set_mouse_passthrough(want_passthrough);
            self.passthrough = want_passthrough;
        }
        if rects != self.hit_regions {
            self.window.set_screen_hit_regions(rects.clone());
            self.hit_regions = rects;
        }
    }
}

#[derive(Clone, Debug)]
enum Interaction {
    None,
    PressedButton {
        hit: ChromeHit,
    },
    PressedAction {
        slot: usize,
        action_id: String,
    },
    Dragging {
        index: usize,
        grab_ratio: [f32; 2],
        start_screen_pt: POINT,
        target_monitor: String,
        target_area: Area,
        moved: bool,
    },
    Resizing {
        index: usize,
        monitor_name: String,
        anchor_dip: [f32; 2],
        start_diag: f32,
        start_scale: u32,
        current_scale: u32,
    },
}

/// 独立桌面小组件画布与微氛围粒子模块（挂载在桌面层，纯 D2D/DirectComposition，零 WebView）。
///
/// 遵循按需加载原则：仅在用户开启桌面小组件或微氛围粒子时按显示器创建窗口，关闭后立即销毁释放显存；
/// 支持免进编辑模式直接拖动（含跨双屏自由定位与轻度边缘吸附）、缩放、锁定与打开独立属性浮窗；
/// 全屏应用/游戏时自动暂停提交渲染帧。
pub struct DesktopWidgetsModule {
    config: DesktopWidgets,
    particles_mode: String,
    glass_intensity: u32,
    widget_light: bool,
    app_light: bool,
    light_override: Option<bool>,
    monitors: Vec<Monitor>,
    last_bounds: Option<Instant>,
    weather: Option<WeatherSnapshot>,
    devices: Vec<lumi_core::event::WirelessDevice>,
    companion: widgets::CompanionWidgetInfo,
    editing: bool,
    fullscreen: bool,
    motion: [Motion; desktop_layout::CAPACITY],
    chrome_alpha: [f32; desktop_layout::CAPACITY],
    chrome_hover: [ChromeHover; desktop_layout::CAPACITY],
    hovered_hit: Option<ChromeHit>,
    hovered_action: Option<(usize, String)>,
    hover_pointer: Option<(usize, [f32; 2])>,
    interaction: Interaction,
    last_resize_click: Option<(usize, Instant)>,
    canvases: Vec<MonitorCanvas>,
    device: Option<Device>,
    media: Option<MediaSessionInfo>,
    media_progress: Option<MediaProgress>,
    media_spin_rad: f32,
    last_spin_tick: Option<Instant>,
    lyrics: Option<Arc<SharedLyrics>>,
    lyrics_clock: super::lyrics::LyricClock,
    lyrics_frame: Option<Instant>,
    lyrics_animating: bool,
    lyrics_waiting: bool,
    lyrics_spinning_visible: bool,
    lyrics_browse: Option<(usize, Instant)>,
    lyrics_engines: std::collections::HashMap<usize, lumi_lyrics::LyricsEngine>,
    lyrics_prefs: lumi_core::config::DesktopLyrics,
    lyrics_started_at: Instant,
    lyrics_last_tick: Option<Instant>,
    spectrum: [f32; 8],
    weather_code: Option<u16>,
    cpu_pct: f32,
    mem_pct: f32,
    cpu_history: Vec<f32>,
    mem_history: Vec<f32>,
    calendar_month_offset: [i32; desktop_layout::CAPACITY],
    prev_cpu_idle: u64,
    prev_cpu_total: u64,
    last_sys_poll: Option<Instant>,
    wallpaper_generation: u64,
    last_live_wallpaper: bool,
    last_particle_frame: Option<Instant>,
    time_sample: Option<(Instant, [u16; 6])>,
    particles: Vec<Particle>,
    focus_running: bool,
    focus_remaining_secs: u32,
    focus_last_tick: Option<Instant>,
    focus_is_break: bool,
    ai_quota_platforms: Vec<widgets::AiQuotaPlatformSnapshot>,
    ai_quota_active_idx: [usize; desktop_layout::CAPACITY],
    ai_quota_overview: [bool; desktop_layout::CAPACITY],
    mixer_sessions: Vec<widgets::MixerSessionSnapshot>,
    mixer_rx: Option<std::sync::mpsc::Receiver<Vec<widgets::MixerSessionSnapshot>>>,
    mixer_poll_in_flight: bool,
    last_mixer_poll: Option<Instant>,
    audio_config: lumi_core::config::Audio,
    parcel_items: Vec<widgets::ParcelItemSnapshot>,
    parcel_active_idx: [usize; desktop_layout::CAPACITY],
    parcel_carrier_filter: [String; desktop_layout::CAPACITY],
    parcel_list_mode: [bool; desktop_layout::CAPACITY],
    mail: Option<widgets::MailWidgetSnapshot>,
    mail_rx: Option<std::sync::mpsc::Receiver<Option<widgets::MailWidgetSnapshot>>>,
    mail_poll_in_flight: bool,
    last_mail_poll: Option<Instant>,
    dirty: bool,
}

/// 与桌面频谱一致的右上角悬浮胶囊显隐延迟：
/// 未锁定 150ms、已锁定 600ms 防误触，移出后保留 250ms 宽限期。
const CHROME_SHOW_DELAY_UNLOCKED_MS: u128 = 150;
const CHROME_SHOW_DELAY_LOCKED_MS: u128 = 600;
const CHROME_HIDE_GRACE_MS: u128 = 250;

#[derive(Clone, Copy, Default)]
struct ChromeHover {
    hover_since: Option<Instant>,
    leave_since: Option<Instant>,
    shown: bool,
}

impl ChromeHover {
    fn update(&mut self, now: Instant, hovering: bool, locked: bool, active_op: bool) -> bool {
        if active_op {
            self.hover_since = Some(now);
            self.leave_since = None;
            self.shown = true;
            return true;
        }
        if hovering {
            self.leave_since = None;
            if !self.shown {
                let delay = if locked {
                    CHROME_SHOW_DELAY_LOCKED_MS
                } else {
                    CHROME_SHOW_DELAY_UNLOCKED_MS
                };
                let since = *self.hover_since.get_or_insert(now);
                if now.saturating_duration_since(since).as_millis() >= delay {
                    self.shown = true;
                }
            }
        } else {
            self.hover_since = None;
            if self.shown {
                let leave = *self.leave_since.get_or_insert(now);
                if now.saturating_duration_since(leave).as_millis() > CHROME_HIDE_GRACE_MS {
                    self.shown = false;
                    self.leave_since = None;
                }
            }
        }
        self.shown
    }

    fn reset(&mut self) {
        *self = Self::default();
    }
}

#[derive(Clone, Copy, Default)]
struct Motion {
    start: Option<Instant>,
    from: [f32; 2],
    target: [f32; 2],
    value: [f32; 2],
}
impl Motion {
    fn step(&mut self, now: Instant, hover: bool, press: bool) -> bool {
        let target = [u8::from(hover) as f32, u8::from(hover && press) as f32];
        if self.target != target {
            self.from = self.value;
            self.target = target;
            self.start = Some(now);
        }
        let Some(start) = self.start else {
            return false;
        };
        let t = now.saturating_duration_since(start).as_secs_f32() / 0.38;
        if t >= 1. {
            self.value = target;
            self.start = None;
        } else {
            // 还原原型 cubic-bezier(.22,1.35,.36,1)，支持移动中反向与按压打断。
            let curve =
                |u: f32, a: f32, b: f32| 3. * u * (1. - u) * ((1. - u) * a + u * b) + u * u * u;
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..10 {
                let u = (lo + hi) * 0.5;
                if curve(u, 0.22, 0.36) < t {
                    lo = u;
                } else {
                    hi = u;
                }
            }
            let mix = curve(lo, 1.35, 1.);
            self.value = std::array::from_fn(|i| self.from[i] + mix * (target[i] - self.from[i]));
        }
        true
    }
    fn visual(self, ambient: bool) -> (f32, f32, f32) {
        let [hover, press] = self.value;
        (
            1. + 0.015 * hover - 0.03 * press,
            4. * hover - 3. * press,
            if ambient {
                0.72 + 0.28 * hover.clamp(0., 1.)
            } else {
                1.
            },
        )
    }
}

#[derive(Clone, Copy)]
struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    size: f32,
    phase: f32,
}

impl Default for DesktopWidgetsModule {
    fn default() -> Self {
        Self {
            config: DesktopWidgets::default(),
            particles_mode: "off".into(),
            glass_intensity: 65,
            widget_light: false,
            app_light: theme::is_apps_light_theme(),
            light_override: None,
            monitors: Vec::new(),
            last_bounds: None,
            weather: None,
            devices: vec![],
            companion: widgets::CompanionWidgetInfo {
                persona: "微光".into(),
                status: "随时在呢".into(),
                message: "随时都在，想聊什么都可以找我。".into(),
                hint: "在灵动岛或设置中心随时继续对话".into(),
            },
            editing: false,
            fullscreen: false,
            motion: [Motion::default(); desktop_layout::CAPACITY],
            chrome_alpha: [0.0; desktop_layout::CAPACITY],
            chrome_hover: [ChromeHover::default(); desktop_layout::CAPACITY],
            hovered_hit: None,
            hovered_action: None,
            hover_pointer: None,
            interaction: Interaction::None,
            last_resize_click: None,
            canvases: Vec::new(),
            device: None,
            media: None,
            media_progress: None,
            media_spin_rad: 0.0,
            last_spin_tick: None,
            lyrics: None,
            lyrics_clock: Default::default(),
            lyrics_frame: None,
            lyrics_animating: false,
            lyrics_waiting: false,
            lyrics_spinning_visible: false,
            lyrics_browse: None,
            lyrics_engines: Default::default(),
            lyrics_prefs: lumi_core::config::DesktopLyrics::default(),
            lyrics_started_at: Instant::now(),
            lyrics_last_tick: None,
            spectrum: [0.0; 8],
            weather_code: None,
            cpu_pct: f32::NAN,
            mem_pct: f32::NAN,
            cpu_history: Vec::with_capacity(HISTORY_CAP),
            mem_history: Vec::with_capacity(HISTORY_CAP),
            calendar_month_offset: [0; desktop_layout::CAPACITY],
            prev_cpu_idle: 0,
            prev_cpu_total: 0,
            last_sys_poll: None,
            wallpaper_generation: 0,
            last_live_wallpaper: false,
            last_particle_frame: None,
            time_sample: None,
            particles: Vec::new(),
            focus_running: false,
            focus_remaining_secs: 25 * 60,
            focus_last_tick: None,
            focus_is_break: false,
            ai_quota_platforms: Vec::new(),
            ai_quota_active_idx: [0; desktop_layout::CAPACITY],
            ai_quota_overview: [false; desktop_layout::CAPACITY],
            mixer_sessions: Vec::new(),
            mixer_rx: None,
            mixer_poll_in_flight: false,
            last_mixer_poll: None,
            audio_config: lumi_core::config::Audio::default(),
            parcel_items: Vec::new(),
            parcel_active_idx: [0; desktop_layout::CAPACITY],
            parcel_carrier_filter: std::array::from_fn(|_| "all".to_string()),
            parcel_list_mode: [false; desktop_layout::CAPACITY],
            mail: None,
            mail_rx: None,
            mail_poll_in_flight: false,
            last_mail_poll: None,
            dirty: false,
        }
    }
}

impl DesktopWidgetsModule {
    // 只比较可见的时间精度。保留本地日期，跨日、校时或唤醒后无需补播旧帧。
    // 以整秒推进锚点，保留帧间余数，避免低刷新率和睡眠造成倒计时漂移。
    fn advance_focus(&mut self, now: Instant) {
        let Some(last) = self.focus_last_tick else { return };
        let seconds = now.saturating_duration_since(last).as_secs();
        if seconds == 0 { return; }
        self.focus_remaining_secs = self.focus_remaining_secs.saturating_sub(
            seconds.min(u64::from(u32::MAX)) as u32,
        );
        self.focus_running = self.focus_remaining_secs != 0;
        self.focus_last_tick = self.focus_running.then(|| last + Duration::from_secs(seconds));
        self.dirty = true;
    }

    fn time_key(&self, t: SYSTEMTIME) -> [u16; 6] {
        let clock = self.config.shows(0);
        [
            t.wYear,
            t.wMonth,
            t.wDay,
            if clock { t.wHour } else { 0 },
            if clock { t.wMinute } else { 0 },
            if self.config.seconds_visible() {
                t.wSecond
            } else {
                0
            },
        ]
    }

    fn active_particles(&self) -> &'static str {
        match self.particles_mode.as_str() {
            "rain" => "rain",
            "snow" => "snow",
            "sakura" => "sakura",
            "fireflies" => "fireflies",
            "auto_weather" => match self.weather_code.unwrap_or(0) {
                51..=67 | 80..=82 | 95..=99 => "rain",
                71..=77 | 85..=86 => "snow",
                _ => "fireflies",
            },
            _ => "off",
        }
    }

    fn needs_window(&self) -> bool {
        let has_widget = self.config.enabled && self.config.slots().contains(&true);
        has_widget || self.active_particles() != "off"
    }

    fn is_dragging(&self) -> bool {
        matches!(self.interaction, Interaction::Dragging { .. })
    }

    fn release_mixer_polling(&mut self, clear_data: bool) {
        self.mixer_rx = None;
        self.mixer_poll_in_flight = false;
        self.last_mixer_poll = None;
        if clear_data {
            self.mixer_sessions.clear();
        }
    }

    fn release_mail_polling(&mut self, clear_data: bool) {
        self.mail_rx = None;
        self.mail_poll_in_flight = false;
        self.last_mail_poll = None;
        if clear_data {
            self.mail = None;
        }
    }

    fn hide_canvases(&mut self) {
        for canvas in &mut self.canvases {
            canvas.hide();
        }
        // 离屏歌词位图也持有 D2D 资源，必须同时释放，恢复时按最新进度绘制。
        self.lyrics_engines.clear();
        self.lyrics_frame = None;
        self.device = None;
        self.release_mixer_polling(false);
        self.release_mail_polling(false);
    }

    fn teardown(&mut self) {
        self.cancel_gesture();
        self.motion = [Motion::default(); desktop_layout::CAPACITY];
        self.chrome_alpha = [0.0; desktop_layout::CAPACITY];
        self.chrome_hover = [ChromeHover::default(); desktop_layout::CAPACITY];
        self.hovered_hit = None;
        self.interaction = Interaction::None;
        self.canvases.clear();
        self.monitors.clear();
        self.lyrics_engines.clear();
        self.lyrics_frame = None;
        self.device = None;
        self.particles.clear();
        self.last_particle_frame = None;
        self.ai_quota_platforms.clear();
        self.ai_quota_active_idx = [0; desktop_layout::CAPACITY];
        self.ai_quota_overview = [false; desktop_layout::CAPACITY];
        self.release_mixer_polling(true);
        self.release_mail_polling(true);
        self.dirty = false;
    }

    fn matches_hwnd(&self, wparam: WPARAM) -> bool {
        self.canvases
            .iter()
            .any(|c| c.window.hwnd().0 as usize == wparam.0)
    }

    fn canvas_index_for_hwnd(&self, wparam: WPARAM) -> Option<usize> {
        self.canvases
            .iter()
            .position(|c| c.window.hwnd().0 as usize == wparam.0)
    }

    fn ensure_windows(&mut self, host: HWND, force_all_monitors: bool) {
        let now = Instant::now();
        if self
            .last_bounds
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return;
        }
        self.last_bounds = Some(now);
        // 沿用显示器轮询，不增加常驻计时器。静态卡片在系统切换和睡眠恢复后同样失效。
        self.app_light = theme::is_apps_light_theme();
        let next = widgets::base_light(&self.config.theme_mode, self.app_light, self.light_override, unsafe { GetLocalTime() }.wHour);
        self.dirty |= self.widget_light != next;
        self.widget_light = next;
        let editing = desktop_layout::editing();
        if editing != self.editing {
            self.editing = editing;
            if editing {
                self.cancel_gesture();
                self.hide_canvases();
            }
            self.dirty = true;
        }

        let monitors = lumi_core::display::monitors();
        if monitors.is_empty() {
            return;
        }

        let switches = self.config.slots();
        let particle_mon_idx = if self.active_particles() != "off" {
            select_monitor_index(&monitors, &self.config.monitor)
        } else {
            None
        };

        let mut needed = vec![false; monitors.len()];
        if force_all_monitors {
            needed.fill(true);
        } else {
            if self.config.enabled {
                for (i, &on) in switches.iter().enumerate() {
                    if on && let Some(m_idx) = self.config.card_monitor_index(i, &monitors) {
                        needed[m_idx] = true;
                    }
                }
            }
            if let Some(p_idx) = particle_mon_idx {
                needed[p_idx] = true;
            }
        }

        // 移除不再需要的显示器画布，按需释放显存
        let wanted_names: Vec<&str> = monitors
            .iter()
            .enumerate()
            .filter(|(idx, _)| needed[*idx])
            .map(|(_, m)| m.name.as_str())
            .collect();
        let prev_len = self.canvases.len();
        self.canvases.retain(|c| {
            wanted_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&c.name))
        });
        if self.canvases.len() != prev_len {
            if !matches!(self.interaction, Interaction::None) {
                self.cancel_gesture();
            }
            // 拔屏后幸存画布的几何可能不变，但组件归属已改变。
            for canvas in &mut self.canvases {
                canvas.layout_size = None;
            }
            self.dirty = true;
        }

        for (m_idx, monitor) in monitors.iter().enumerate() {
            if !needed[m_idx] {
                continue;
            }
            let bounds = if self.config.enabled {
                monitor.work
            } else {
                monitor.area
            };
            let blocks = if self.config.enabled && self.config.avoid {
                desktop_layout::obstacles(bounds, monitor.dpi)
            } else {
                vec![]
            };
            if let Some(existing) = self
                .canvases
                .iter_mut()
                .find(|c| c.name.eq_ignore_ascii_case(&monitor.name))
            {
                if existing.work == bounds
                    && existing.full == monitor.area
                    && existing.dpi == monitor.dpi
                {
                    let target = particle_mon_idx == Some(m_idx);
                    if existing.particle_target != target {
                        existing.particle_target = target;
                        self.dirty = true;
                    }
                    if existing.blocks != blocks {
                        existing.blocks = blocks;
                        existing.layout_size = None;
                        self.dirty = true;
                    }
                    continue;
                }
                // 显示器几何或 DPI 变化时重建该屏画布
                self.cancel_gesture();
                self.canvases
                    .retain(|c| !c.name.eq_ignore_ascii_case(&monitor.name));
            }
            match OverlayWindow::new_interactive_desktop(host, bounds) {
                Ok(win) => {
                    // 延迟到首帧绘制完成后再调整 Z-order 并显示，避免建窗瞬间闪出白框。
                    self.canvases.push(MonitorCanvas {
                        name: monitor.name.clone(),
                        work: bounds,
                        viewport: bounds,
                        full: monitor.area,
                        dpi: monitor.dpi,
                        window: win,
                        particle_target: particle_mon_idx == Some(m_idx),
                        blocks,
                        layout_size: None,
                        positions: [Area::default(); desktop_layout::CAPACITY],
                        action_hits: Vec::new(),
                        hit_regions: Vec::new(),
                        passthrough: false,
                        visible: false,
                    });
                    self.dirty = true;
                }
                Err(err) => {
                    eprintln!(
                        "Unable to create desktop widgets overlay on {}: {err}",
                        monitor.name
                    );
                }
            }
        }
        self.monitors = monitors;
    }

    fn recompute_layouts(&mut self) {
        let monitors = &self.monitors;
        if monitors.is_empty() {
            return;
        }
        let switches = self.config.slots();
        let dragging_idx = match &self.interaction {
            Interaction::Dragging { index, .. } => Some(*index),
            _ => None,
        };
        let resizing = match &self.interaction {
            Interaction::Resizing {
                index,
                current_scale,
                ..
            } => Some((*index, *current_scale)),
            _ => None,
        };
        let mut effective_cfg = self.config.clone();
        if let Some((idx, scale)) = resizing {
            if idx == 0 {
                effective_cfg.clock_scale = scale;
            } else {
                effective_cfg.card_mut(idx).scale = scale;
            }
        }

        for canvas in &mut self.canvases {
            let screen = canvas.screen_dip();
            let mut mask = [false; desktop_layout::CAPACITY];
            if effective_cfg.enabled {
                for (i, &on) in switches.iter().enumerate() {
                    if !on || dragging_idx == Some(i) {
                        continue;
                    }
                    if let Some(m_idx) = effective_cfg.card_monitor_index(i, monitors)
                        && monitors[m_idx].name.eq_ignore_ascii_case(&canvas.name)
                    {
                        mask[i] = true;
                    }
                }
            }
            let mut positions =
                desktop_layout::layout_slots(&effective_cfg, screen, &canvas.blocks, mask);
            if let Interaction::Dragging {
                index,
                target_monitor,
                target_area,
                ..
            } = &self.interaction
                && target_monitor.eq_ignore_ascii_case(&canvas.name)
            {
                positions[*index] = *target_area;
            }
            canvas.positions = positions;
            canvas.layout_size = Some(screen);
            let pill_visible: [bool; desktop_layout::CAPACITY] =
                std::array::from_fn(|i| self.chrome_hover[i].shown);
            canvas.sync_hit_regions(&effective_cfg, dragging_idx.is_some(), &pill_visible);
        }
    }

    fn advance_particles(&mut self, now: Instant) -> bool {
        let elapsed = self
            .last_particle_frame
            .map_or(Duration::from_millis(33), |last| {
                now.saturating_duration_since(last)
            });
        if elapsed < Duration::from_millis(28) {
            return false;
        }
        let Some(target) = self.canvases.iter().find(|c| c.particle_target) else {
            return false;
        };
        let [w, h] = target.screen_dip();
        self.ensure_particles(w, h);
        self.step_particles(elapsed.as_secs_f32().clamp(0.01, 0.08), w, h);
        self.last_particle_frame = Some(now);
        true
    }

    fn ensure_particles(&mut self, width: f32, height: f32) {
        let mode = self.active_particles();
        if mode == "off" {
            self.particles.clear();
            return;
        }
        let target_count = match mode {
            "rain" => 44,
            "snow" => 36,
            "sakura" => 24,
            _ => 22,
        };
        if self.particles.len() != target_count {
            self.particles = (0..target_count)
                .map(|i| {
                    let seed = (i as f32 + 1.0) * 0.618_034;
                    let fx = (seed * 17.3).fract();
                    let fy = (seed * 31.7).fract();
                    Particle {
                        x: fx * width.max(640.0),
                        y: fy * height.max(480.0),
                        vx: match mode {
                            "rain" => -42.0,
                            "sakura" => 18.0 + (seed * 13.0).fract() * 20.0,
                            "snow" => -8.0 + (seed * 19.0).fract() * 16.0,
                            _ => -10.0 + (seed * 23.0).fract() * 20.0,
                        },
                        vy: match mode {
                            "rain" => 420.0 + (seed * 29.0).fract() * 240.0,
                            "snow" => 26.0 + (seed * 11.0).fract() * 30.0,
                            "sakura" => 32.0 + (seed * 17.0).fract() * 26.0,
                            _ => -8.0 + (seed * 7.0).fract() * 16.0,
                        },
                        size: match mode {
                            "rain" => 1.2,
                            "snow" => 2.2 + (seed * 9.0).fract() * 2.5,
                            "sakura" => 3.5 + (seed * 7.0).fract() * 3.0,
                            _ => 2.0 + (seed * 5.0).fract() * 2.4,
                        },
                        phase: seed * std::f32::consts::TAU,
                    }
                })
                .collect();
        }
    }

    fn step_particles(&mut self, dt: f32, width: f32, height: f32) {
        let mode = self.active_particles();
        if mode == "off" || self.particles.is_empty() {
            return;
        }
        for p in &mut self.particles {
            p.phase = (p.phase + dt * 1.4) % std::f32::consts::TAU;
            let sway = match mode {
                "snow" | "sakura" => p.phase.sin() * 14.0,
                "fireflies" => p.phase.cos() * 12.0,
                _ => 0.0,
            };
            p.x += (p.vx + sway) * dt;
            p.y += p.vy * dt;
            if p.y > height + 16.0 {
                p.y = -12.0;
                p.x = (p.x + width * 0.37) % width.max(1.0);
            } else if p.y < -16.0 {
                p.y = height + 12.0;
            }
            if p.x > width + 16.0 {
                p.x = -12.0;
            } else if p.x < -16.0 {
                p.x = width + 12.0;
            }
        }
    }

    fn poll_system_metrics(&mut self, now: Instant) {
        if !self.config.enabled || !self.config.shows(2) {
            return;
        }
        if self
            .last_sys_poll
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(2))
        {
            return;
        }
        self.last_sys_poll = Some(now);
        if let Some((idle, total)) = read_cpu_times() {
            if self.prev_cpu_total > 0 && total > self.prev_cpu_total {
                let d_total = (total - self.prev_cpu_total) as f32;
                let d_idle = idle.saturating_sub(self.prev_cpu_idle) as f32;
                self.cpu_pct = ((1.0 - d_idle / d_total) * 100.0).clamp(0.0, 100.0);
            }
            self.prev_cpu_idle = idle;
            self.prev_cpu_total = total;
        }
        self.mem_pct = read_memory_load_pct();
        if self.cpu_pct.is_finite() {
            if self.cpu_history.len() >= HISTORY_CAP {
                self.cpu_history.remove(0);
            }
            self.cpu_history.push(self.cpu_pct);
        }
        if self.mem_pct.is_finite() {
            if self.mem_history.len() >= HISTORY_CAP {
                self.mem_history.remove(0);
            }
            self.mem_history.push(self.mem_pct);
        }
        self.dirty = true;
    }

    fn poll_mixer_sessions(&mut self, now: Instant) {
        if !self.config.enabled || !self.config.shows(desktop_layout::MIXER_WIDGET_INDEX) {
            return;
        }
        if let Some(rx) = self.mixer_rx.as_ref() {
            match rx.try_recv() {
                Ok(sessions) => {
                    self.mixer_rx = None;
                    self.mixer_poll_in_flight = false;
                    if self.mixer_sessions != sessions {
                        self.mixer_sessions = sessions;
                        self.dirty = true;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.mixer_rx = None;
                    self.mixer_poll_in_flight = false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.mixer_poll_in_flight {
            return;
        }
        if self
            .last_mixer_poll
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(2))
        {
            return;
        }
        self.last_mixer_poll = Some(now);
        self.mixer_poll_in_flight = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.mixer_rx = Some(rx);
        let audio_config = self.audio_config.clone();
        let _ = std::thread::Builder::new()
            .name("lumi-widget-mixer".into())
            .spawn(move || {
                let render =
                    lumi_audio::list_endpoints(lumi_audio::AudioFlow::Render, &audio_config)
                        .unwrap_or_default();
                let capture =
                    lumi_audio::list_endpoints(lumi_audio::AudioFlow::Capture, &audio_config)
                        .unwrap_or_default();
                let sessions = build_audio_endpoint_snapshots(render, capture);
                let _ = tx.send(sessions);
            });
    }

    fn poll_mail_summary(&mut self, now: Instant) {
        if !self.config.enabled || !self.config.shows(desktop_layout::MAIL_WIDGET_INDEX) {
            return;
        }
        if let Some(rx) = self.mail_rx.as_ref() {
            match rx.try_recv() {
                Ok(Some(snapshot)) => {
                    self.mail_rx = None;
                    self.mail_poll_in_flight = false;
                    if self.mail.as_ref() != Some(&snapshot) {
                        self.mail = Some(snapshot);
                        self.dirty = true;
                    }
                }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.mail_rx = None;
                    self.mail_poll_in_flight = false;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        if self.mail.is_some() || self.mail_poll_in_flight {
            return;
        }
        if self
            .last_mail_poll
            .is_some_and(|t| now.duration_since(t) < Duration::from_secs(30))
        {
            return;
        }
        self.last_mail_poll = Some(now);
        self.mail_poll_in_flight = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.mail_rx = Some(rx);
        let _ = std::thread::Builder::new()
            .name("lumi-widget-mail-summary".into())
            .spawn(move || {
                let _ = tx.send(load_cached_mail_summary());
            });
    }
    fn pointer(&self) -> Option<(usize, ChromeHit, bool)> {
        if self.canvases.is_empty() {
            return None;
        }
        let mut pt = POINT::default();
        // SAFETY: 指针写入本地 POINT，返回的 HWND 仅用于当前命中检查。
        unsafe {
            GetCursorPos(&mut pt).ok()?;
            let root = GetAncestor(WindowFromPoint(pt), GA_ROOT);
            for (c_idx, canvas) in self.canvases.iter().enumerate() {
                if pt.x < canvas.work.left
                    || pt.x >= canvas.work.right
                    || pt.y < canvas.work.top
                    || pt.y >= canvas.work.bottom
                {
                    continue;
                }
                let on_this_layer = root == canvas.window.hwnd()
                    || is_desktop_shell_class(root)
                    || is_window_below(canvas.window.hwnd(), root);
                if !on_this_layer {
                    return None;
                }
                let [x, y] = canvas.screen_to_dip(pt);
                let screen = canvas.screen_dip();
                for i in (0..desktop_layout::CAPACITY).rev() {
                    let area = canvas.positions[i];
                    if area.w <= 0.0 || area.h <= 0.0 {
                        continue;
                    }
                    let chrome = ChromeLayout::for_card(area, screen);
                    // 悬停只负责发现控件，正文仍透传给桌面。
                    let hit = chrome.hit_test(
                        i,
                        area,
                        self.config.card(i).locked,
                        self.chrome_hover[i].shown,
                        x,
                        y,
                    );
                    if hit.is_none() && chrome::point_in_area(area, x, y) {
                        return Some((c_idx, ChromeHit::Card(i), false));
                    }
                    if let Some(hit) = hit {
                        let pressed = GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
                        return Some((c_idx, hit, pressed));
                    }
                }
            }
        }
        None
    }

    fn hit_in_canvas(&self, canvas_idx: usize, pt: POINT) -> Option<ChromeHit> {
        let canvas = self.canvases.get(canvas_idx)?;
        let [x, y] = canvas.screen_to_dip(pt);
        let screen = canvas.screen_dip();
        for i in (0..desktop_layout::CAPACITY).rev() {
            let area = canvas.positions[i];
            if area.w <= 0.0 || area.h <= 0.0 {
                continue;
            }
            let chrome = ChromeLayout::for_card(area, screen);
            if let Some(hit) = chrome.hit_test(
                i,
                area,
                self.config.card(i).locked,
                self.chrome_hover[i].shown,
                x,
                y,
            ) {
                return Some(hit);
            }
        }
        None
    }

    fn action_hit_in_canvas(&self, canvas_idx: usize, pt: POINT) -> Option<(usize, String)> {
        let canvas = self.canvases.get(canvas_idx)?;
        let [x, y] = canvas.screen_to_dip(pt);
        for hit in canvas.action_hits.iter().rev() {
            let area = canvas.positions[hit.slot];
            if area.w > 0.0 && area.h > 0.0 && chrome::point_in_area(hit.area_dip, x, y) {
                return Some((hit.slot, hit.action_id.clone()));
            }
        }
        None
    }

    fn handle_widget_action(
        &mut self,
        slot: usize,
        action_id: &str,
        click_ratio_x: Option<f32>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        if action_id == "todo.toggle_hide_done" {
            if slot < self.config.slot_count() {
                let card = self.config.card_mut(slot);
                card.hide_done = !card.hide_done;
                self.dirty = true;
                self.render();
                self.persist_config(ctx);
            }
            return;
        }
        if let Some(idx_str) = action_id.strip_prefix("todo.toggle:") {
            if let Ok(idx) = idx_str.parse::<usize>() {
                let toggled = if slot < desktop_layout::COUNT {
                    self.config.todos.get_mut(idx).map(|t| {
                        t.done = !t.done;
                    })
                } else {
                    self.config
                        .instances
                        .get_mut(slot - desktop_layout::COUNT)
                        .and_then(|inst| inst.todos.get_mut(idx))
                        .map(|t| {
                            t.done = !t.done;
                        })
                };
                if toggled.is_some() {
                    self.dirty = true;
                    self.render();
                    self.persist_config(ctx);
                }
            }
            return;
        }
        match action_id {
            "countdown.prev" | "countdown.next" => {
                if slot < desktop_layout::COUNT {
                    let delta = if action_id == "countdown.next" { 1 } else { -1 };
                    if self.config.step_active_countdown(delta) {
                        self.dirty = true;
                        self.render();
                        self.persist_config(ctx);
                    }
                }
            }
            "music.toggle" => ctx.emit(LumiEvent::MediaControl(MediaControlCommand::TogglePlayPause)),
            "music.prev" => ctx.emit(LumiEvent::MediaControl(MediaControlCommand::Previous)),
            "music.next" => ctx.emit(LumiEvent::MediaControl(MediaControlCommand::Next)),
            "calendar.prev_month" => {
                if slot < desktop_layout::CAPACITY {
                    self.calendar_month_offset[slot] =
                        self.calendar_month_offset[slot].saturating_sub(1);
                    self.dirty = true;
                    self.render();
                }
            }
            "calendar.next_month" => {
                if slot < desktop_layout::CAPACITY {
                    self.calendar_month_offset[slot] =
                        self.calendar_month_offset[slot].saturating_add(1);
                    self.dirty = true;
                    self.render();
                }
            }
            "calendar.today" => {
                if slot < desktop_layout::CAPACITY && self.calendar_month_offset[slot] != 0 {
                    self.calendar_month_offset[slot] = 0;
                    self.dirty = true;
                    self.render();
                }
            }
            "companion.open_chat" => ctx.emit(LumiEvent::OpenCompanionChat),
            "focus.toggle" => {
                if self.focus_remaining_secs == 0 {
                    let mins = self.config.focus_minutes.max(1);
                    self.focus_remaining_secs = mins.saturating_mul(60);
                }
                self.focus_running = !self.focus_running;
                self.focus_last_tick = self.focus_running.then(Instant::now);
                self.dirty = true;
                self.render();
            }
            id if id.starts_with("focus.preset:") => {
                if let Ok(mins) = id["focus.preset:".len()..].parse::<u32>()
                    && matches!(mins, 15 | 25 | 45)
                {
                    self.config.focus_minutes = mins;
                    self.focus_remaining_secs = mins.saturating_mul(60);
                    self.focus_is_break = false;
                    self.focus_last_tick = self.focus_running.then(Instant::now);
                    self.dirty = true;
                    self.render();
                    self.persist_config(ctx);
                }
            }
            "water.add_250" => {
                let today = {
                    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
                    format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay)
                };
                if self.config.water_date != today {
                    self.config.water_ml = 0;
                    self.config.water_date = today;
                }
                self.config.water_ml = self.config.water_ml.saturating_add(250);
                self.dirty = true;
                self.render();
                self.persist_config(ctx);
            }
            id if id.starts_with("lyrics.seek:") => {
                if self.lyrics_clock.can_seek && let Ok(ms) = id["lyrics.seek:".len()..].parse::<u64>() {
                    ctx.emit(LumiEvent::MediaControl(MediaControlCommand::Seek(
                        self.lyrics_clock.target(ms as f64 / 1000.0, self.lyrics_prefs.offset_ms),
                    )));
                }
            }
            "aiquota.cycle" => {
                let len = self.ai_quota_platforms.len();
                if slot < desktop_layout::CAPACITY && len > 0 {
                    self.ai_quota_active_idx[slot] = (self.ai_quota_active_idx[slot] + 1) % len;
                    self.ai_quota_overview[slot] = false;
                    self.dirty = true;
                    self.render();
                }
            }
            "aiquota.toggle_overview" => {
                if slot < desktop_layout::CAPACITY {
                    self.ai_quota_overview[slot] = !self.ai_quota_overview[slot];
                    self.dirty = true;
                    self.render();
                }
            }
            "aiquota.prev" | "aiquota.next" => {
                let len = self.ai_quota_platforms.len();
                if slot < desktop_layout::CAPACITY && len > 0 {
                    let cur = self.ai_quota_active_idx[slot] % len;
                    self.ai_quota_active_idx[slot] = if action_id == "aiquota.next" {
                        (cur + 1) % len
                    } else {
                        (cur + len - 1) % len
                    };
                    self.ai_quota_overview[slot] = false;
                    self.dirty = true;
                    self.render();
                }
            }
            id if id.starts_with("aiquota.select:") => {
                let len = self.ai_quota_platforms.len();
                if slot < desktop_layout::CAPACITY
                    && let Ok(idx) = id["aiquota.select:".len()..].parse::<usize>()
                    && idx < len
                {
                    self.ai_quota_active_idx[slot] = idx;
                    self.ai_quota_overview[slot] = false;
                    self.dirty = true;
                    self.render();
                }
            }
            "parcel.cycle" => {
                let len = self.parcel_items.len();
                if slot < desktop_layout::CAPACITY && len > 0 {
                    self.parcel_active_idx[slot] = (self.parcel_active_idx[slot] + 1) % len;
                    self.parcel_list_mode[slot] = false;
                    self.dirty = true;
                    self.render();
                }
            }
            "parcel.toggle_list" => {
                if slot < desktop_layout::CAPACITY {
                    self.parcel_list_mode[slot] = !self.parcel_list_mode[slot];
                    self.dirty = true;
                    self.render();
                }
            }
            id if id.starts_with("parcel.select:") => {
                let len = self.parcel_items.len();
                if slot < desktop_layout::CAPACITY
                    && let Ok(idx) = id["parcel.select:".len()..].parse::<usize>()
                    && idx < len
                {
                    self.parcel_active_idx[slot] = idx;
                    self.parcel_list_mode[slot] = false;
                    self.dirty = true;
                    self.render();
                }
            }
            id if id.starts_with("parcel.carrier_cycle:") => {
                let target = &id["parcel.carrier_cycle:".len()..];
                if slot < desktop_layout::CAPACITY && !self.parcel_items.is_empty() {
                    let group: Vec<usize> = self
                        .parcel_items
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| p.carrier_short == target)
                        .map(|(i, _)| i)
                        .collect();
                    if !group.is_empty() {
                        let cur = self.parcel_active_idx[slot];
                        let next = match group.iter().position(|&i| i == cur) {
                            Some(pos) => group[(pos + 1) % group.len()],
                            None => group[0],
                        };
                        self.parcel_active_idx[slot] = next;
                        self.parcel_list_mode[slot] = false;
                        self.dirty = true;
                        self.render();
                    }
                }
            }
            "parcel.same_carrier_prev" | "parcel.same_carrier_next" => {
                let len = self.parcel_items.len();
                if slot < desktop_layout::CAPACITY && len > 0 {
                    let cur = self.parcel_active_idx[slot] % len;
                    let cur_short = &self.parcel_items[cur].carrier_short;
                    let group: Vec<usize> = self
                        .parcel_items
                        .iter()
                        .enumerate()
                        .filter(|(_, p)| &p.carrier_short == cur_short)
                        .map(|(i, _)| i)
                        .collect();
                    if !group.is_empty() {
                        let pos = group.iter().position(|&i| i == cur).unwrap_or(0);
                        let g_len = group.len();
                        self.parcel_active_idx[slot] = if action_id == "parcel.same_carrier_next" {
                            group[(pos + 1) % g_len]
                        } else {
                            group[(pos + g_len - 1) % g_len]
                        };
                        self.parcel_list_mode[slot] = false;
                        self.dirty = true;
                        self.render();
                    }
                }
            }
            id if id.starts_with("parcel.filter:") => {
                let short = &id["parcel.filter:".len()..];
                if slot < desktop_layout::CAPACITY {
                    self.parcel_carrier_filter[slot] = short.to_string();
                    self.dirty = true;
                    self.render();
                }
            }
            "mail.open" => {
                crate::host::panels::open_panel(crate::modules::mail::TITLE, "--mail");
            }
            id if id.starts_with("mixer.mute:") => {
                let key = &id["mixer.mute:".len()..];
                if let Some(idx) = find_mixer_session_index(&self.mixer_sessions, key) {
                    let target_id = self.mixer_sessions[idx].id.clone();
                    let next_muted = !self.mixer_sessions[idx].muted;
                    self.mixer_sessions[idx].muted = next_muted;
                    self.dirty = true;
                    self.render();
                    if !target_id.trim().is_empty() {
                        let _ = std::thread::Builder::new()
                            .name("lumi-mixer-mute".into())
                            .spawn(move || {
                                if let Err(error) = lumi_audio::set_mute(&target_id, next_muted) {
                                    eprintln!("Lumi: 切换音频设备静音失败：{error}");
                                }
                            });
                    }
                }
            }
            id if id.starts_with("mixer.adjust:") => {
                let key = &id["mixer.adjust:".len()..];
                if let Some(idx) = find_mixer_session_index(&self.mixer_sessions, key)
                    && let Some(ratio) = click_ratio_x
                {
                    let volume = ratio.clamp(0.0, 1.0);
                    let target_id = self.mixer_sessions[idx].id.clone();
                    let unmute = volume > 0.0 && self.mixer_sessions[idx].muted;
                    self.mixer_sessions[idx].volume = volume;
                    if unmute {
                        self.mixer_sessions[idx].muted = false;
                    }
                    self.dirty = true;
                    self.render();
                    if !target_id.trim().is_empty() {
                        let _ = std::thread::Builder::new()
                            .name("lumi-mixer-volume".into())
                            .spawn(move || {
                                if let Err(error) = lumi_audio::set_volume(&target_id, volume) {
                                    eprintln!("Lumi: 调节音频设备音量失败：{error}");
                                } else if unmute {
                                    let _ = lumi_audio::set_mute(&target_id, false);
                                }
                            });
                    }
                }
            }
            _ => {}
        }
    }

    fn find_canvas_for_screen_point(&self, pt: POINT) -> Option<usize> {
        if let Some(idx) = self.canvases.iter().position(|c| {
            pt.x >= c.work.left && pt.x < c.work.right && pt.y >= c.work.top && pt.y < c.work.bottom
        }) {
            return Some(idx);
        }
        // 光标位于任务栏或双屏缝隙时，吸附到距离最近的显示器工作区
        self.canvases
            .iter()
            .enumerate()
            .min_by_key(|(_, c)| {
                let dx = if pt.x < c.work.left {
                    c.work.left - pt.x
                } else if pt.x > c.work.right {
                    pt.x - c.work.right
                } else {
                    0
                };
                let dy = if pt.y < c.work.top {
                    c.work.top - pt.y
                } else if pt.y > c.work.bottom {
                    pt.y - c.work.bottom
                } else {
                    0
                };
                (dx as i64) * (dx as i64) + (dy as i64) * (dy as i64)
            })
            .map(|(i, _)| i)
    }

    fn cancel_gesture(&mut self) {
        self.interaction = Interaction::None;
        self.last_resize_click = None;
        self.last_bounds = None;
        for c in &mut self.canvases {
            c.layout_size = None;
        }
        // 只释放本模块拥有的捕获，不能取消其他窗口正在进行的操作。
        unsafe {
            let captured = GetCapture();
            if self.canvases.iter().any(|c| c.window.hwnd() == captured) {
                let _ = ReleaseCapture();
            }
        }
    }

    fn escape_gesture(&mut self, host: HWND) -> bool {
        if matches!(self.interaction, Interaction::None)
            || unsafe { GetAsyncKeyState(VK_ESCAPE.0 as i32) } >= 0
        {
            return false;
        }
        self.cancel_gesture();
        self.ensure_windows(host, false);
        self.render();
        true
    }

    fn update_gesture(&mut self, c_idx: usize, screen_pt: POINT, preview: bool) {
        match self.interaction.clone() {
            Interaction::Dragging {
                index,
                grab_ratio,
                start_screen_pt,
                moved,
                ..
            } => {
                let dist = (screen_pt.x - start_screen_pt.x).abs()
                    + (screen_pt.y - start_screen_pt.y).abs();
                // 在点击容差内不移动卡片，避免触碰边缘就吸附或跳屏。
                if !moved && dist <= 3 {
                    return;
                }
                let Some(target_idx) = self.find_canvas_for_screen_point(screen_pt) else {
                    return;
                };
                let target_canvas = &self.canvases[target_idx];
                let screen = target_canvas.screen_dip();
                let [mx, my] = target_canvas.screen_to_dip(screen_pt);
                let [bw, bh] = self.config.base_size(index);
                let scale = self
                    .config
                    .scale(index)
                    .min((screen[0] - 12.0).max(0.0) / bw)
                    .min((screen[1] - 12.0).max(0.0) / bh);
                let (w, h) = (bw * scale, bh * scale);
                let candidate = Area {
                    x: mx - w * grab_ratio[0],
                    y: my - h * grab_ratio[1],
                    w,
                    h,
                };
                let alt_held = unsafe { GetAsyncKeyState(VK_MENU.0 as i32) < 0 };
                let peers: Vec<Area> = target_canvas
                    .positions
                    .iter()
                    .enumerate()
                    .filter(|(i, a)| *i != index && a.w > 0.0 && a.h > 0.0)
                    .map(|(_, a)| *a)
                    .collect();
                let snapped = desktop_layout::snap_area(
                    candidate,
                    screen,
                    &peers,
                    if alt_held {
                        0.0
                    } else {
                        desktop_layout::SNAP_THRESHOLD
                    },
                );
                if let Interaction::Dragging {
                    target_area,
                    target_monitor,
                    moved: true,
                    ..
                } = &self.interaction
                    && *target_area == snapped
                    && target_monitor == &target_canvas.name
                {
                    return;
                }
                let target_monitor_name = target_canvas.name.clone();
                self.interaction = Interaction::Dragging {
                    index,
                    grab_ratio,
                    start_screen_pt,
                    target_monitor: target_monitor_name,
                    target_area: snapped,
                    moved: true,
                };
                Self::set_hover_cursor(Some(ChromeHit::Card(index)));
                // render 在手势期间已重新排版，松手只绘制一次最终状态。
                if preview {
                    self.render();
                }
            }
            Interaction::Resizing {
                index,
                monitor_name,
                anchor_dip,
                start_diag,
                start_scale,
                current_scale,
            } => {
                if let Some(canvas) = self
                    .canvases
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&monitor_name))
                {
                    let [mx, my] = canvas.screen_to_dip(screen_pt);
                    let diag = ((mx - anchor_dip[0]).max(24.0).powi(2)
                        + (my - anchor_dip[1]).max(24.0).powi(2))
                    .sqrt();
                    let raw = (start_scale as f32 * (diag / start_diag)).round() as i32;
                    let next = if (97..=103).contains(&raw) {
                        100
                    } else {
                        raw.clamp(60, 180) as u32
                    };
                    if current_scale != next {
                        self.interaction = Interaction::Resizing {
                            index,
                            monitor_name,
                            anchor_dip,
                            start_diag,
                            start_scale,
                            current_scale: next,
                        };
                        if preview {
                            self.render();
                        }
                    }
                }
                Self::set_hover_cursor(Some(ChromeHit::Resize(index)));
            }
            Interaction::PressedButton { hit } => {
                Self::set_hover_cursor(Some(hit));
            }
            Interaction::PressedAction { .. } => {
                Self::set_hover_cursor(Some(ChromeHit::Settings(0)));
            }
            Interaction::None => {
                let hit = self.hit_in_canvas(c_idx, screen_pt);
                let action_hit = if matches!(
                    hit,
                    Some(
                        ChromeHit::Settings(_)
                            | ChromeHit::Lock(_)
                            | ChromeHit::Close(_)
                            | ChromeHit::Resize(_)
                    )
                ) {
                    None
                } else {
                    self.action_hit_in_canvas(c_idx, screen_pt)
                };
                if action_hit.is_some() {
                    Self::set_hover_cursor(Some(ChromeHit::Settings(0)));
                } else {
                    Self::set_hover_cursor(hit);
                }
                let next_pointer = if hit.is_some() || action_hit.is_some() {
                    Some((c_idx, self.canvases[c_idx].screen_to_dip(screen_pt)))
                } else {
                    None
                };
                let pointer_moved = match (self.hover_pointer, next_pointer) {
                    (Some((pc, [px, py])), Some((nc, [nx, ny]))) => {
                        pc != nc || (px - nx).abs() >= 3.0 || (py - ny).abs() >= 3.0
                    }
                    (a, b) => a != b,
                };
                if hit != self.hovered_hit || action_hit != self.hovered_action || pointer_moved {
                    self.hovered_hit = hit;
                    self.hovered_action = action_hit;
                    self.hover_pointer = next_pointer;
                    self.dirty = true;
                    self.render();
                }
            }
        }
    }

    fn persist_config(&self, ctx: &mut RuntimeContext<'_>) {
        ctx.emit(LumiEvent::DesktopWidgetsUpdated(Box::new(
            self.config.clone(),
        )));
    }

    fn open_panel_for(&self, index: usize) {
        for canvas in &self.canvases {
            let area = canvas.positions[index];
            if area.w > 0.0 && area.h > 0.0 {
                let anchor = canvas.dip_to_screen(area.x + area.w, area.y);
                crate::host::panels::open_widget_panel(index, anchor.x, anchor.y);
                return;
            }
        }
        crate::host::panels::open_widget_panel(index, 0, 0);
    }

    fn set_hover_cursor(hit: Option<ChromeHit>) {
        let id = match hit {
            Some(ChromeHit::Settings(_) | ChromeHit::Lock(_) | ChromeHit::Close(_)) => IDC_HAND,
            Some(ChromeHit::Resize(_)) => IDC_SIZENWSE,
            Some(ChromeHit::Card(_)) => IDC_SIZEALL,
            None => IDC_ARROW,
        };
        unsafe {
            if let Ok(cursor) = LoadCursorW(None, id) {
                SetCursor(cursor);
            }
        }
    }

    fn render(&mut self) {
        self.render_layers(false);
    }

    fn render_layers(&mut self, particles_only: bool) {
        if self.editing || self.canvases.is_empty() || (self.fullscreen && self.config.fullscreen_pause) {
            return;
        }
        if self.device.is_none() {
            match Device::new() {
                Ok(dev) => self.device = Some(dev),
                Err(_) => return,
            }
        }
        if self.canvases.iter().any(|c| c.layout_size.is_none())
            || !matches!(self.interaction, Interaction::None)
        {
            self.recompute_layouts();
        }

        let light = self.light_override.unwrap_or(self.app_light);
        let widget_light = widgets::base_light(&self.config.theme_mode, self.app_light, self.light_override, unsafe { GetLocalTime() }.wHour);
        let weather = self.weather.as_ref();
        let devices = &self.devices;
        let companion = &self.companion;
        let mut cfg = std::borrow::Cow::Borrowed(&self.config);
        if let Interaction::Resizing {
            index,
            current_scale,
            ..
        } = &self.interaction
        {
            let cfg = cfg.to_mut();
            if *index == 0 {
                cfg.clock_scale = *current_scale;
            } else {
                cfg.card_mut(*index).scale = *current_scale;
            }
        }
        let media = self.media.as_ref();
        let media_progress = self.media_progress;
        let media_spin_rad = self.media_spin_rad;
        let lyrics_ref = self.lyrics.as_deref().filter(|l| !l.lines.is_empty());
        let now = Instant::now();
        let lyrics_dt = if !particles_only && cfg.shows(desktop_layout::LYRICS_WIDGET_INDEX) {
            self.lyrics_frame.replace(now).map_or(0.016, |last| {
                now.saturating_duration_since(last).as_secs_f32().min(0.05)
            })
        } else {
            0.0
        };
        let browsing = self
            .lyrics_browse
            .and_then(|(i, _)| lyrics_ref?.lines.get(i));
        let lyrics_pos = browsing.map_or_else(
            || self.lyrics_clock.display_with_lyrics(lyrics_ref, now, self.lyrics_prefs.offset_ms),
            |line| line.t,
        );
        let lyrics_prefs = &self.lyrics_prefs;
        let lyrics_elapsed_secs = self.lyrics_started_at.elapsed().as_secs_f32();
        let spectrum = self.spectrum;
        let cpu_pct = self.cpu_pct;
        let mem_pct = self.mem_pct;
        let cpu_history = &self.cpu_history;
        let mem_history = &self.mem_history;
        let calendar_offsets = self.calendar_month_offset;
        let particle_mode = self.active_particles();
        let particles = &self.particles;
        if !particles_only {
            self.lyrics_animating = false;
        }
        let lyrics_animating = &mut self.lyrics_animating;
        let lyrics_engines = &mut self.lyrics_engines;
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let motion = self.motion;
        let chrome_alpha = self.chrome_alpha;
        let pill_visible: [bool; desktop_layout::CAPACITY] =
            std::array::from_fn(|i| self.chrome_hover[i].shown);
        let hovered_hit = self.hovered_hit;
        let dragging_idx = match &self.interaction {
            Interaction::Dragging { index, .. } => Some(*index),
            _ => None,
        };
        let resizing_idx = match &self.interaction {
            Interaction::Resizing { index, .. } => Some(*index),
            _ => None,
        };
        let glass_intensity = self.glass_intensity;
        let hover_pointer = self.hover_pointer;
        let system_reduced_motion = widgets::motion::system_prefers_reduced_motion();
        let focus_snapshot = widgets::FocusWidgetSnapshot {
            task: self.config.focus_task.clone(),
            total_seconds: self.config.focus_minutes.max(1).saturating_mul(60),
            remaining_seconds: self.focus_remaining_secs,
            running: self.focus_running,
            is_break: self.focus_is_break,
        };
        let ai_quota_platforms = &self.ai_quota_platforms;
        let ai_quota_active_idx = self.ai_quota_active_idx;
        let ai_quota_overview = self.ai_quota_overview;
        let mixer_sessions = self.mixer_sessions.as_slice();
        let parcel_items = &self.parcel_items;
        let parcel_active_idx = self.parcel_active_idx;
        let parcel_carrier_filter = &self.parcel_carrier_filter;
        let parcel_list_mode = self.parcel_list_mode;
        let mail_ref = self.mail.as_ref();
        let visible = !self.editing && !(self.fullscreen && self.config.fullscreen_pause);

        let Some(device) = self.device.as_ref() else {
            return;
        };

        for (canvas_idx, canvas_item) in self.canvases.iter_mut().enumerate() {
            if particles_only && !canvas_item.particle_target {
                continue;
            }
            let monitor_area = canvas_item.work;
            let monitor_full = if canvas_item.full.right > canvas_item.full.left {
                canvas_item.full
            } else {
                canvas_item.work
            };
            let dpi = canvas_item.window.dpi();
            let _scope = lumi_render::wallpaper::monitor_scope(monitor_full, canvas_item.dpi);
            let dip_factor = 96.0 / dpi.max(1) as f32;
            let monitor_size = [
                ((monitor_full.right - monitor_full.left) as f32 * dip_factor).max(1.0),
                ((monitor_full.bottom - monitor_full.top) as f32 * dip_factor).max(1.0),
            ];
            let work_offset = [
                (monitor_area.left - monitor_full.left) as f32 * dip_factor,
                (monitor_area.top - monitor_full.top) as f32 * dip_factor,
            ];
            let draw_particles_here = canvas_item.particle_target;
            let positions = canvas_item.positions;
            let screen = canvas_item.screen_dip();

            let mut pending_hits: Vec<CardActionHit> = Vec::new();
            let bounds = widget_viewport(
                monitor_area,
                canvas_item.dpi,
                &positions,
                &cfg,
                draw_particles_here || dragging_idx.is_some() || resizing_idx.is_some(),
            );
            let drawn = canvas_item.draw_viewport(device, bounds, |canvas| {
                if draw_particles_here {
                    draw_particles(canvas, particle_mode, particles, light)?;
                }
                if cfg.enabled {
                    for (i, area) in positions.iter().enumerate() {
                        if area.w <= 0.0 || area.h <= 0.0 {
                            continue;
                        }
                        let ai_quota_snap = (cfg.kind(i) == desktop_layout::AIQUOTA_WIDGET_INDEX
                            && !ai_quota_platforms.is_empty())
                        .then(|| widgets::AiQuotaWidgetSnapshot {
                            platforms: ai_quota_platforms.clone(),
                            active_index: ai_quota_active_idx[i] % ai_quota_platforms.len(),
                            overview_mode: ai_quota_overview[i],
                        });
                        let parcel_snap = (cfg.kind(i) == desktop_layout::PARCEL_WIDGET_INDEX
                            && !parcel_items.is_empty())
                        .then(|| widgets::ParcelWidgetSnapshot {
                            items: parcel_items.clone(),
                            active_index: parcel_active_idx[i] % parcel_items.len(),
                            carrier_filter: parcel_carrier_filter[i].clone(),
                            list_mode: parcel_list_mode[i],
                        });
                        let data = widgets::Data {
                            media,
                            media_progress,
                            media_spin_rad,
                            spectrum,
                            cpu: cpu_pct,
                            mem: mem_pct,
                            gpu: None,
                            cpu_history,
                            mem_history,
                            calendar_month_offset: calendar_offsets[i],
                            weather,
                            devices,
                            companion: Some(companion),
                            focus: Some(&focus_snapshot),
                            mixer_sessions,
                            ai_quota: ai_quota_snap.as_ref(),
                            parcel: parcel_snap.as_ref(),
                            mail: mail_ref,
                            now: None,
                            ..Default::default()
                        };
                        let [w, h] = cfg.base_size(i);
                        let is_active_op = dragging_idx == Some(i) || resizing_idx == Some(i);
                        let hover_val = if is_active_op {
                            1.0
                        } else {
                            motion[i].value[0]
                        };
                        let lyrics_standby = cfg.kind(i) == desktop_layout::LYRICS_WIDGET_INDEX
                            && (!media.is_some_and(|m| m.is_playing) || lyrics_ref.is_none());
                        let (zoom, lift, opacity) = if is_active_op {
                            (1.0, 0.0, 1.0)
                        } else if lyrics_standby {
                            let (z, l, _) = motion[i].visual(cfg.effective_ambient(i));
                            let base = if cfg.effective_ambient(i) { 0.38 } else { 0.48 };
                            (z, l, base + (1.0 - base) * hover_val.clamp(0.0, 1.0))
                        } else {
                            motion[i].visual(cfg.effective_ambient(i))
                        };
                        let origin = [
                            area.x + area.w * (1. - zoom) * 0.5,
                            area.y + area.h * (1. - zoom) * 0.5 - lift,
                        ];
                        let scale = area.w / w * zoom;
                        let wallpaper = (!live_wallpaper).then_some(
                            lumi_render::wallpaper::WallpaperViewport {
                                monitor_size,
                                card_origin: [
                                    work_offset[0] + origin[0],
                                    work_offset[1] + origin[1],
                                ],
                                card_scale: scale,
                            },
                        );
                        let pointer_local = hover_pointer.and_then(|(pc, [px, py])| {
                            (pc == canvas_idx && hover_val > 0.01 && scale > 0.01).then_some([
                                (px - origin[0]) / scale,
                                (py - origin[1]) / scale,
                            ])
                        });
                        let motion_allowed = widgets::motion::MotionPolicy {
                            user_enabled: cfg.effective_motion_enabled(i, system_reduced_motion),
                            system_reduced_motion,
                            visible,
                            fullscreen_paused: self.fullscreen && self.config.fullscreen_pause,
                            editor_active: self.editing,
                        }
                        .allows_motion();
                        let frame_state = widgets::WidgetFrameState {
                            hover: hover_val,
                            wallpaper,
                            pointer_local,
                            glass_intensity,
                            live_wallpaper,
                            motion_allowed,
                        };
                        let light = widget_light;
                        let mut card_actions = Vec::new();
                        canvas.with_translation(origin[0], origin[1], || {
                            canvas.with_jelly_transform(0., 0., scale, scale, 0., 0., || {
                                let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                                    left: -32.,
                                    top: -20.,
                                    right: w + 32.,
                                    bottom: h + 44.,
                                };
                                canvas.with_opacity(clip, opacity, || {
                                    card_actions = widgets::draw_with_state_and_actions(
                                        canvas,
                                        &cfg,
                                        i,
                                        light,
                                        &data,
                                        frame_state,
                                    )?;
                                    if cfg.kind(i) == desktop_layout::LYRICS_WIDGET_INDEX
                                        && media.is_some_and(|m| !m.title.trim().is_empty())
                                    {
                                        let size_class = cfg.effective_size_class(i);
                                        let variant = cfg.effective_style_variant(i);
                                        let lr = widgets::cards::lyrics::content_rect(
                                            size_class,
                                            variant,
                                            cfg.lyrics_widget_show_controls,
                                        );
                                        let lw = (lr.right - lr.left).max(1.0);
                                        let lh = (lr.bottom - lr.top).max(1.0);
                                        let playing = media.is_some_and(|m| m.is_playing);
                                        let pos_secs = lyrics_pos;
                                        let duration_secs = media_progress
                                            .map(|p| p.duration_seconds as f32)
                                            .filter(|d| d.is_finite() && *d > 0.0);
                                        let resolved_light = widgets::widget_light(&cfg, i, light, wallpaper);
                                        if lyrics_ref.is_none() {
                                            let status = if !playing { "播放已暂停" }
                                                else if lyrics_elapsed_secs < 4.0 { "正在匹配歌词…" }
                                                else { "暂无歌词" };
                                            let palette = lumi_lyrics::styles::LyricPalette::resolve(resolved_light, 1.0, None);
                                            return canvas.label(status, lr, 13.0, palette.sub);
                                        }
                                        let font_size = match size_class {
                                            desktop_layout::WidgetSizeClass::Banner => 15.0,
                                            desktop_layout::WidgetSizeClass::Small => 14.0,
                                            _ => lyrics_prefs.font_size.clamp(16, 26) as f32,
                                        };
                                        let input = lumi_lyrics::LyricsFrameInput {
                                            width: lw,
                                            height: lh,
                                            style: &cfg.lyrics_widget_style,
                                            render_mode: if browsing.is_some() { "lrc" } else { &lyrics_prefs.render_mode },
                                            align: &lyrics_prefs.align,
                                            font_size,
                                            opacity: if playing { 1.0 } else { 0.78 },
                                            show_translation: lyrics_prefs.show_translation,
                                            light_mode: resolved_light,
                                            accent_rgb: media.and_then(|m| m.accent_rgb),
                                            lit_color_rgb: lyrics_prefs.lit_color_rgb,
                                            dim_color_rgb: lyrics_prefs.dim_color_rgb,
                                            artwork: media.and_then(|m| m.artwork.as_ref()),
                                            lyrics: lyrics_ref,
                                            pos_secs,
                                            duration_secs,
                                            is_playing: playing && browsing.is_none(),
                                            dt_secs: lyrics_dt,
                                            elapsed_secs: lyrics_elapsed_secs,
                                            hover_point: pointer_local.map(|[px, py]| [px - lr.left, py - lr.top]),
                                        };
                                        let mut out = None;
                                        canvas.with_clip(lr, || {
                                            canvas.with_translation(lr.left, lr.top, || {
                                                if variant != "borderless" && let Some(rgb) = input.accent_rgb {
                                                    let phase = pos_secs * 0.25;
                                                    canvas.radial_ellipse(
                                                        D2D_POINT_2F { x: lw * (0.45 + 0.12 * phase.sin()), y: lh * 0.44 },
                                                        lw * 0.55, lh * 0.56, rgba(rgb, 0.12), rgba(rgb, 0.0),
                                                    )?;
                                                }
                                                out = Some(lyrics_engines.entry(i).or_default().draw(canvas, &input)?);
                                                Ok(())
                                            })
                                        })?;
                                        if let Some(frame_out) = out {
                                            *lyrics_animating |= frame_out.animating && (!playing || browsing.is_some());
                                            if !media.is_some_and(|m| m.can_seek) {
                                                return Ok(());
                                            }
                                            for hit in frame_out.hits {
                                                let ms = (hit.target_secs.max(0.0) * 1000.0).round() as u64;
                                                card_actions.push(widgets::ActionHit {
                                                    action_id: format!("lyrics.seek:{ms}"),
                                                    rect: windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                                                        left: lr.left + hit.rect.left,
                                                        top: lr.top + hit.rect.top,
                                                        right: lr.left + hit.rect.right,
                                                        bottom: lr.top + hit.rect.bottom,
                                                    },
                                                });
                                            }
                                        }
                                    }
                                    Ok(())
                                })
                            })
                        })?;
                        let dpi_scale = dpi.max(96) as f32 / 96.0;
                        for hit in card_actions {
                            let area_dip = Area {
                                x: origin[0] + hit.rect.left * scale,
                                y: origin[1] + hit.rect.top * scale,
                                w: (hit.rect.right - hit.rect.left).max(0.0) * scale,
                                h: (hit.rect.bottom - hit.rect.top).max(0.0) * scale,
                            };
                            if area_dip.w > 0.5 && area_dip.h > 0.5 {
                                let rect_px = RECT {
                                    left: monitor_area.left + (area_dip.x * dpi_scale).floor() as i32,
                                    top: monitor_area.top + (area_dip.y * dpi_scale).floor() as i32,
                                    right: monitor_area.left
                                        + ((area_dip.x + area_dip.w) * dpi_scale).ceil() as i32,
                                    bottom: monitor_area.top
                                        + ((area_dip.y + area_dip.h) * dpi_scale).ceil() as i32,
                                };
                                pending_hits.push(CardActionHit {
                                    slot: i,
                                    action_id: hit.action_id,
                                    area_dip,
                                    rect_px,
                                });
                            }
                        }

                        let visual_area = Area {
                            x: origin[0],
                            y: origin[1],
                            w: area.w * zoom,
                            h: area.h * zoom,
                        };
                        let alpha = if is_active_op { 1.0 } else { chrome_alpha[i] };
                        if alpha > 0.01 {
                            let chrome = ChromeLayout::for_card(visual_area, screen);
                            draw_chrome(
                                canvas,
                                &chrome,
                                visual_area,
                                cfg.card(i).locked,
                                light,
                                alpha,
                                hovered_hit,
                                i,
                                dragging_idx == Some(i),
                            )?;
                        }
                    }
                }
                Ok(())
            });
            if let Err(error) = drawn {
                canvas_item.window.release_surface();
                if Device::is_loss(error.code()) {
                    self.device = None;
                    self.lyrics_engines.clear();
                }
                self.dirty = true;
                return;
            }
            if canvas_item.action_hits != pending_hits {
                canvas_item.action_hits = pending_hits;
                canvas_item.sync_hit_regions(&cfg, dragging_idx.is_some(), &pill_visible);
            }
            let became_visible = visible && !canvas_item.visible;
            if became_visible {
                // 先放至桌面层（所有普通应用窗口之下、壁纸之上），再显示，防止首帧闪到前景。
                place_above_wallpaper(canvas_item.window.hwnd(), None);
            }
            canvas_item.window.set_visible(visible);
            canvas_item.visible = visible;
        }
        self.dirty = false;
    }
}

impl FeatureModule for DesktopWidgetsModule {
    fn id(&self) -> &'static str {
        "desktop_widgets"
    }

    fn on_config(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        if self.config != config.widgets {
            self.cancel_gesture();
            self.hovered_hit = None;
            self.hover_pointer = None;
            self.chrome_alpha.fill(0.);
            self.chrome_hover = [ChromeHover::default(); desktop_layout::CAPACITY];
            self.motion = [Motion::default(); desktop_layout::CAPACITY];
        }
        if self.config.focus_minutes != config.widgets.focus_minutes
            || !config.widgets.enabled || !config.widgets.shows(10)
        {
            self.focus_running = false;
            self.focus_last_tick = None;
            self.focus_remaining_secs = config.widgets.focus_minutes.max(1).saturating_mul(60);
        }
        self.config = config.widgets.clone();
        if config.widgets.lyrics_widget_style != "fluid" || !config.widgets.enabled {
            self.lyrics_browse = None;
        }
        let slots = config.widgets.slots();
        let is_lyrics = |i: usize| {
            config.widgets.enabled && slots[i] && config.widgets.kind(i) == desktop_layout::LYRICS_WIDGET_INDEX
        };
        self.lyrics_engines.retain(|&i, _| is_lyrics(i));
        self.lyrics_spinning_visible = (0..slots.len()).any(|i| {
            is_lyrics(i) && matches!(config.widgets.effective_style_variant(i), "vinyl" | "cassette")
        });
        if self.lyrics_engines.is_empty() {
            self.lyrics_frame = None;
            self.lyrics_animating = false;
            self.lyrics_browse = None;
        }
        self.lyrics_prefs = config.lyrics.clone();
        if self.audio_config != config.audio {
            self.audio_config = config.audio.clone();
            self.last_mixer_poll = None;
        }
        self.glass_intensity = config.aesthetics.glass_blur_strength;
        for c in &mut self.canvases {
            c.layout_size = None;
        }
        if let Some(persona) = config.personas().current()
            && self.companion.persona != persona.name {
                self.companion.persona = persona.name.clone();
                self.companion.message = "随时都在，想聊什么都可以找我。".into();
                self.companion.status = "随时在呢".into();
            }
        self.time_sample = None;
        self.particles_mode = config.aesthetics.ambient_particles.clone();
        self.last_bounds = None;
        if !self.config.enabled || !self.config.shows(desktop_layout::AIQUOTA_WIDGET_INDEX) {
            self.ai_quota_platforms.clear();
            self.ai_quota_active_idx = [0; desktop_layout::CAPACITY];
            self.ai_quota_overview = [false; desktop_layout::CAPACITY];
        }
        if !self.config.enabled || !self.config.shows(desktop_layout::MIXER_WIDGET_INDEX) {
            self.release_mixer_polling(true);
        }
        if !self.config.enabled || !self.config.shows(desktop_layout::MAIL_WIDGET_INDEX) {
            self.release_mail_polling(true);
        }
        if self.needs_window() {
            // 冷启动先让宿主进入消息循环。已有组件定时器会在首帧统一建窗、
            // 采样时间与系统指标，并绘制这期间到达的媒体、天气等最新状态。
            if previous.is_none() && self.canvases.is_empty() {
                self.dirty = true;
                return;
            }
            self.ensure_windows(ctx.host, self.is_dragging());
            self.recompute_layouts();
            let now = Instant::now();
            self.poll_system_metrics(now);
        self.poll_mixer_sessions(now);
        self.poll_mail_summary(now);
            if self.active_particles() != "off"
                && let Some(first) = self.canvases.iter().find(|c| c.particle_target)
            {
                let [w, h] = first.screen_dip();
                self.ensure_particles(w, h);
            }
            self.dirty = true;
            // 全屏状态不变时切换暂停开关，不会再收到全屏事件，必须同步隐藏旧帧。
            if self.editing || (self.fullscreen && self.config.fullscreen_pause) {
                self.hide_canvases();
            } else {
                self.render();
                self.last_particle_frame = Some(now);
            }
        } else {
            self.teardown();
        }
    }

    fn on_event(&mut self, event: &LumiEvent, _ctx: &mut RuntimeContext<'_>) {
        match event {
            LumiEvent::FullscreenStateChanged(full) => {
                self.fullscreen = *full;
                if self.config.fullscreen_pause {
                    if *full {
                        self.cancel_gesture();
                        self.hide_canvases();
                    } else {
                        // 先重绘当前时间和最新布局，避免恢复时闪出暂停前的内容。
                        self.last_bounds = None;
                        self.dirty = true;
                    }
                }
            }
            LumiEvent::MediaUpdated(media) => {
                let now = Instant::now();
                let changed = if let Some(info) = media {
                    self.lyrics_clock.media(info, now)
                } else {
                    self.lyrics_clock = Default::default();
                    true
                };
                if changed {
                    self.lyrics = None;
                    self.lyrics_browse = None;
                    self.media_progress = None;
                    self.lyrics_started_at = now;
                    self.lyrics_waiting = media.is_some();
                    for canvas in &mut self.canvases {
                        canvas.action_hits.retain(|h| !h.action_id.starts_with("lyrics.seek:"));
                    }
                }
                self.media = media.clone();
                self.lyrics_clock.calibrate(self.lyrics.as_deref(), now, false);
                if self.config.enabled
                    && (self.config.shows(1)
                        || self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX))
                {
                    self.dirty = true;
                }
            }
            LumiEvent::MediaProgressUpdated(progress) => {
                self.media_progress = *progress;
                self.lyrics_clock.sample(*progress);
                if self.config.enabled
                    && (self.config.shows(1)
                        || self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX))
                {
                    self.dirty = true;
                }
            }
            LumiEvent::MediaControl(MediaControlCommand::Seek(seconds)) => {
                self.lyrics_browse = None;
                self.lyrics_clock.seek(*seconds, Instant::now());
                self.dirty |= self.config.enabled && self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX);
            }
            LumiEvent::LyricsUpdated(shared) => {
                self.lyrics_clock.calibrate(shared.as_deref(), Instant::now(), false);
                if shared.is_none() {
                    self.lyrics_browse = None;
                }
                self.lyrics = shared.clone();
                if self.config.enabled && self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX) {
                    self.dirty = true;
                }
            }
            LumiEvent::SpectrumReady(bins) => {
                if self.config.enabled && self.config.shows(1) {
                    for (i, slot) in self.spectrum.iter_mut().enumerate() {
                        let start = i * 8;
                        let peak = bins[start..start + 8]
                            .iter()
                            .copied()
                            .fold(0.0f32, f32::max);
                        *slot = *slot * 0.45 + peak * 0.55;
                    }
                    self.dirty = true;
                }
            }
            LumiEvent::SpectrumIdle => {
                self.spectrum = [0.0; 8];
                if self.config.enabled && self.config.shows(1) {
                    self.dirty = true;
                }
            }
            LumiEvent::DeviceUpdated(devices) => {
                self.devices.clone_from(devices);
                self.dirty |= self.config.enabled && self.config.shows(6);
            }
            LumiEvent::WeatherUpdated(weather) => {
                self.weather = Some(weather.clone());
                self.weather_code = Some(weather.code);
                self.dirty = true;
            }
            LumiEvent::QuotaUpdated(snaps) => {
                self.ai_quota_platforms = build_ai_quota_platforms(snaps);
                let len = self.ai_quota_platforms.len();
                for idx in &mut self.ai_quota_active_idx {
                    *idx = if len == 0 { 0 } else { *idx % len };
                }
                self.dirty |= self.config.enabled && self.config.shows(desktop_layout::AIQUOTA_WIDGET_INDEX);
            }
            LumiEvent::MailboxUpdated(preview) => {
                let account_label = preview
                    .accounts
                    .get(preview.account_index)
                    .cloned()
                    .unwrap_or_default();
                let unread_count = preview.entries.iter().filter(|e| e.unread).count() as u32;
                let latest_subject = preview
                    .entries
                    .iter()
                    .find(|e| e.unread)
                    .map(|e| e.subject.clone())
                    .unwrap_or_default();
                self.mail = Some(widgets::MailWidgetSnapshot {
                    account_label,
                    unread_count,
                    latest_subject,
                    authorized: !preview.unavailable,
                });
                self.dirty |= self.config.enabled && self.config.shows(desktop_layout::MAIL_WIDGET_INDEX);
            }
            LumiEvent::WallpaperThemeChanged(light) => {
                self.light_override = *light;
                if light.is_none() {
                    self.app_light = theme::is_apps_light_theme();
                }
                self.dirty = true;
            }
            LumiEvent::AudioEndpointsChanged | LumiEvent::AudioDefaultChanged { .. } => {
                self.last_mixer_poll = None;
            }
            LumiEvent::CompanionStatus {
                persona,
                message,
                status,
            } => {
                if !persona.trim().is_empty() {
                    self.companion.persona = persona.clone();
                }
                if !message.trim().is_empty() {
                    self.companion.message = message.clone();
                }
                if !status.trim().is_empty() {
                    self.companion.status = status.clone();
                }
                if self.config.enabled && self.config.shows(8) {
                    self.dirty = true;
                }
            }
            _ => {}
        }
    }

    fn on_window_message(
        &mut self,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
        ctx: &mut RuntimeContext<'_>,
    ) -> bool {
        // 滚轮消息的 wParam 是增量。用事件坐标和当前命中窗口双重校验，避免误吃灵动岛滚轮。
        if message == lumi_render::window::OVERLAY_MOUSE_WHEEL {
            let delta = wparam.0 as i16;
            if delta == 0
                || self.editing
                || !self.config.enabled
                || self.config.lyrics_widget_style != "fluid"
                || (self.fullscreen && self.config.fullscreen_pause)
                || !matches!(self.interaction, Interaction::None)
            {
                return false;
            }
            let Some((idx, ChromeHit::Card(slot), false)) = self.pointer() else {
                return false;
            };
            if self.config.kind(slot) != desktop_layout::LYRICS_WIDGET_INDEX {
                return false;
            }
            let canvas = &self.canvases[idx];
            let local = lumi_render::window::overlay_point(lparam);
            let pt = POINT {
                x: canvas.viewport.left + local.x,
                y: canvas.viewport.top + local.y,
            };
            // SAFETY: 只比较当前命中窗口的句柄，不持有窗口引用。
            if unsafe { WindowFromPoint(pt) } != canvas.window.hwnd()
                || self
                    .action_hit_in_canvas(idx, pt)
                    .is_some_and(|(i, id)| i != slot || !id.starts_with("lyrics.seek:"))
            {
                return false;
            }
            let Some(lines) = self.lyrics.as_deref().filter(|l| l.is_synced()) else {
                return false;
            };
            let now = Instant::now();
            let current = self
                .lyrics_browse
                .map(|(i, _)| i)
                .or_else(|| {
                    lines.active_index_at(
                        self.lyrics_clock.display_with_lyrics(Some(lines), now, self.lyrics_prefs.offset_ms),
                    )
                })
                .unwrap_or(0);
            let next = current
                .saturating_add_signed(-(delta.signum() as isize))
                .min(lines.lines.len() - 1);
            self.lyrics_browse = Some((next, now + Duration::from_secs(3)));
            self.dirty = true;
            return true;
        }
        if !self.matches_hwnd(wparam) {
            return false;
        }
        if self.editing || (self.fullscreen && self.config.fullscreen_pause) {
            return true;
        }
        let Some(c_idx) = self.canvas_index_for_hwnd(wparam) else {
            return true;
        };

        // 消息异步转发。实时光标可能已经离开原按钮，必须使用事件发生时的客户区坐标。
        let local = lumi_render::window::overlay_point(lparam);
        let work = self.canvases[c_idx].viewport;
        let screen_pt = POINT {
            x: work.left + local.x,
            y: work.top + local.y,
        };
        if self.escape_gesture(ctx.host) {
            return true;
        }

        match message {
            OVERLAY_DPI_CHANGED => {
                self.cancel_gesture();
                self.last_bounds = None;
                self.ensure_windows(ctx.host, false);
                self.recompute_layouts();
                self.render();
            }
            OVERLAY_MOUSE_LEAVE => {
                if matches!(self.interaction, Interaction::None)
                    && (self.hovered_hit.is_some()
                        || self.hovered_action.is_some()
                        || self.hover_pointer.is_some())
                {
                    self.hovered_hit = None;
                    self.hovered_action = None;
                    self.hover_pointer = None;
                    self.dirty = true;
                    self.render();
                }
            }
            OVERLAY_MOUSE_RCLICK => {
                if let Some(hit) = self.hit_in_canvas(c_idx, screen_pt) {
                    let index = match hit {
                        ChromeHit::Settings(i)
                        | ChromeHit::Lock(i)
                        | ChromeHit::Close(i)
                        | ChromeHit::Resize(i)
                        | ChromeHit::Card(i) => i,
                    };
                    self.open_panel_for(index);
                }
            }
            OVERLAY_MOUSE_PRESS => {
                let chrome_hit = self.hit_in_canvas(c_idx, screen_pt);
                // 优先响应右上角胶囊与右下角缩放手柄；其次响应卡片内部 ActionHit（绝不误触拖动）；最后才是卡片拖动带。
                if !matches!(
                    chrome_hit,
                    Some(
                        ChromeHit::Settings(_)
                            | ChromeHit::Lock(_)
                            | ChromeHit::Close(_)
                            | ChromeHit::Resize(_)
                    )
                ) && let Some((slot, action_id)) = self.action_hit_in_canvas(c_idx, screen_pt)
                {
                    self.hovered_action = Some((slot, action_id.clone()));
                    Self::set_hover_cursor(Some(ChromeHit::Settings(slot)));
                    self.interaction = Interaction::PressedAction { slot, action_id };
                    return true;
                }
                if let Some(hit) = chrome_hit {
                    self.hovered_hit = Some(hit);
                    Self::set_hover_cursor(Some(hit));
                    match hit {
                        ChromeHit::Settings(_) | ChromeHit::Lock(_) | ChromeHit::Close(_) => {
                            self.interaction = Interaction::PressedButton { hit };
                        }
                        ChromeHit::Card(index) if !self.config.card(index).locked => {
                            let canvas = &self.canvases[c_idx];
                            let area = canvas.positions[index];
                            let [mx, my] = canvas.screen_to_dip(screen_pt);
                            let grab_ratio = [
                                ((mx - area.x) / area.w.max(1.0)).clamp(0.05, 0.95),
                                ((my - area.y) / area.h.max(1.0)).clamp(0.05, 0.95),
                            ];
                            let target_monitor = canvas.name.clone();
                            self.interaction = Interaction::Dragging {
                                index,
                                grab_ratio,
                                start_screen_pt: screen_pt,
                                target_monitor,
                                target_area: area,
                                moved: false,
                            };
                            // 拖拽期间为所有显示器临时准备好画布，实现无缝跨屏拖放
                            self.last_bounds = None;
                            self.ensure_windows(ctx.host, true);
                            self.render();
                        }
                        ChromeHit::Resize(index) if !self.config.card(index).locked => {
                            let now = Instant::now();
                            if self.last_resize_click.is_some_and(|(prev, t)| {
                                prev == index && now.duration_since(t) < Duration::from_millis(360)
                            }) {
                                self.last_resize_click = None;
                                if index == 0 {
                                    self.config.clock_scale = 100;
                                } else {
                                    self.config.card_mut(index).scale = 100;
                                }
                                self.interaction = Interaction::None;
                                self.recompute_layouts();
                                self.render();
                                self.persist_config(ctx);
                                return true;
                            }
                            self.last_resize_click = Some((index, now));
                            let canvas = &self.canvases[c_idx];
                            let area = canvas.positions[index];
                            let [mx, my] = canvas.screen_to_dip(screen_pt);
                            let start_diag = ((mx - area.x).max(24.0).powi(2)
                                + (my - area.y).max(24.0).powi(2))
                            .sqrt();
                            let start_scale = if index == 0 {
                                self.config.clock_scale
                            } else {
                                self.config.card(index).scale
                            }
                            .clamp(60, 180);
                            self.interaction = Interaction::Resizing {
                                index,
                                monitor_name: canvas.name.clone(),
                                anchor_dip: [area.x, area.y],
                                start_diag: start_diag.max(40.0),
                                start_scale,
                                current_scale: start_scale,
                            };
                            self.render();
                        }
                        _ => {}
                    }
                }
            }
            OVERLAY_MOUSE_MOVE => self.update_gesture(c_idx, screen_pt, true),
            OVERLAY_MOUSE_CLICK => {
                // 即便系统只转发按下和松开，也按最终落点结算拖动和缩放。
                if matches!(
                    self.interaction,
                    Interaction::Dragging { .. } | Interaction::Resizing { .. }
                ) {
                    self.update_gesture(c_idx, screen_pt, false);
                }
                let state = std::mem::replace(&mut self.interaction, Interaction::None);
                match state {
                    Interaction::PressedButton { hit } => {
                        let release_hit = self.hit_in_canvas(c_idx, screen_pt);
                        if release_hit == Some(hit) {
                            match hit {
                                ChromeHit::Settings(index) => {
                                    self.open_panel_for(index);
                                }
                                ChromeHit::Lock(index) => {
                                    self.config.card_mut(index).locked =
                                        !self.config.card(index).locked;
                                    self.recompute_layouts();
                                    self.render();
                                    self.persist_config(ctx);
                                }
                                ChromeHit::Close(index) if index < self.config.slot_count() => {
                                    self.config.set_slot(index, false);
                                    self.chrome_hover[index].reset();
                                    self.chrome_alpha[index] = 0.0;
                                    self.hovered_hit = None;
                                    self.hovered_action = None;
                                    self.hover_pointer = None;
                                    self.recompute_layouts();
                                    self.last_bounds = None;
                                    self.ensure_windows(ctx.host, false);
                                    self.render();
                                    self.persist_config(ctx);
                                }
                                _ => {}
                            }
                        }
                    }
                    Interaction::PressedAction { slot, action_id } => {
                        if let Some(canvas) = self.canvases.get(c_idx) {
                            let [x, y] = canvas.screen_to_dip(screen_pt);
                            let matched_hit = canvas.action_hits.iter().rev().find(|hit| {
                                let area = canvas.positions[hit.slot];
                                hit.slot == slot
                                    && hit.action_id == action_id
                                    && area.w > 0.0
                                    && area.h > 0.0
                                    && chrome::point_in_area(hit.area_dip, x, y)
                            });
                            if let Some(hit) = matched_hit {
                                let ratio_x = if hit.area_dip.w > 0.0 {
                                    Some(((x - hit.area_dip.x) / hit.area_dip.w).clamp(0.0, 1.0))
                                } else {
                                    None
                                };
                                self.handle_widget_action(slot, &action_id, ratio_x, ctx);
                            }
                        }
                    }
                    Interaction::Dragging {
                        index,
                        target_monitor,
                        target_area,
                        moved,
                        ..
                    } => {
                        if moved {
                            let screen = self
                                .canvases
                                .iter()
                                .find(|c| c.name.eq_ignore_ascii_case(&target_monitor))
                                .map(MonitorCanvas::screen_dip);
                            if let Some(screen) = screen {
                                self.config.card_mut(index).monitor = Some(target_monitor);
                                self.config.card_mut(index).center =
                                    Some(target_area.center(screen));
                                self.persist_config(ctx);
                            }
                        }
                        self.last_bounds = None;
                        self.ensure_windows(ctx.host, false);
                        self.recompute_layouts();
                        self.render();
                    }
                    Interaction::Resizing {
                        index,
                        current_scale,
                        start_scale,
                        ..
                    } => {
                        if current_scale != start_scale {
                            if index == 0 {
                                self.config.clock_scale = current_scale;
                            } else {
                                self.config.card_mut(index).scale = current_scale;
                            }
                            self.persist_config(ctx);
                        }
                        self.recompute_layouts();
                        self.render();
                    }
                    Interaction::None => {}
                }
            }
            OVERLAY_CAPTURE_LOST => {
                if !matches!(self.interaction, Interaction::None) {
                    let was_dragging = self.is_dragging();
                    self.interaction = Interaction::None;
                    if was_dragging {
                        self.last_bounds = None;
                        self.ensure_windows(ctx.host, false);
                    }
                    self.recompute_layouts();
                    self.render();
                }
            }
            _ => return false,
        }
        true
    }

    fn tick_and_render(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
        if !self.needs_window() {
            return false;
        }
        if self.fullscreen && self.config.fullscreen_pause {
            return false;
        }
        if self.escape_gesture(ctx.host) {
            return true;
        }
        self.ensure_windows(ctx.host, self.is_dragging());
        if self.editing {
            return false;
        }
        let was_running = self.focus_running;
        self.advance_focus(now);
        if was_running && !self.focus_running {
            // 仅在运行到结束的边沿通知，保持任务名称私密。
            if let Err(error) = crate::host::Tray::notify_host(
                ctx.host, "专注计时结束", "休息一下吧。",
            ) {
                eprintln!("Lumi: 专注提醒发送失败：{error}");
            }
        }
        self.poll_system_metrics(now);
        self.poll_mixer_sessions(now);
        self.poll_mail_summary(now);

        let mut animating = false;
        let has_any_card = self
            .canvases
            .iter()
            .any(|c| c.positions.iter().any(|a| a.w > 0.0));
        if self.config.enabled && has_any_card {
            let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
            if live_wallpaper != self.last_live_wallpaper {
                self.last_live_wallpaper = live_wallpaper;
                self.dirty = true;
            }
            if !live_wallpaper {
                let current = self.canvases.iter().fold(0u64, |v, c| {
                    v.rotate_left(7) ^ lumi_render::wallpaper::monitor_generation(c.full, c.dpi)
                });
                if current != lumi_render::wallpaper::LOADING_GENERATION
                    && current != self.wallpaper_generation
                {
                    self.wallpaper_generation = current;
                    self.dirty = true;
                }
            }
            let pointer = if matches!(self.interaction, Interaction::None) {
                self.pointer()
            } else {
                None
            };
            if matches!(self.interaction, Interaction::None) {
                let next_hit = pointer.map(|(_, hit, _)| hit);
                if next_hit != self.hovered_hit {
                    self.hovered_hit = next_hit;
                    self.dirty = true;
                }
            }
            let hovered_card = match self.hovered_hit {
                Some(
                    ChromeHit::Settings(i)
                    | ChromeHit::Lock(i)
                    | ChromeHit::Close(i)
                    | ChromeHit::Resize(i)
                    | ChromeHit::Card(i),
                ) => Some(i),
                None => None,
            };
            let pressed_card = pointer
                .filter(|(_, _, pressed)| *pressed)
                .map(|(_, hit, _)| match hit {
                    ChromeHit::Settings(i)
                    | ChromeHit::Lock(i)
                    | ChromeHit::Close(i)
                    | ChromeHit::Resize(i)
                    | ChromeHit::Card(i) => i,
                });
            let active_op_card = match self.interaction {
                Interaction::Dragging { index, .. } | Interaction::Resizing { index, .. } => {
                    Some(index)
                }
                Interaction::PressedButton { hit } => Some(match hit {
                    ChromeHit::Settings(i)
                    | ChromeHit::Lock(i)
                    | ChromeHit::Close(i)
                    | ChromeHit::Resize(i)
                    | ChromeHit::Card(i) => i,
                }),
                Interaction::PressedAction { .. } | Interaction::None => None,
            };
            let mut hit_regions_dirty = false;

            for (i, motion) in self
                .motion
                .iter_mut()
                .take(self.config.slot_count())
                .enumerate()
            {
                let is_hover = hovered_card == Some(i);
                let is_press = pressed_card == Some(i);
                animating |= motion.step(now, is_hover, is_press);

                // 与桌面频谱一致：悬浮延时后才显示右上角胶囊并同步热区，防止误触
                let prev_shown = self.chrome_hover[i].shown;
                let pill_shown = self.chrome_hover[i].update(
                    now,
                    is_hover,
                    self.config.card(i).locked,
                    active_op_card == Some(i),
                );
                if prev_shown != pill_shown {
                    hit_regions_dirty = true;
                }
                let target_alpha = if pill_shown { 1.0 } else { 0.0 };
                let diff = target_alpha - self.chrome_alpha[i];
                if diff.abs() > 0.02 {
                    self.chrome_alpha[i] += diff * 0.28;
                    animating = true;
                } else if self.chrome_alpha[i] != target_alpha {
                    self.chrome_alpha[i] = target_alpha;
                    animating = true;
                }
            }
            if hit_regions_dirty {
                let pill_visible: [bool; desktop_layout::CAPACITY] =
                    std::array::from_fn(|i| self.chrome_hover[i].shown);
                let dragging = self.is_dragging();
                for canvas in &mut self.canvases {
                    canvas.sync_hit_regions(&self.config, dragging, &pill_visible);
                }
                self.dirty = true;
            }
            self.dirty |= animating;
        }
        // 粒子的时钟独立于歌词和悬停刷新，避免频繁的卡片事件让粒子停住。
        let particle_frame = self.advance_particles(now);
        let min_interval = if self.config.seconds_visible() {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(1)
        };
        if self.config.enabled
            && (self.config.shows(0) || self.config.shows(4) || self.config.shows(3) || self.config.shows(16))
            && self
                .time_sample
                .is_none_or(|(at, _)| now.duration_since(at) >= min_interval)
        {
            let key = self.time_key(unsafe { GetLocalTime() });
            self.dirty |= self.time_sample.is_none_or(|(_, old)| old != key);
            self.time_sample = Some((now, key));
        }

        // 音乐卡片与独立歌词组件播放中平滑推进（暂停或隐藏时 0 FPS）
        if self.lyrics_animating
            && self.config.enabled
            && self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX)
        {
            self.dirty = true;
            animating = true;
        }
        if self.lyrics_waiting
            && now.saturating_duration_since(self.lyrics_started_at) >= Duration::from_secs(4)
        {
            self.lyrics_waiting = false;
            self.dirty |=
                self.lyrics.is_none() && self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX);
        }
        if self.lyrics_browse.is_some_and(|(_, until)| now >= until) {
            self.lyrics_browse = None;
            self.dirty = true;
        }
        let show_music = self.config.shows(1);
        let show_lyrics = self.config.shows(desktop_layout::LYRICS_WIDGET_INDEX);
        if self.config.enabled
            && (show_music || show_lyrics)
            && self.media.as_ref().is_some_and(|m| m.is_playing)
        {
            let spin = show_music || (show_lyrics && self.lyrics_spinning_visible);
            if spin {
                let prev = self.last_spin_tick.get_or_insert(now);
                let dt = now.saturating_duration_since(*prev).as_secs_f32();
                if dt >= 0.05 {
                    self.media_spin_rad =
                        (self.media_spin_rad + dt * 0.55) % std::f32::consts::TAU;
                    *prev = now;
                    self.dirty = true;
                }
            } else {
                self.last_spin_tick = None;
            }
            if show_lyrics
                && self.lyrics_browse.is_none()
                && self.lyrics.as_ref().is_some_and(|l| l.is_synced())
            {
                if self
                    .lyrics_last_tick
                    .is_none_or(|prev| now.duration_since(prev) >= Duration::from_millis(16))
                {
                    self.lyrics_last_tick = Some(now);
                    self.dirty = true;
                }
                animating = true;
            }
        } else {
            self.last_spin_tick = None;
            self.lyrics_last_tick = None;
        }

        if self.dirty || particle_frame {
            self.render_layers(!self.dirty);
        }
        // 粒子使用宿主的 33ms 周期，仅交互动画需要切换到 16ms。
        animating
    }
}

fn draw_particles(
    canvas: &Canvas,
    mode: &str,
    particles: &[Particle],
    light: bool,
) -> windows::core::Result<()> {
    for p in particles {
        match mode {
            "rain" => {
                let col = if light {
                    rgba([59, 130, 246], 0.28)
                } else {
                    rgba([147, 197, 253], 0.34)
                };
                canvas.stroke_line(
                    D2D_POINT_2F { x: p.x, y: p.y },
                    D2D_POINT_2F {
                        x: p.x - 4.0,
                        y: p.y + 18.0,
                    },
                    p.size,
                    col,
                )?;
            }
            "snow" => {
                let col = rgba([255, 255, 255], if light { 0.65 } else { 0.55 });
                canvas.fill_circle(D2D_POINT_2F { x: p.x, y: p.y }, p.size, col)?;
            }
            "sakura" => {
                let col = rgba([249, 168, 212], 0.58);
                canvas.fill_circle(D2D_POINT_2F { x: p.x, y: p.y }, p.size, col)?;
            }
            _ => {
                let glow = 0.25 + 0.45 * (0.5 + 0.5 * p.phase.sin());
                let col = rgba([253, 224, 71], glow);
                canvas.fill_circle(D2D_POINT_2F { x: p.x, y: p.y }, p.size, col)?;
            }
        }
    }
    Ok(())
}

fn read_cpu_times() -> Option<(u64, u64)> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()? };
    let to_u64 = |ft: FILETIME| ((ft.dwHighDateTime as u64) << 32) | (ft.dwLowDateTime as u64);
    let idle = to_u64(idle);
    let total = to_u64(kernel).saturating_add(to_u64(user));
    Some((idle, total))
}

fn read_memory_load_pct() -> f32 {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut status) }.is_ok() {
        status.dwMemoryLoad as f32
    } else {
        f32::NAN
    }
}

fn select_monitor_index(monitors: &[Monitor], key: &str) -> Option<usize> {
    if monitors.is_empty() {
        return None;
    }
    if key.eq_ignore_ascii_case("secondary") {
        monitors.iter().position(|m| !m.primary).or(Some(0))
    } else {
        monitors.iter().position(|m| m.primary).or(Some(0))
    }
}

/// 将桌面小组件窗口置于壁纸层（含 Wallpaper Engine 等动态壁纸与 WorkerW）之上、
/// 所有普通应用窗口之下，避免动态壁纸遮挡桌面小组件，同时绝不提升到普通软件之上。
fn place_above_wallpaper(hwnd: HWND, backdrop: Option<HWND>) {
    unsafe {
        let mut desktop_anchor = GetShellWindow();
        // 动态壁纸（如 Wallpaper Engine）运行时，承载图标的 SHELLDLL_DefView 可能位于 WorkerW 下。
        // 严格限定窗口类为 WorkerW/Progman，防止误命中打开的文件夹或外壳扩展窗口。
        let mut icon_host = HWND::default();
        unsafe extern "system" fn find_icon_host(w: HWND, lparam: LPARAM) -> BOOL {
            if is_desktop_shell_class(w)
                && unsafe { FindWindowExW(w, None, w!("SHELLDLL_DefView"), None) }.is_ok()
            {
                let out = unsafe { &mut *(lparam.0 as *mut HWND) };
                *out = w;
                return BOOL(0);
            }
            BOOL(1)
        }
        let _ = EnumWindows(
            Some(find_icon_host),
            LPARAM((&mut icon_host as *mut HWND) as isize),
        );
        if !icon_host.0.is_null() {
            desktop_anchor = icon_host;
        }

        // 若已经紧贴桌面锚点正上方，无需触碰 Z-order，避免触发 DWM 重排或闪烁。
        if !desktop_anchor.0.is_null()
            && GetWindow(hwnd, GW_HWNDNEXT).is_ok_and(|next| next == desktop_anchor)
        {
            return;
        }

        // 默认安全兜底为 HWND_BOTTOM（绝不使用 HWND_NOTOPMOST）。
        // 取紧邻桌面锚点正上方的首个非壳层、非置顶窗口，将小组件插入在其正下方，
        // 在 Z-order 双向链表上严格保证：所有普通应用窗口 > 小组件 > 桌面锚点/壁纸。
        let mut insert_after = HWND_BOTTOM;
        if !desktop_anchor.0.is_null() {
            let mut cursor = desktop_anchor;
            for _ in 0..64 {
                let Ok(prev) = GetWindow(cursor, GW_HWNDPREV) else {
                    break;
                };
                if prev.0.is_null() {
                    break;
                }
                cursor = prev;
                if prev == hwnd || Some(prev) == backdrop || is_desktop_shell_class(prev) {
                    continue;
                }
                let ex = GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TOPMOST.0 == 0 {
                    insert_after = prev;
                }
                break;
            }
        }
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        );
    }
}

fn is_desktop_shell_class(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if len == 0 {
        return false;
    }
    let name = String::from_utf16_lossy(&buf[..len]);
    matches!(name.as_str(), "WorkerW" | "Progman")
}

/// 判断鼠标命中的顶层窗口是否位于桌面小组件层下方（如动态壁纸宿主窗），排除上层普通应用遮挡。
fn is_window_below(widget_hwnd: HWND, target_root: HWND) -> bool {
    if target_root.0.is_null() {
        return false;
    }
    let mut cursor = widget_hwnd;
    for _ in 0..32 {
        let Ok(next) = (unsafe { GetWindow(cursor, GW_HWNDNEXT) }) else {
            break;
        };
        if next.0.is_null() {
            break;
        }
        if next == target_root {
            return true;
        }
        cursor = next;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{IsWindow, IsWindowVisible};

    #[test]
    fn startup_widgets_defer_first_frame_and_allow_immediate_disable() {
        let mut cfg = AppConfig::default();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = true;
        cfg.aesthetics.ambient_particles = "off".into();
        let events = crate::host::EventSink::new(0);
        let mut module = DesktopWidgetsModule::default();
        let mut ctx = RuntimeContext {
            host: HWND::default(),
            config: &cfg,
            config_path: std::path::Path::new(""),
            events: &events,
        };
        module.on_config(&cfg, None, &mut ctx);
        assert!(module.needs_window() && module.dirty);
        assert!(module.last_bounds.is_none() && module.canvases.is_empty() && module.device.is_none());
        let mut disabled = cfg.clone();
        disabled.widgets.enabled = false;
        ctx.config = &disabled;
        module.on_config(&disabled, Some(&cfg), &mut ctx);
        assert!(!module.tick_and_render(Instant::now(), &mut ctx));
        assert!(module.canvases.is_empty() && module.device.is_none());
    }

    #[test]
    fn desktop_widgets_hit_regions_respect_lock_and_body() {
        let card = Area {
            x: 120.,
            y: 80.,
            w: 300.,
            h: 190.,
        };
        let chrome = ChromeLayout::for_card(card, [900., 600.]);
        for locked in [false, true] {
            let mut hidden_regions = vec![];
            chrome.push_hit_rects(card, locked, false, RECT::default(), 144, &mut hidden_regions);
            assert_eq!(hidden_regions.len(), if locked { 0 } else { 2 });
            assert_eq!(
                chrome.hit_test(
                    0,
                    card,
                    locked,
                    false,
                    chrome.close_center[0],
                    chrome.close_center[1]
                ),
                (!locked).then_some(ChromeHit::Card(0))
            );

            let mut regions = vec![];
            chrome.push_hit_rects(card, locked, true, RECT::default(), 144, &mut regions);
            assert_eq!(regions.len(), if locked { 1 } else { 3 });
            assert_eq!(
                chrome.hit_test(0, card, locked, true, 140., 90.),
                (!locked).then_some(ChromeHit::Card(0))
            );
            assert_eq!(chrome.hit_test(0, card, locked, true, 200., 180.), None);
            assert_eq!(
                chrome.hit_test(
                    0,
                    card,
                    locked,
                    true,
                    chrome.settings_center[0],
                    chrome.settings_center[1]
                ),
                Some(ChromeHit::Settings(0))
            );
            assert_eq!(
                chrome.hit_test(
                    0,
                    card,
                    locked,
                    true,
                    chrome.lock_center[0],
                    chrome.lock_center[1]
                ),
                Some(ChromeHit::Lock(0))
            );
            assert_eq!(
                chrome.hit_test(
                    0,
                    card,
                    locked,
                    true,
                    chrome.close_center[0],
                    chrome.close_center[1]
                ),
                Some(ChromeHit::Close(0))
            );
        }
    }

    #[test]
    #[ignore = "需要 Windows Direct3D 离屏绘制"]
    fn widget_crop_matches_full_canvas_pixels() -> windows::core::Result<()> {
        use lumi_render::offscreen::OffscreenSurface;
        let cfg = DesktopWidgets {
            enabled: true,
            adaptive_ink: false,
            material: "metal".into(),
            ..Default::default()
        };
        let work = RECT { left: 0, top: 0, right: 1280, bottom: 800 };
        let [w, h] = cfg.base_size(8);
        let mut positions = [Area::default(); 9];
        positions[8] = Area { x: 195., y: 120., w, h };
        let full = OffscreenSurface::new(1280, 800)?;
        for dpi in [96, 120, 144, 168, 192] {
            let bounds = widget_viewport(work, dpi, &positions, &cfg, false);
            let width = (bounds.right - bounds.left) as usize;
            let height = (bounds.bottom - bounds.top) as usize;
            assert!(width * height < 1280 * 800);
            let small = OffscreenSurface::new(width as u32, height as u32)?;
            let mut original = vec![0; 1280 * 800 * 4];
            let mut cropped = vec![0; width * height * 4];
            let draw = |c: &Canvas| {
                c.with_translation(195., 120., || {
                    widgets::draw_with_state(
                        c, &cfg, 8, false, &widgets::Data::default(),
                        widgets::WidgetFrameState::default(),
                    )
                })
            };
            full.draw_rgba(dpi, &mut original, draw)?;
            let factor = 96. / dpi as f32;
            small.draw_rgba(dpi, &mut cropped, |c| {
                let dx = (-bounds.left as f32 * factor).round();
                let dy = (-bounds.top as f32 * factor).round();
                c.with_translation(dx, dy, || draw(c))
            })?;
            assert!(cropped.iter().any(|&byte| byte > 0));
            let mut restored = vec![0; original.len()];
            for (y, row) in cropped.chunks_exact(width * 4).enumerate() {
                let start = ((bounds.top as usize + y) * 1280 + bounds.left as usize) * 4;
                restored[start..start + row.len()].copy_from_slice(row);
            }
            let delta = restored.iter().zip(original).map(|(a, b)| a.abs_diff(b)).max().unwrap();
            assert!(delta <= 1, "dpi={dpi} delta={delta}");
        }
        Ok(())
    }

    #[test]
    fn widget_viewport_keeps_chrome_and_fullscreen_effects_on_negative_monitor() {
        let cfg = AppConfig::default().widgets;
        let work = RECT { left: -2560, top: -200, right: 0, bottom: 1192 };
        let area = Area { x: 420., y: 220., w: 260., h: 140. };
        for dpi in [96, 120, 144, 192] {
            let crop = widget_viewport(work, dpi, &[area], &cfg, false);
            let scale = dpi as f32 / 96.;
            assert!(crop.left > work.left && crop.right < work.right);
            assert!(crop.top > work.top && crop.bottom < work.bottom);
            let chrome = ChromeLayout::for_card(area, [2560. / scale, 1392. / scale]);
            for region in [area, chrome.pill, chrome.resize_handle] {
                assert!(crop.left <= work.left + (region.x * scale).floor() as i32);
                assert!(crop.top <= work.top + (region.y * scale).floor() as i32);
                assert!(crop.right >= work.left + ((region.x + region.w) * scale).ceil() as i32);
                assert!(crop.bottom >= work.top + ((region.y + region.h) * scale).ceil() as i32);
            }
            assert_eq!(widget_viewport(work, dpi, &[area], &cfg, true), work);
        }
    }

    #[test]
    fn desktop_widgets_chrome_hover_delay_matches_spectrum() {
        let now = Instant::now();

        // 未锁定：150ms 后显现，离开后 250ms 宽限期
        let mut h = ChromeHover::default();
        assert!(!h.update(now, true, false, false));
        assert!(!h.update(now, false, false, false));
        assert!(!h.update(now, true, false, false));
        assert!(!h.update(now + Duration::from_millis(149), true, false, false));
        assert!(h.update(now + Duration::from_millis(150), true, false, false));
        assert!(h.update(now + Duration::from_millis(160), false, false, false));
        assert!(h.update(now + Duration::from_millis(400), false, false, false));
        assert!(!h.update(now + Duration::from_millis(420), false, false, false));

        // 已锁定：600ms 后显现
        let mut locked = ChromeHover::default();
        assert!(!locked.update(now, true, true, false));
        assert!(!locked.update(now + Duration::from_millis(599), true, true, false));
        assert!(locked.update(now + Duration::from_millis(600), true, true, false));

        // 拖拽/缩放等主动操作时立即显示
        let mut active = ChromeHover::default();
        assert!(active.update(now, false, false, true));
    }

    #[test]
    fn desktop_hover_press_and_release_settle_without_idle_frames() {
        let mut m = Motion::default();
        let mut now = Instant::now();
        for (hover, press, zoom, lift, opacity) in [
            (true, false, 1.015, 4., 1.),
            (true, true, 0.985, 1., 1.),
            (false, false, 1., 0., 0.72),
        ] {
            assert!(m.step(now, hover, press));
            now += Duration::from_millis(400);
            assert!(m.step(now, hover, press));
            let (z, y, a) = m.visual(true);
            assert!((z - zoom).abs() < 0.0001 && y == lift && a == opacity);
            assert!(!m.step(now, hover, press));
        }
    }

    #[test]
    fn focus_preserves_subseconds_and_stops_once_after_sleep() {
        let mut module = DesktopWidgetsModule::default();
        let start = Instant::now();
        module.focus_running = true;
        module.focus_remaining_secs = 3;
        module.focus_last_tick = Some(start);
        module.advance_focus(start + Duration::from_millis(1900));
        assert_eq!(module.focus_remaining_secs, 2);
        module.advance_focus(start + Duration::from_millis(2050));
        assert_eq!(module.focus_remaining_secs, 1);
        module.advance_focus(start + Duration::from_secs(60));
        assert_eq!(module.focus_remaining_secs, 0);
        assert!(!module.focus_running);
        module.dirty = false;
        module.advance_focus(start + Duration::from_secs(61));
        assert!(!module.dirty);
    }

    #[test]
    fn desktop_widgets_redraw_at_visible_time_precision() {
        let mut module = DesktopWidgetsModule::default();
        let time = SYSTEMTIME {
            wDay: 1,
            wHour: 12,
            ..Default::default()
        };
        let second = SYSTEMTIME { wSecond: 1, ..time };
        let minute = SYSTEMTIME { wMinute: 1, ..time };
        let tomorrow = SYSTEMTIME { wDay: 2, ..time };
        assert_eq!(module.time_key(time), module.time_key(second));
        assert_ne!(module.time_key(time), module.time_key(minute));
        module.config.clock_show_seconds = true;
        assert_ne!(module.time_key(time), module.time_key(second));
        module.config.clock_enabled = false;
        assert_eq!(module.time_key(time), module.time_key(minute));
        assert_ne!(module.time_key(time), module.time_key(tomorrow));
    }

    #[test]
    #[ignore = "需要交互式 Windows 桌面和 Direct3D，短暂显示测试时钟"]
    fn desktop_widgets_pause_while_fullscreen_and_release() {
        let mut cfg = AppConfig::default();
        cfg.aesthetics.ambient_particles = "off".into();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = true;
        cfg.widgets.fullscreen_pause = false;
        cfg.aesthetics.real_backdrop_blur = true;
        let events = crate::host::EventSink::new(0);
        let mut module = DesktopWidgetsModule::default();
        let apply = |module: &mut DesktopWidgetsModule, config: &AppConfig| {
            let mut ctx = RuntimeContext {
                host: HWND::default(),
                config,
                config_path: std::path::Path::new(""),
                events: &events,
            };
            module.on_config(config, None, &mut ctx);
            module.tick_and_render(Instant::now(), &mut ctx);
        };
        module.fullscreen = true;
        apply(&mut module, &cfg);
        let hwnd = module.canvases.first().unwrap().window.hwnd();
        // 只查询本测试创建的窗口，无需真实切入全屏程序。
        let visible = || unsafe { IsWindowVisible(hwnd).as_bool() };
        assert!(visible());
        cfg.widgets.fullscreen_pause = true;
        apply(&mut module, &cfg);
        assert!(!visible());
        assert!(module.device.is_none() && module.lyrics_engines.is_empty());
        let mut ctx = RuntimeContext {
            host: HWND::default(),
            config: &cfg,
            config_path: std::path::Path::new(""),
            events: &events,
        };
        module.on_event(&LumiEvent::FullscreenStateChanged(false), &mut ctx);
        assert!(module.dirty && !visible());
        module.tick_and_render(Instant::now(), &mut ctx);
        assert!(visible() && !module.dirty);
        let source = WPARAM(hwnd.0 as usize);
        let area = module.canvases[0].positions[0];
        let pointer = |canvas: &MonitorCanvas, x: f32, y: f32| {
            let point = canvas.dip_to_screen(x, y);
            let local_x = point.x - canvas.viewport.left;
            let local_y = point.y - canvas.viewport.top;
            LPARAM((local_x as isize & 0xffff) | ((local_y as isize & 0xffff) << 16))
        };
        let down = pointer(&module.canvases[0], area.x + 16., area.y + 12.);
        assert!(module.on_window_message(OVERLAY_MOUSE_PRESS, source, down, &mut ctx));
        assert!(module.is_dragging());
        assert!(module.on_window_message(OVERLAY_CAPTURE_LOST, source, LPARAM(0), &mut ctx));
        assert!(module.config.card(0).center.is_none());
        let down = pointer(&module.canvases[0], area.x + 16., area.y + 12.);
        assert!(module.on_window_message(OVERLAY_MOUSE_PRESS, source, down, &mut ctx));
        let up = pointer(&module.canvases[0], area.x + 96., area.y + 44.);
        assert!(module.on_window_message(OVERLAY_MOUSE_CLICK, source, up, &mut ctx));
        assert!(module.config.card(0).center.is_some());
        cfg.widgets.ambient = true;
        cfg.aesthetics.ambient_particles = "auto_weather".into();
        apply(&mut module, &cfg);
        assert_eq!(
            module.canvases.iter().filter(|c| c.particle_target).count(),
            1
        );
        let start = module.last_particle_frame.unwrap();
        assert!(!module.advance_particles(start + Duration::from_millis(16)));
        assert!(module.advance_particles(start + Duration::from_millis(33)));
        assert!(!module.advance_particles(start + Duration::from_millis(34)));
        // 静默环境态下仍保留局部命中区，悬停卡片时浮现胶囊并支持直接编辑。
        assert!(
            module
                .canvases
                .iter()
                .any(|c| !c.passthrough && !c.hit_regions.is_empty())
        );
        cfg.widgets.enabled = false;
        cfg.aesthetics.ambient_particles = "off".into();
        apply(&mut module, &cfg);
        assert!(module.canvases.is_empty() && module.device.is_none());
        assert!(!unsafe { IsWindow(hwnd) }.as_bool());
    }

    #[test]
    fn builds_multi_platform_ai_quota_snapshots() {
        use lumi_core::event::{QuotaBalanceDetails, QuotaSnapshot, QuotaStatus};

        let snaps = vec![
            QuotaSnapshot {
                provider: "antigravity".into(),
                source_account: "Work".into(),
                account_label: "Work · Claude/GPT 本周".into(),
                used: 50.0,
                limit: 100.0,
                unit: "%".into(),
                reset_at: Some("01-03 05:01".into()),
                window_seconds: Some(604_800),
                balance_details: None,
                status: QuotaStatus::Ok,
                accent_rgb: Some([78, 139, 255]),
            },
            QuotaSnapshot {
                provider: "antigravity".into(),
                source_account: "Work".into(),
                account_label: "Work · Gemini 5 小时".into(),
                used: 23.0,
                limit: 100.0,
                unit: "%".into(),
                reset_at: Some("12-30 06:41".into()),
                window_seconds: Some(18_000),
                balance_details: None,
                status: QuotaStatus::Ok,
                accent_rgb: None,
            },
            QuotaSnapshot {
                provider: "deepseek".into(),
                source_account: "DeepSeek".into(),
                account_label: "DeepSeek".into(),
                used: 9.16,
                limit: 0.0,
                unit: "CNY".into(),
                reset_at: None,
                window_seconds: None,
                balance_details: Some(QuotaBalanceDetails {
                    granted: Some(0.0),
                    topped_up: Some(9.16),
                }),
                status: QuotaStatus::Ok,
                accent_rgb: None,
            },
        ];

        let platforms = build_ai_quota_platforms(&snaps);
        assert_eq!(platforms.len(), 2);
        assert_eq!(platforms[0].label, "Work");
        match &platforms[0].kind {
            widgets::AiQuotaPlatformKind::Rings { rows } => {
                assert_eq!(rows.len(), 2);
                assert_eq!(rows[0].name, "Claude/GPT 本周");
                assert_eq!(rows[0].remaining_pct, 50);
                assert_eq!(rows[1].name, "Gemini 5 小时");
                assert_eq!(rows[1].remaining_pct, 77);
            }
            _ => panic!("expected rings"),
        }
        assert_eq!(platforms[1].label, "DeepSeek");
        match &platforms[1].kind {
            widgets::AiQuotaPlatformKind::Balance {
                currency,
                symbol,
                total,
                gift,
                topup,
                low_warning,
            } => {
                assert_eq!(currency, "CNY");
                assert_eq!(symbol, "¥");
                assert_eq!(total, "9.16");
                assert_eq!(gift, "0.00");
                assert_eq!(topup, "9.16");
                assert!(!low_warning);
            }
            _ => panic!("expected balance"),
        }
    }

    #[test]
    fn audio_endpoint_snapshots_prioritize_default_render_and_capture() {
        let ep = |id: &str, name: &str, flow: lumi_audio::AudioFlow, is_default: bool, volume: f32| {
            lumi_audio::AudioEndpoint {
                id: id.into(),
                raw_name: name.into(),
                display_name: name.into(),
                icon: None,
                flow,
                is_default,
                volume,
                muted: false,
            }
        };
        let render = vec![
            ep("r1", "Studio Display", lumi_audio::AudioFlow::Render, false, 0.4),
            ep("r2", "扬声器 (Realtek)", lumi_audio::AudioFlow::Render, true, 0.8),
        ];
        let capture = vec![
            ep("c1", "Blue Yeti", lumi_audio::AudioFlow::Capture, true, 0.65),
            ep("c2", "麦克风 (USB)", lumi_audio::AudioFlow::Capture, false, 0.5),
        ];
        let snaps = build_audio_endpoint_snapshots(render, capture);
        assert_eq!(snaps.len(), 4);
        assert_eq!(snaps[0].id, "r2");
        assert_eq!(snaps[0].app_name, "扬声器 (Realtek)");
        assert_eq!(snaps[1].id, "c1");
        assert_eq!(snaps[1].app_name, "麦克风 · Blue Yeti");
        assert_eq!(snaps[2].id, "r1");
        assert_eq!(snaps[2].app_name, "播放 · Studio Display");
        assert_eq!(snaps[3].id, "c2");
        assert_eq!(snaps[3].app_name, "麦克风 (USB)");
    }

    #[test]
    fn mixer_session_index_matches_id_and_fallback_index() {
        let sessions = vec![
            widgets::MixerSessionSnapshot {
                id: "{session-a}".into(),
                app_name: "Chrome".into(),
                volume: 0.8,
                muted: false,
            },
            widgets::MixerSessionSnapshot {
                id: "".into(),
                app_name: "Music".into(),
                volume: 0.5,
                muted: true,
            },
        ];
        assert_eq!(find_mixer_session_index(&sessions, "{session-a}"), Some(0));
        assert_eq!(find_mixer_session_index(&sessions, "1"), Some(1));
        assert_eq!(find_mixer_session_index(&sessions, "5"), None);
        assert_eq!(find_mixer_session_index(&sessions, "missing"), None);
    }

    #[test]
    fn teardown_releases_mixer_mail_and_quota_state() {
        let mut module = DesktopWidgetsModule::default();
        module.ai_quota_platforms.push(widgets::AiQuotaPlatformSnapshot {
            label: "Work".into(),
            status: "ok".into(),
            kind: widgets::AiQuotaPlatformKind::Rings { rows: Vec::new() },
        });
        module.ai_quota_active_idx[0] = 2;
        module.ai_quota_overview[0] = true;
        module.mixer_sessions.push(widgets::MixerSessionSnapshot {
            id: "{s1}".into(),
            app_name: "App".into(),
            volume: 0.5,
            muted: false,
        });
        module.mixer_poll_in_flight = true;
        module.last_mixer_poll = Some(Instant::now());
        let (_m_tx, m_rx) = std::sync::mpsc::channel();
        module.mixer_rx = Some(m_rx);
        module.mail = Some(widgets::MailWidgetSnapshot {
            account_label: "Inbox".into(),
            unread_count: 3,
            latest_subject: "Hello".into(),
            authorized: true,
        });
        module.mail_poll_in_flight = true;
        module.last_mail_poll = Some(Instant::now());
        let (_mail_tx, mail_rx) = std::sync::mpsc::channel();
        module.mail_rx = Some(mail_rx);

        module.teardown();

        assert!(module.ai_quota_platforms.is_empty());
        assert_eq!(module.ai_quota_active_idx[0], 0);
        assert!(!module.ai_quota_overview[0]);
        assert!(module.mixer_sessions.is_empty());
        assert!(module.mixer_rx.is_none());
        assert!(!module.mixer_poll_in_flight);
        assert!(module.last_mixer_poll.is_none());
        assert!(module.mail.is_none());
        assert!(module.mail_rx.is_none());
        assert!(!module.mail_poll_in_flight);
        assert!(module.last_mail_poll.is_none());
    }
}

/// 将宿主 `QuotaSnapshot` 列表按 `(provider, source_account)` 聚合为桌面组件多平台快照。
/// 自动区分周期限额圆环与金额计费余额，并剥离疑似敏感字符串。
fn build_ai_quota_platforms(
    snaps: &[lumi_core::event::QuotaSnapshot],
) -> Vec<widgets::AiQuotaPlatformSnapshot> {
    use lumi_core::event::QuotaStatus;

    let mut groups: Vec<(String, String, Vec<&lumi_core::event::QuotaSnapshot>)> = Vec::new();
    for item in snaps {
        if let Some((_, _, list)) = groups
            .iter_mut()
            .find(|(p, a, _)| p == &item.provider && a == &item.source_account)
        {
            list.push(item);
        } else {
            groups.push((
                item.provider.clone(),
                item.source_account.clone(),
                vec![item],
            ));
        }
    }

    let safe_label = |provider: &str, account: &str| -> String {
        let candidate = if !account.trim().is_empty() {
            account.trim()
        } else {
            provider.trim()
        };
        let lower = candidate.to_ascii_lowercase();
        if candidate.is_empty()
            || lower.contains('@')
            || lower.contains("sk-")
            || lower.contains("token")
            || lower.contains("secret")
        {
            if provider.trim().is_empty() {
                "AI 平台".to_string()
            } else {
                provider.trim().to_string()
            }
        } else {
            candidate.to_string()
        }
    };

    groups
        .into_iter()
        .map(|(provider, account, items)| {
            let lead = items[0];
            let label = safe_label(&provider, &account);
            let prov_lower = provider.trim().to_ascii_lowercase();
            let is_balance = lead.balance_details.is_some()
                || matches!(prov_lower.as_str(), "deepseek" | "kimi" | "moonshot")
                || (lead.limit <= 0.0 && !lead.unit.trim().is_empty() && lead.unit.trim() != "%");

            let status = if items.iter().any(|q| matches!(q.status, QuotaStatus::Error(_))) {
                "error"
            } else if items.iter().any(|q| matches!(q.status, QuotaStatus::Exhausted)) {
                "warning"
            } else if items.iter().any(|q| matches!(q.status, QuotaStatus::Warning)) {
                "warning"
            } else {
                "ok"
            };

            let kind = if is_balance {
                let raw_unit = lead.unit.trim();
                let currency = if raw_unit.is_empty() || raw_unit == "余额" {
                    "CNY".to_string()
                } else {
                    raw_unit.to_string()
                };
                let symbol = match currency.to_ascii_uppercase().as_str() {
                    "CNY" | "RMB" => "¥".to_string(),
                    "USD" => "$".to_string(),
                    _ => "".to_string(),
                };
                let total_val = if lead.used.is_finite() {
                    lead.used.max(0.0)
                } else {
                    0.0
                };
                let details = lead.balance_details;
                let gift_val = details.and_then(|d| d.granted).filter(|v| v.is_finite()).unwrap_or(0.0).max(0.0);
                let topup_val = details
                    .and_then(|d| d.topped_up)
                    .filter(|v| v.is_finite())
                    .unwrap_or(total_val)
                    .max(0.0);
                let low_warning = matches!(lead.status, QuotaStatus::Warning | QuotaStatus::Exhausted)
                    || total_val <= 2.0;
                widgets::AiQuotaPlatformKind::Balance {
                    currency,
                    symbol,
                    total: format!("{total_val:.2}"),
                    gift: format!("{gift_val:.2}"),
                    topup: format!("{topup_val:.2}"),
                    low_warning,
                }
            } else {
                let mut rows = Vec::new();
                for item in items {
                    if !item.limit.is_finite() || !item.used.is_finite() || item.limit <= 0.0 {
                        continue;
                    }
                    let remaining_pct = (((item.limit - item.used) / item.limit) * 100.0)
                        .clamp(0.0, 100.0)
                        .round() as u8;
                    let name = item
                        .account_label
                        .strip_prefix(&item.source_account)
                        .and_then(|rest| rest.strip_prefix(" · "))
                        .unwrap_or(&item.account_label)
                        .trim();
                    let row_name = if name.is_empty() {
                        label.clone()
                    } else {
                        name.to_string()
                    };
                    rows.push(widgets::AiQuotaRingRow {
                        name: row_name,
                        remaining_pct,
                        reset_hint: item
                            .reset_at
                            .as_deref()
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or("—")
                            .to_string(),
                        color_rgb: item.accent_rgb,
                    });
                    if rows.len() == 4 {
                        break;
                    }
                }
                widgets::AiQuotaPlatformKind::Rings { rows }
            };

            widgets::AiQuotaPlatformSnapshot {
                label,
                status: status.to_string(),
                kind,
            }
        })
        .collect()
}

/// 将系统播放设备与麦克风列表整理为桌面组件音频通道快照：
/// 优先展示默认播放设备与默认麦克风，随后按播放、麦克风顺序展示其余活动设备。
fn build_audio_endpoint_snapshots(
    mut render: Vec<lumi_audio::AudioEndpoint>,
    mut capture: Vec<lumi_audio::AudioEndpoint>,
) -> Vec<widgets::MixerSessionSnapshot> {
    let take_primary = |list: &mut Vec<lumi_audio::AudioEndpoint>| {
        let idx = list.iter().position(|e| e.is_default).or_else(|| (!list.is_empty()).then_some(0))?;
        Some(list.remove(idx))
    };
    let mut ordered = Vec::with_capacity(render.len() + capture.len());
    if let Some(primary_render) = take_primary(&mut render) {
        ordered.push(primary_render);
    }
    if let Some(primary_capture) = take_primary(&mut capture) {
        ordered.push(primary_capture);
    }
    ordered.extend(render);
    ordered.extend(capture);
    ordered
        .into_iter()
        .map(|ep| widgets::MixerSessionSnapshot {
            id: ep.id,
            app_name: format_audio_endpoint_label(&ep.display_name, ep.flow),
            volume: ep.volume,
            muted: ep.muted,
        })
        .collect()
}

fn format_audio_endpoint_label(raw: &str, flow: lumi_audio::AudioFlow) -> String {
    let name = raw.trim();
    if name.is_empty() {
        return match flow {
            lumi_audio::AudioFlow::Render => "播放设备".into(),
            lumi_audio::AudioFlow::Capture => "麦克风".into(),
        };
    }
    let lower = name.to_ascii_lowercase();
    match flow {
        lumi_audio::AudioFlow::Render => {
            let has_hint = name.contains("扬声器")
                || name.contains("耳机")
                || name.contains("音箱")
                || name.contains("播放")
                || name.contains("输出")
                || lower.contains("speaker")
                || lower.contains("headphone")
                || lower.contains("headset");
            if has_hint {
                name.to_string()
            } else {
                format!("播放 · {name}")
            }
        }
        lumi_audio::AudioFlow::Capture => {
            let has_hint = name.contains("麦克风")
                || name.contains("话筒")
                || name.contains("录音")
                || name.contains("输入")
                || lower.contains("mic")
                || lower.contains("input");
            if has_hint {
                name.to_string()
            } else {
                format!("麦克风 · {name}")
            }
        }
    }
}

/// 根据 `mixer.mute:{key}` / `mixer.adjust:{key}` 中的 key 定位会话索引，兼容 ID 与下标回退。
fn find_mixer_session_index(sessions: &[widgets::MixerSessionSnapshot], key: &str) -> Option<usize> {
    if let Some(pos) = sessions.iter().position(|s| s.id.trim() == key) {
        return Some(pos);
    }
    key.parse::<usize>().ok().filter(|&idx| idx < sessions.len())
}

/// 仅从本地邮箱缓存读取摘要信息（严格不拉取正文与凭据）。
fn load_cached_mail_summary() -> Option<widgets::MailWidgetSnapshot> {
    let accounts = lumi_mail::inbox::accounts().ok()?;
    let account = accounts.first()?;
    let account_label = if account.label.trim().is_empty() {
        account.username.clone()
    } else {
        account.label.clone()
    };
    let cached = lumi_mail::inbox::cached_list(account)?;
    let visible: Vec<_> = cached.entries.iter().filter(|e| !e.trashed).collect();
    let unread_count = visible.iter().filter(|e| !e.seen).count() as u32;
    let latest_subject = visible
        .iter()
        .find(|e| !e.seen)
        .map(|e| e.subject.clone())
        .unwrap_or_default();
    Some(widgets::MailWidgetSnapshot {
        account_label,
        unread_count,
        latest_subject,
        authorized: true,
    })
}
