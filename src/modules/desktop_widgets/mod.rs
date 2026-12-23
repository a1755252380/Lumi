mod chrome;

use std::time::{Duration, Instant};

use lumi_core::{
    config::{AppConfig, DesktopWidgets},
    desktop_layout::{self, Area},
    display::Monitor,
    event::{LumiEvent, MediaSessionInfo, WeatherSnapshot},
    theme,
};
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

struct MonitorCanvas {
    name: String,
    work: RECT,
    full: RECT,
    dpi: u32,
    window: OverlayWindow,
    blocks: Vec<Area>,
    layout_size: Option<[f32; 2]>,
    positions: [Area; desktop_layout::CAPACITY],
    hit_regions: Vec<RECT>,
    passthrough: bool,
    visible: bool,
}

impl MonitorCanvas {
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

    fn sync_hit_regions(&mut self, cfg: &DesktopWidgets, dragging: bool) {
        let mut rects = Vec::new();
        if cfg.enabled {
            let screen = self.screen_dip();
            for (i, &area) in self.positions.iter().enumerate() {
                if area.w <= 0.0 || area.h <= 0.0 {
                    continue;
                }
                let chrome = ChromeLayout::for_card(area, screen);
                chrome.push_hit_rects(area, cfg.card(i).locked, self.work, self.dpi, &mut rects);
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
    light_override: Option<bool>,
    last_bounds: Option<Instant>,
    weather: Option<WeatherSnapshot>,
    devices: Vec<lumi_core::event::WirelessDevice>,
    companion: widgets::CompanionWidgetInfo,
    editing: bool,
    fullscreen: bool,
    motion: [Motion; desktop_layout::CAPACITY],
    chrome_alpha: [f32; desktop_layout::CAPACITY],
    hovered_hit: Option<ChromeHit>,
    interaction: Interaction,
    last_resize_click: Option<(usize, Instant)>,
    canvases: Vec<MonitorCanvas>,
    device: Option<Device>,
    media: Option<MediaSessionInfo>,
    spectrum: [f32; 8],
    weather_code: Option<u16>,
    cpu_pct: f32,
    mem_pct: f32,
    prev_cpu_idle: u64,
    prev_cpu_total: u64,
    last_sys_poll: Option<Instant>,
    wallpaper_generation: u64,
    last_draw: Option<Instant>,
    time_sample: Option<(Instant, [u16; 6])>,
    particles: Vec<Particle>,
    dirty: bool,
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
            light_override: None,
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
            motion: Default::default(),
            chrome_alpha: [0.0; desktop_layout::CAPACITY],
            hovered_hit: None,
            interaction: Interaction::None,
            last_resize_click: None,
            canvases: Vec::new(),
            device: None,
            media: None,
            spectrum: [0.0; 8],
            weather_code: None,
            cpu_pct: f32::NAN,
            mem_pct: f32::NAN,
            prev_cpu_idle: 0,
            prev_cpu_total: 0,
            last_sys_poll: None,
            wallpaper_generation: 0,
            last_draw: None,
            time_sample: None,
            particles: Vec::new(),
            dirty: false,
        }
    }
}

impl DesktopWidgetsModule {
    // 只比较可见的时间精度。保留本地日期，跨日、校时或唤醒后无需补播旧帧。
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

    fn teardown(&mut self) {
        self.cancel_gesture();
        self.motion = Default::default();
        self.chrome_alpha = [0.0; desktop_layout::CAPACITY];
        self.hovered_hit = None;
        self.interaction = Interaction::None;
        self.canvases.clear();
        self.device = None;
        self.particles.clear();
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
        if !force_all_monitors
            && self
                .last_bounds
                .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return;
        }
        self.last_bounds = Some(now);
        let editing = desktop_layout::editing();
        if editing != self.editing {
            self.editing = editing;
            if editing {
                self.cancel_gesture();
                for canvas in &mut self.canvases {
                    canvas.window.set_visible(false);
                    canvas.visible = false;
                }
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
                        full: monitor.area,
                        dpi: monitor.dpi,
                        window: win,
                        blocks,
                        layout_size: None,
                        positions: Default::default(),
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
    }

    fn recompute_layouts(&mut self) {
        let monitors = lumi_core::display::monitors();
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
                    if let Some(m_idx) = effective_cfg.card_monitor_index(i, &monitors)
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
            canvas.sync_hit_regions(&effective_cfg, dragging_idx.is_some());
        }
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
        self.dirty = true;
    }

    /// 跨多屏桌面指针检测：支持未锁定卡片整体命中，也支持已锁定卡片右上角胶囊热区唤醒（含静默环境态）。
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
                    let hit = chrome.hit_test(i, area, self.config.card(i).locked, x, y);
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
            if let Some(hit) = chrome.hit_test(i, area, self.config.card(i).locked, x, y) {
                return Some(hit);
            }
        }
        None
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
            Interaction::None => {
                let hit = self.hit_in_canvas(c_idx, screen_pt);
                Self::set_hover_cursor(hit);
                if hit != self.hovered_hit {
                    self.hovered_hit = hit;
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
            Some(ChromeHit::Settings(_) | ChromeHit::Lock(_)) => IDC_HAND,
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
        if self.editing || self.canvases.is_empty() {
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

        let light = self
            .light_override
            .unwrap_or_else(theme::is_apps_light_theme);
        let weather = self.weather.as_ref();
        let devices = &self.devices;
        let companion = &self.companion;
        let mut cfg = self.config.clone();
        if let Interaction::Resizing {
            index,
            current_scale,
            ..
        } = &self.interaction
        {
            if *index == 0 {
                cfg.clock_scale = *current_scale;
            } else {
                cfg.card_mut(*index).scale = *current_scale;
            }
        }
        let media = self.media.clone();
        let spectrum = self.spectrum;
        let cpu_pct = self.cpu_pct;
        let mem_pct = self.mem_pct;
        let particle_mode = self.active_particles();
        let particles = self.particles.clone();
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let motion = self.motion;
        let chrome_alpha = self.chrome_alpha;
        let hovered_hit = self.hovered_hit;
        let dragging_idx = match &self.interaction {
            Interaction::Dragging { index, .. } => Some(*index),
            _ => None,
        };
        let resizing_idx = match &self.interaction {
            Interaction::Resizing { index, .. } => Some(*index),
            _ => None,
        };
        let ambient = cfg.ambient;
        let visible = !self.editing && !(self.fullscreen && self.config.fullscreen_pause);

        let particle_target_name = if particle_mode != "off" {
            let monitors = lumi_core::display::monitors();
            select_monitor_index(&monitors, &self.config.monitor)
                .map(|idx| monitors[idx].name.clone())
        } else {
            None
        };

        let Some(device) = self.device.as_ref() else {
            return;
        };

        for canvas_item in &mut self.canvases {
            let monitor_area = canvas_item.work;
            let monitor_full = if canvas_item.full.right > canvas_item.full.left {
                canvas_item.full
            } else {
                canvas_item.work
            };
            let dpi = canvas_item.window.dpi();
            let dip_factor = 96.0 / dpi.max(1) as f32;
            let monitor_size = [
                ((monitor_full.right - monitor_full.left) as f32 * dip_factor).max(1.0),
                ((monitor_full.bottom - monitor_full.top) as f32 * dip_factor).max(1.0),
            ];
            let work_offset = [
                (monitor_area.left - monitor_full.left) as f32 * dip_factor,
                (monitor_area.top - monitor_full.top) as f32 * dip_factor,
            ];
            let draw_particles_here = particle_mode != "off"
                && particle_target_name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&canvas_item.name));
            let positions = canvas_item.positions;
            let screen = canvas_item.screen_dip();

            let _drawn = canvas_item.window.draw(device, |canvas, _width, _height| {
                if draw_particles_here {
                    draw_particles(canvas, particle_mode, &particles, light)?;
                }
                if cfg.enabled {
                    let data = widgets::Data {
                        media: media.as_ref(),
                        spectrum,
                        cpu: cpu_pct,
                        mem: mem_pct,
                        weather,
                        devices,
                        companion: Some(companion),
                    };
                    for (i, area) in positions.iter().enumerate() {
                        if area.w <= 0.0 || area.h <= 0.0 {
                            continue;
                        }
                        let [w, h] = cfg.base_size(i);
                        let is_active_op = dragging_idx == Some(i) || resizing_idx == Some(i);
                        let hover_val = if is_active_op {
                            1.0
                        } else {
                            motion[i].value[0]
                        };
                        let (zoom, lift, opacity) = if is_active_op {
                            (1.0, 0.0, 1.0)
                        } else {
                            motion[i].visual(ambient)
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
                        let frame_state = widgets::WidgetFrameState {
                            hover: hover_val,
                            wallpaper,
                        };
                        canvas.with_translation(origin[0], origin[1], || {
                            canvas.with_jelly_transform(0., 0., scale, scale, 0., 0., || {
                                let clip = windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F {
                                    left: -32.,
                                    top: -20.,
                                    right: w + 32.,
                                    bottom: h + 44.,
                                };
                                canvas.with_opacity(clip, opacity, || {
                                    widgets::draw_with_state(
                                        canvas,
                                        &cfg,
                                        i,
                                        light,
                                        &data,
                                        frame_state,
                                    )
                                })
                            })
                        })?;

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
        _previous: Option<&AppConfig>,
        ctx: &mut RuntimeContext<'_>,
    ) {
        if self.config != config.widgets {
            self.cancel_gesture();
            self.hovered_hit = None;
            self.chrome_alpha.fill(0.);
            self.motion = Default::default();
        }
        self.config = config.widgets.clone();
        for c in &mut self.canvases {
            c.layout_size = None;
        }
        if let Some(persona) = config.personas().current() {
            if self.companion.persona != persona.name {
                self.companion.persona = persona.name.clone();
                self.companion.message = "随时都在，想聊什么都可以找我。".into();
                self.companion.status = "随时在呢".into();
            }
        }
        self.time_sample = None;
        self.particles_mode = config.aesthetics.ambient_particles.clone();
        self.last_bounds = None;
        if self.needs_window() {
            self.ensure_windows(ctx.host, self.is_dragging());
            self.recompute_layouts();
            let now = Instant::now();
            self.poll_system_metrics(now);
            if self.active_particles() != "off"
                && let Some(first) = self.canvases.first()
                && let Ok((w, h)) = first.window.client_size_dips()
            {
                self.ensure_particles(w, h);
            }
            self.dirty = true;
            // 全屏状态不变时切换暂停开关，不会再收到全屏事件，必须同步隐藏旧帧。
            if self.editing || (self.fullscreen && self.config.fullscreen_pause) {
                for canvas in &mut self.canvases {
                    canvas.window.set_visible(false);
                    canvas.visible = false;
                }
            } else {
                self.render();
                self.last_draw = Some(now);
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
                        for canvas in &mut self.canvases {
                            canvas.window.set_visible(false);
                            canvas.visible = false;
                        }
                    } else {
                        // 先重绘当前时间和最新布局，避免恢复时闪出暂停前的内容。
                        self.last_bounds = None;
                        self.dirty = true;
                    }
                }
            }
            LumiEvent::MediaUpdated(media) => {
                self.media = media.clone();
                if self.config.enabled && self.config.shows(1) {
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
            LumiEvent::WallpaperThemeChanged(light) => {
                self.light_override = *light;
                self.dirty = true;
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
        let work = self.canvases[c_idx].work;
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
                if matches!(self.interaction, Interaction::None) && self.hovered_hit.is_some() {
                    self.hovered_hit = None;
                    self.dirty = true;
                    self.render();
                }
            }
            OVERLAY_MOUSE_RCLICK => {
                if let Some(hit) = self.hit_in_canvas(c_idx, screen_pt) {
                    let index = match hit {
                        ChromeHit::Settings(i)
                        | ChromeHit::Lock(i)
                        | ChromeHit::Resize(i)
                        | ChromeHit::Card(i) => i,
                    };
                    self.open_panel_for(index);
                }
            }
            OVERLAY_MOUSE_PRESS => {
                if let Some(hit) = self.hit_in_canvas(c_idx, screen_pt) {
                    self.hovered_hit = Some(hit);
                    Self::set_hover_cursor(Some(hit));
                    match hit {
                        ChromeHit::Settings(_) | ChromeHit::Lock(_) => {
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
                                _ => {}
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
        self.poll_system_metrics(now);

        let mut animating = false;
        let has_any_card = self
            .canvases
            .iter()
            .any(|c| c.positions.iter().any(|a| a.w > 0.0));
        if self.config.enabled && has_any_card {
            if self.config.adaptive_ink && !lumi_render::wallpaper::has_live_wallpaper() {
                let current =
                    lumi_render::wallpaper::contrast_generation(self.canvases[0].screen_dip());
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
                    | ChromeHit::Resize(i)
                    | ChromeHit::Card(i) => i,
                });

            for (i, motion) in self
                .motion
                .iter_mut()
                .take(self.config.slot_count())
                .enumerate()
            {
                let is_hover = hovered_card == Some(i);
                let is_press = pressed_card == Some(i);
                animating |= motion.step(now, is_hover, is_press);

                // 悬浮胶囊平滑淡入淡出
                let target_alpha = if is_hover { 1.0 } else { 0.0 };
                let diff = target_alpha - self.chrome_alpha[i];
                if diff.abs() > 0.02 {
                    self.chrome_alpha[i] += diff * 0.28;
                    animating = true;
                } else if self.chrome_alpha[i] != target_alpha {
                    self.chrome_alpha[i] = target_alpha;
                    animating = true;
                }
            }
            self.dirty |= animating;
        }
        let particles_active = self.active_particles() != "off";
        let min_interval = if particles_active {
            Duration::from_millis(33)
        } else if self.config.seconds_visible() {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(1)
        };

        let elapsed = self
            .last_draw
            .map_or(min_interval, |last| now.duration_since(last));

        if particles_active && elapsed >= Duration::from_millis(28) {
            if let Some(first) = self.canvases.first()
                && let Ok((w, h)) = first.window.client_size_dips()
            {
                self.ensure_particles(w, h);
                self.step_particles(elapsed.as_secs_f32().clamp(0.01, 0.08), w, h);
                self.dirty = true;
            }
        } else if self.config.enabled
            && (self.config.shows(0) || self.config.shows(4) || self.config.shows(3))
            && self
                .time_sample
                .is_none_or(|(at, _)| now.duration_since(at) >= min_interval)
        {
            let key = self.time_key(unsafe { GetLocalTime() });
            self.dirty |= self.time_sample.is_none_or(|(_, old)| old != key);
            self.time_sample = Some((now, key));
        }

        if self.dirty {
            self.render();
            self.last_draw = Some(now);
        }
        particles_active || animating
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
    fn desktop_widgets_hit_regions_respect_lock_and_body() {
        let card = Area {
            x: 120.,
            y: 80.,
            w: 300.,
            h: 190.,
        };
        let chrome = ChromeLayout::for_card(card, [900., 600.]);
        for locked in [false, true] {
            let mut regions = vec![];
            chrome.push_hit_rects(card, locked, RECT::default(), 144, &mut regions);
            assert_eq!(regions.len(), if locked { 1 } else { 3 });
            assert_eq!(
                chrome.hit_test(0, card, locked, 140., 90.),
                (!locked).then_some(ChromeHit::Card(0))
            );
            assert_eq!(chrome.hit_test(0, card, locked, 200., 180.), None);
            assert_eq!(
                chrome.hit_test(
                    0,
                    card,
                    locked,
                    chrome.lock_center[0],
                    chrome.lock_center[1]
                ),
                Some(ChromeHit::Lock(0))
            );
        }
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
        let (sender, _rx) = std::sync::mpsc::channel();
        let events = crate::host::EventSink { sender, thread: 0 };
        let mut module = DesktopWidgetsModule::default();
        let apply = |module: &mut DesktopWidgetsModule, config: &AppConfig| {
            module.on_config(
                config,
                None,
                &mut RuntimeContext {
                    host: HWND::default(),
                    config,
                    config_path: std::path::Path::new(""),
                    events: &events,
                },
            );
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
        let pointer = |x: f32, y: f32| {
            let scale = module.canvases[0].dpi as f32 / 96.;
            LPARAM(((x * scale) as isize & 0xffff) | (((y * scale) as isize & 0xffff) << 16))
        };
        let down = pointer(area.x + 16., area.y + 12.);
        let up = pointer(area.x + 96., area.y + 44.);
        assert!(module.on_window_message(OVERLAY_MOUSE_PRESS, source, down, &mut ctx));
        assert!(module.is_dragging());
        assert!(module.on_window_message(OVERLAY_CAPTURE_LOST, source, up, &mut ctx));
        assert!(module.config.card(0).center.is_none());
        assert!(module.on_window_message(OVERLAY_MOUSE_PRESS, source, down, &mut ctx));
        assert!(module.on_window_message(OVERLAY_MOUSE_CLICK, source, up, &mut ctx));
        assert!(module.config.card(0).center.is_some());
        cfg.widgets.ambient = true;
        apply(&mut module, &cfg);
        // 静默环境态下仍保留局部命中区，悬停卡片时浮现胶囊并支持直接编辑。
        assert!(
            module
                .canvases
                .iter()
                .any(|c| !c.passthrough && !c.hit_regions.is_empty())
        );
        cfg.widgets.enabled = false;
        apply(&mut module, &cfg);
        assert!(module.canvases.is_empty() && module.device.is_none());
        assert!(!unsafe { IsWindow(hwnd) }.as_bool());
    }
}
