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
    window::OverlayWindow,
};
use windows::{
    Win32::{
        Foundation::{BOOL, FILETIME, HWND, LPARAM, RECT},
        Graphics::Direct2D::Common::D2D_POINT_2F,
        System::{
            SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
            Threading::GetSystemTimes,
        },
        UI::WindowsAndMessaging::{
            EnumWindows, FindWindowExW, GW_HWNDPREV, GWL_EXSTYLE, GetClassNameW, GetShellWindow,
            GetWindow, GetWindowLongPtrW, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOOWNERZORDER, SWP_NOSIZE, SetWindowPos, WS_EX_TOPMOST,
        },
    },
    core::w,
};

use crate::runtime::{FeatureModule, RuntimeContext};

/// 独立桌面小组件画布与微氛围粒子模块（挂载在桌面层，纯 D2D/DirectComposition，零 WebView）。
///
/// 遵循按需加载原则：仅在用户开启桌面小组件或微氛围粒子时创建窗口，关闭后立即销毁释放显存；
/// 全屏应用/游戏时自动暂停提交渲染帧。
pub struct DesktopWidgetsModule {
    config: DesktopWidgets,
    particles_mode: String,
    light_override: Option<bool>,
    blocks: Vec<Area>,
    last_bounds: Option<Instant>,
    weather: Option<WeatherSnapshot>,
    devices: Vec<lumi_core::event::WirelessDevice>,
    editing: bool,
    fullscreen: bool,
    window: Option<OverlayWindow>,
    device: Option<Device>,
    monitor_area: RECT,
    media: Option<MediaSessionInfo>,
    spectrum: [f32; 8],
    weather_code: Option<u16>,
    cpu_pct: f32,
    mem_pct: f32,
    prev_cpu_idle: u64,
    prev_cpu_total: u64,
    last_sys_poll: Option<Instant>,
    last_draw: Option<Instant>,
    particles: Vec<Particle>,
    dirty: bool,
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
            blocks: vec![],
            last_bounds: None,
            weather: None,
            devices: vec![],
            editing: false,
            fullscreen: false,
            window: None,
            device: None,
            monitor_area: RECT::default(),
            media: None,
            spectrum: [0.0; 8],
            weather_code: None,
            cpu_pct: 0.0,
            mem_pct: 0.0,
            prev_cpu_idle: 0,
            prev_cpu_total: 0,
            last_sys_poll: None,
            last_draw: None,
            particles: Vec::new(),
            dirty: false,
        }
    }
}

impl DesktopWidgetsModule {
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
        let has_widget = self.config.enabled && self.config.switches().contains(&true);
        has_widget || self.active_particles() != "off"
    }

    fn teardown(&mut self) {
        self.window = None;
        self.device = None;
        self.particles.clear();
        self.dirty = false;
    }

    fn ensure_window(&mut self, host: HWND) {
        let now = Instant::now();
        if self
            .last_bounds
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(500))
        {
            return;
        }
        self.last_bounds = Some(now);
        let editing = desktop_layout::editing();
        if editing != self.editing {
            self.editing = editing;
            if editing && let Some(window) = &mut self.window {
                window.set_visible(false)
            }
            self.dirty = true;
        }
        let monitors = lumi_core::display::monitors();
        let chosen = select_monitor(&monitors, &self.config.monitor);
        let Some(monitor) = chosen else {
            return;
        };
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
        if self.blocks != blocks {
            self.blocks = blocks;
            self.dirty = true;
        }
        if self.window.is_some() && self.monitor_area == bounds {
            return;
        }
        self.teardown();
        match OverlayWindow::new_background(host, bounds) {
            Ok(win) => {
                place_above_wallpaper(win.hwnd());
                self.monitor_area = bounds;
                self.window = Some(win);
                self.dirty = true;
            }
            Err(err) => {
                eprintln!("Unable to create desktop widgets overlay: {err}");
            }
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
        if !self.config.enabled || !self.config.system_ring_enabled {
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

    fn render(&mut self) {
        if self.editing || self.window.is_none() {
            return;
        }
        if self.device.is_none() {
            match Device::new() {
                Ok(dev) => self.device = Some(dev),
                Err(_) => return,
            }
        }
        let light = self
            .light_override
            .unwrap_or_else(theme::is_apps_light_theme);
        let blocks = &self.blocks;
        let weather = self.weather.as_ref();
        let devices = &self.devices;
        let cfg = self.config.clone();
        let media = self.media.clone();
        let spectrum = self.spectrum;
        let cpu_pct = self.cpu_pct;
        let mem_pct = self.mem_pct;
        let particle_mode = self.active_particles();
        let particles = self.particles.clone();

        let (Some(window), Some(device)) = (self.window.as_mut(), self.device.as_ref()) else {
            return;
        };

        let _ = window.draw(device, move |canvas, width, height| {
            if particle_mode != "off" {
                draw_particles(canvas, particle_mode, &particles, light)?;
            }
            if cfg.enabled {
                let positions = desktop_layout::layout(&cfg, [width, height], blocks);
                let data = widgets::Data {
                    media: media.as_ref(),
                    spectrum,
                    cpu: cpu_pct,
                    mem: mem_pct,
                    weather,
                    devices,
                };
                for (i, area) in positions.iter().enumerate() {
                    if area.w > 0. {
                        canvas.with_translation(area.x, area.y, || {
                            let scale = cfg.scale(i);
                            canvas.with_jelly_transform(0., 0., scale, scale, 0., 0., || {
                                widgets::draw(canvas, &cfg, i, light, &data)
                            })
                        })?;
                    }
                }
            }
            Ok(())
        });
        let visible = !self.editing && !(self.fullscreen && self.config.fullscreen_pause);
        window.set_visible(visible);
        if visible {
            place_above_wallpaper(window.hwnd());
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
        self.config = config.widgets.clone();
        self.particles_mode = config.aesthetics.ambient_particles.clone();
        self.last_bounds = None;
        if self.needs_window() {
            self.ensure_window(ctx.host);
            let now = Instant::now();
            self.poll_system_metrics(now);
            if self.active_particles() != "off"
                && let Some(win) = &self.window
                && let Ok((w, h)) = win.client_size_dips()
            {
                self.ensure_particles(w, h);
            }
            self.dirty = true;
            if !self.editing && !(self.fullscreen && self.config.fullscreen_pause) {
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
                if let Some(win) = &mut self.window {
                    win.set_visible(!self.editing && !(*full && self.config.fullscreen_pause));
                }
            }
            LumiEvent::MediaUpdated(media) => {
                self.media = media.clone();
                if self.config.enabled && self.config.lyric_card_enabled {
                    self.dirty = true;
                }
            }
            LumiEvent::SpectrumReady(bins) => {
                if self.config.enabled && self.config.lyric_card_enabled {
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
                if self.config.enabled && self.config.lyric_card_enabled {
                    self.dirty = true;
                }
            }
            LumiEvent::DeviceUpdated(devices) => {
                self.devices.clone_from(devices);
                self.dirty |= self.config.enabled && self.config.battery_enabled;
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
            _ => {}
        }
    }

    fn tick_and_render(&mut self, now: Instant, ctx: &mut RuntimeContext<'_>) -> bool {
        if !self.needs_window() {
            return false;
        }
        if self.fullscreen && self.config.fullscreen_pause {
            return false;
        }
        self.ensure_window(ctx.host);
        if self.editing {
            return false;
        }
        self.poll_system_metrics(now);

        let particles_active = self.active_particles() != "off";
        let min_interval = if particles_active {
            Duration::from_millis(33)
        } else if self.config.clock_enabled && self.config.clock_show_seconds {
            Duration::from_millis(500)
        } else {
            Duration::from_secs(1)
        };

        let elapsed = self
            .last_draw
            .map_or(min_interval, |last| now.duration_since(last));

        if particles_active && elapsed >= Duration::from_millis(28) {
            if let Some(win) = &self.window
                && let Ok((w, h)) = win.client_size_dips()
            {
                self.ensure_particles(w, h);
                self.step_particles(elapsed.as_secs_f32().clamp(0.01, 0.08), w, h);
                self.dirty = true;
            }
        } else if self.config.enabled
            && (self.config.clock_enabled
                || self.config.calendar_enabled
                || self.config.countdown_enabled)
            && elapsed >= min_interval
        {
            self.dirty = true;
        }

        if self.dirty {
            self.render();
            self.last_draw = Some(now);
        }
        particles_active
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
        0.0
    }
}

fn select_monitor<'a>(monitors: &'a [Monitor], key: &str) -> Option<&'a Monitor> {
    if key.eq_ignore_ascii_case("secondary") {
        monitors
            .iter()
            .find(|m| !m.primary)
            .or_else(|| monitors.first())
    } else {
        monitors
            .iter()
            .find(|m| m.primary)
            .or_else(|| monitors.first())
    }
}

/// 将桌面小组件窗口置于壁纸层（含 Wallpaper Engine 等动态壁纸与 WorkerW）之上、
/// 所有普通应用窗口之下，避免动态壁纸遮挡桌面小组件。
fn place_above_wallpaper(hwnd: HWND) {
    unsafe {
        let mut desktop_anchor = GetShellWindow();
        // 动态壁纸（如 Wallpaper Engine）运行时，承载图标的 SHELLDLL_DefView 可能位于 WorkerW 下。
        let mut icon_host = HWND::default();
        unsafe extern "system" fn find_icon_host(w: HWND, lparam: LPARAM) -> BOOL {
            if unsafe { FindWindowExW(w, None, w!("SHELLDLL_DefView"), None) }.is_ok() {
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

        // 从桌面锚点向上查找第一个非桌面壳层、非置顶的普通应用窗口，插入在其正下方。
        let mut insert_after = HWND_NOTOPMOST;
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
                if prev == hwnd {
                    continue;
                }
                if is_desktop_shell_class(prev) {
                    continue;
                }
                let ex = GetWindowLongPtrW(prev, GWL_EXSTYLE) as u32;
                if ex & WS_EX_TOPMOST.0 == 0 {
                    insert_after = prev;
                    break;
                }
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
