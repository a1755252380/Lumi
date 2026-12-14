use lumi_core::config::Taskbar;
use windows::{
    Win32::{
        Foundation::{BOOL, CloseHandle, HWND, LPARAM, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL,
                MONITORINFO, MonitorFromWindow,
            },
        },
        System::Threading::{
            OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
        UI::{
            Shell::{
                QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
            },
            WindowsAndMessaging::*,
        },
    },
    core::PWSTR,
};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum TaskbarMode {
    Clear,
    Blur,
    Acrylic,
    Mica,
    Solid,
    Gradient,
    #[default]
    Normal,
}

impl From<&str> for TaskbarMode {
    fn from(value: &str) -> Self {
        match value {
            "clear" => Self::Clear,
            "blur" => Self::Blur,
            "acrylic" => Self::Acrylic,
            "mica" => Self::Mica,
            "solid" => Self::Solid,
            "gradient" => Self::Gradient,
            _ => Self::Normal,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TaskbarContext {
    #[default]
    Desktop,
    Normal,
    Maximized,
    StartSearch,
    Fullscreen,
}

/// 采样当前桌面壁纸底部区域的平均色（返回 0x00BBGGRR），仅在开启壁纸取色时按需调用。
pub(crate) fn sample_wallpaper_bgr() -> Option<u32> {
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<(String, Option<u32>)>> = OnceLock::new();
    let mut buf = [0u16; 520];
    // SAFETY: SPI_GETDESKWALLPAPER 只读当前桌面壁纸路径。
    let ok = unsafe {
        SystemParametersInfoW(
            SPI_GETDESKWALLPAPER,
            buf.len() as u32,
            Some(buf.as_mut_ptr().cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    };
    if !ok {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    let path = String::from_utf16_lossy(&buf[..len]);
    if path.is_empty() {
        return None;
    }
    let cache = CACHE.get_or_init(|| Mutex::new((String::new(), None)));
    if let Ok(guard) = cache.lock()
        && guard.0 == path
    {
        return guard.1;
    }
    let sampled = image::open(&path).ok().map(|img| {
        let rgb = img.thumbnail(64, 64).to_rgb8();
        let (w, h) = rgb.dimensions();
        let start_y = (h * 4 / 5).min(h.saturating_sub(1));
        let (mut r_sum, mut g_sum, mut b_sum, mut count) = (0u64, 0u64, 0u64, 0u64);
        for y in start_y..h {
            for x in 0..w {
                let p = rgb.get_pixel(x, y);
                r_sum += p[0] as u64;
                g_sum += p[1] as u64;
                b_sum += p[2] as u64;
                count += 1;
            }
        }
        if count == 0 {
            return 0x0018_1818;
        }
        let r = (r_sum / count) as u32;
        let g = (g_sum / count) as u32;
        let b = (b_sum / count) as u32;
        (b << 16) | (g << 8) | r
    });
    if let Ok(mut guard) = cache.lock() {
        *guard = (path, sampled);
    }
    sampled
}

/// 检测系统是否处于节能模式或远程桌面会话。
pub(crate) fn system_downgrade_active(battery_saver: bool, rdp: bool) -> (bool, bool) {
    let mut is_battery_saver = false;
    if battery_saver {
        let mut status = windows::Win32::System::Power::SYSTEM_POWER_STATUS::default();
        // SAFETY: 只读电源状态结构体。
        if unsafe { windows::Win32::System::Power::GetSystemPowerStatus(&mut status) }.is_ok() {
            is_battery_saver = status.SystemStatusFlag == 1;
        }
    }
    // SAFETY: 只读系统指标。
    let is_rdp = rdp && unsafe { GetSystemMetrics(SM_REMOTESESSION) } != 0;
    (is_battery_saver, is_rdp)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Policy {
    pub enabled: bool,
    pub desktop: TaskbarMode,
    pub maximized: TaskbarMode,
    pub suspend_fullscreen: bool,
    window: TaskbarMode,
    search: TaskbarMode,
    fullscreen: Option<TaskbarMode>,
    hover: Option<TaskbarMode>,
    pub smart: bool,
    rules: Vec<(String, TaskbarMode)>,
    pub tint: Option<u32>,
    pub battery_saver_downgrade: bool,
    pub rdp_downgrade: bool,
    pub motion: String,
    pub fade_duration_ms: u32,
    pub layout_custom: bool,
    pub full_on_maximize: bool,
}

impl Policy {
    #[cfg(test)]
    pub fn new(config: &Taskbar, game_mode_suspend: bool) -> Self {
        Self::new_for_theme(config, game_mode_suspend, false)
    }

    pub fn new_for_theme(config: &Taskbar, game_mode_suspend: bool, light: bool) -> Self {
        let desktop: TaskbarMode = if config.separate_theme_modes
            && light
            && config.light_desktop_mode != "inherit"
        {
            config.light_desktop_mode.as_str().into()
        } else {
            config.desktop_mode.as_str().into()
        };
        let maximized: TaskbarMode = if config.separate_theme_modes
            && light
            && config.light_maximized_mode != "inherit"
        {
            config.light_maximized_mode.as_str().into()
        } else {
            config.maximized_mode.as_str().into()
        };
        let alpha = (config.tint_opacity.min(100) * 255 + 50) / 100;
        let tint = if config.wallpaper_tint {
            sample_wallpaper_bgr().map(|bgr| (alpha << 24) | bgr)
        } else if config.custom_tint {
            config
                .tint_hex
                .strip_prefix('#')
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .map(|rgb| (alpha << 24) | (rgb & 255) << 16 | (rgb & 0xff00) | (rgb >> 16 & 255))
        } else {
            None
        };
        Self {
            enabled: config.enabled,
            desktop,
            maximized,
            suspend_fullscreen: game_mode_suspend,
            window: if config.window_mode == "inherit" {
                desktop
            } else {
                config.window_mode.as_str().into()
            },
            search: config.search_mode.as_str().into(),
            fullscreen: (config.fullscreen_mode != "inherit")
                .then(|| config.fullscreen_mode.as_str().into()),
            hover: (config.hover_mode != "inherit").then(|| config.hover_mode.as_str().into()),
            smart: config.smart_scenes,
            rules: config
                .validated_rules()
                .unwrap_or_default()
                .into_iter()
                .map(|(key, value)| (key, value.as_str().into()))
                .collect(),
            tint,
            battery_saver_downgrade: config.battery_saver_downgrade,
            rdp_downgrade: config.rdp_downgrade,
            motion: config.motion.clone(),
            fade_duration_ms: config.show_duration_ms,
            layout_custom: config.layout != "keep",
            full_on_maximize: config.full_on_maximize,
        }
    }

    /// 当前场景是否处于分段/悬浮等自定义布局形态（由 ChromeOverlay 绘制圆角胶囊背景，避免 SWCA 整条铺满）。
    pub fn is_shaped(&self, context: TaskbarContext) -> bool {
        self.enabled
            && self.layout_custom
            && !(self.full_on_maximize
                && matches!(
                    context,
                    TaskbarContext::Maximized | TaskbarContext::Fullscreen
                ))
    }

    pub fn active(&self) -> bool {
        self.enabled
            && ([
                TaskbarContext::Desktop,
                TaskbarContext::Normal,
                TaskbarContext::Maximized,
                TaskbarContext::StartSearch,
                TaskbarContext::Fullscreen,
            ]
            .into_iter()
            .any(|scene| self.resolve(scene) != TaskbarMode::Normal)
                || self.hover.is_some_and(|m| m != TaskbarMode::Normal)
                || (self.smart
                    && self
                        .rules
                        .iter()
                        .any(|(_, mode)| *mode != TaskbarMode::Normal)))
    }

    fn apply_downgrade(&self, mode: TaskbarMode, battery_saver: bool, rdp: bool) -> TaskbarMode {
        if rdp {
            return match mode {
                TaskbarMode::Clear | TaskbarMode::Normal => mode,
                _ => TaskbarMode::Normal,
            };
        }
        if battery_saver {
            return match mode {
                TaskbarMode::Acrylic | TaskbarMode::Blur | TaskbarMode::Mica | TaskbarMode::Gradient => {
                    TaskbarMode::Solid
                }
                _ => mode,
            };
        }
        mode
    }

    pub fn resolve(&self, context: TaskbarContext) -> TaskbarMode {
        if !self.enabled {
            return TaskbarMode::Normal;
        }
        if !self.smart {
            return self.desktop;
        }
        match context {
            TaskbarContext::Desktop => self.desktop,
            TaskbarContext::Normal => self.window,
            TaskbarContext::Maximized => self.maximized,
            TaskbarContext::Fullscreen => self.fullscreen.unwrap_or(if self.suspend_fullscreen {
                TaskbarMode::Normal
            } else {
                self.maximized
            }),
            TaskbarContext::StartSearch => self.search,
        }
    }

    // 全屏和系统弹层有独立策略。应用规则只影响前台应用所在屏幕，优先于屏幕规则。
    fn resolve_target(
        &self,
        scene: TaskbarContext,
        app: Option<&str>,
        display: Option<&str>,
    ) -> TaskbarMode {
        if self.enabled
            && self.smart
            && !matches!(
                scene,
                TaskbarContext::Fullscreen | TaskbarContext::StartSearch
            )
        {
            for target in [app, display].into_iter().flatten() {
                if let Some((_, mode)) = self.rules.iter().find(|(key, _)| key == target) {
                    return *mode;
                }
            }
        }
        self.resolve(scene)
    }

    pub fn modes(
        &self,
        windows: &[(TaskbarWindow, TaskbarContext)],
    ) -> Vec<(TaskbarWindow, TaskbarMode)> {
        let (battery_saver, rdp) =
            system_downgrade_active(self.battery_saver_downgrade, self.rdp_downgrade);
        let mut cursor = windows::Win32::Foundation::POINT::default();
        let has_cursor = self.hover.is_some() && unsafe { GetCursorPos(&mut cursor) }.is_ok();
        let foreground = if self.smart && !self.rules.is_empty() {
            unsafe { GetForegroundWindow() }
        } else {
            HWND::default()
        };
        let app_monitor = if foreground.0.is_null() {
            HMONITOR::default()
        } else {
            monitor_for(foreground)
        };
        let app = if foreground.0.is_null() {
            None
        } else {
            process_image(foreground)
                .and_then(|path| path.rsplit('\\').next().map(str::to_lowercase))
        };
        windows
            .iter()
            .map(|&(bar, scene)| {
                let mut hovered = false;
                if has_cursor {
                    let mut rect = RECT::default();
                    if unsafe { GetWindowRect(bar.hwnd, &mut rect) }.is_ok() {
                        hovered = cursor.x >= rect.left
                            && cursor.x < rect.right
                            && cursor.y >= rect.top
                            && cursor.y < rect.bottom;
                    }
                }
                let raw = if hovered
                    && !matches!(scene, TaskbarContext::Fullscreen)
                    && let Some(hover_mode) = self.hover
                {
                    hover_mode
                } else if !self.smart || self.rules.is_empty() {
                    self.resolve(scene)
                } else {
                    let monitor =
                        unsafe { MonitorFromWindow(bar.hwnd, MONITOR_DEFAULTTONEAREST) };
                    let display = lumi_core::display::monitor_info(monitor)
                        .map(|info| info.name.trim_start_matches(r"\\.\").to_ascii_lowercase());
                    let current = app
                        .as_deref()
                        .filter(|_| monitor == app_monitor && scene != TaskbarContext::Desktop);
                    self.resolve_target(scene, current, display.as_deref())
                };
                (bar, self.apply_downgrade(raw, battery_saver, rdp))
            })
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskbarWindow {
    pub hwnd: HWND,
    pub(super) pid: u32,
}

impl std::hash::Hash for TaskbarWindow {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.hwnd.0.hash(state);
        self.pid.hash(state);
    }
}

impl TaskbarWindow {
    pub fn pid(self) -> u32 {
        self.pid
    }

    pub fn is_current(self) -> bool {
        window_pid(self.hwnd) == self.pid && is_taskbar_window(self.hwnd)
    }
}

pub(crate) fn is_taskbar_window(hwnd: HWND) -> bool {
    WindowClass::get(hwnd).is_taskbar()
}

struct WindowClass {
    buffer: [u16; 128],
    len: usize,
}

impl WindowClass {
    fn get(hwnd: HWND) -> Self {
        let mut buffer = [0; 128];
        let len = unsafe { GetClassNameW(hwnd, &mut buffer) } as usize;
        Self { buffer, len }
    }

    fn is(&self, name: &str) -> bool {
        self.buffer[..self.len]
            .iter()
            .copied()
            .eq(name.encode_utf16())
    }

    fn is_taskbar(&self) -> bool {
        self.is("Shell_TrayWnd") || self.is("Shell_SecondaryTrayWnd")
    }

    fn is_shell_surface(&self) -> bool {
        [
            "Progman",
            "WorkerW",
            "NotifyIconOverflowWindow",
            "TopLevelWindowForOverflowXamlIsland",
        ]
        .into_iter()
        .any(|name| self.is(name))
    }
}

struct Observations<T> {
    states: Vec<(T, TaskbarContext)>,
}

impl<T: Copy + Eq> Observations<T> {
    fn new() -> Self {
        Self { states: Vec::new() }
    }

    fn observe(&mut self, monitor: T, context: TaskbarContext) {
        if let Some((_, state)) = self.states.iter_mut().find(|(id, _)| *id == monitor) {
            *state = (*state).max(context);
        } else {
            self.states.push((monitor, context));
        }
    }

    fn context(&self, monitor: T) -> TaskbarContext {
        self.states
            .iter()
            .find(|(id, _)| *id == monitor)
            .map_or(TaskbarContext::Desktop, |(_, context)| *context)
    }
}

pub(crate) fn snapshot(smart: bool) -> Vec<(TaskbarWindow, TaskbarContext)> {
    let mut scan = Scan {
        smart,
        foreground: unsafe { GetForegroundWindow() },
        desktop: unsafe { GetShellWindow() },
        monitors: Observations::new(),
        taskbars: Vec::new(),
    };
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut scan) as isize)) };
    scan.taskbars
        .into_iter()
        .map(|(bar, monitor)| (bar, scan.monitors.context(monitor)))
        .collect()
}

struct Scan {
    smart: bool,
    foreground: HWND,
    desktop: HWND,
    monitors: Observations<HMONITOR>,
    taskbars: Vec<(TaskbarWindow, HMONITOR)>,
}

unsafe extern "system" fn visit(hwnd: HWND, state: LPARAM) -> BOOL {
    unsafe { &mut *(state.0 as *mut Scan) }.visit(hwnd);
    true.into()
}

impl Scan {
    fn visit(&mut self, hwnd: HWND) {
        let class = WindowClass::get(hwnd);
        if class.is_taskbar() {
            let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
            let pid = window_pid(hwnd);
            if !monitor.is_invalid() && pid != 0 {
                self.taskbars.push((TaskbarWindow { hwnd, pid }, monitor));
            }
            return;
        }
        // 固定材质只需找到任务栏，跳过应用进程、窗口边界与全屏检测。
        if !self.smart
            || hwnd == self.desktop
            || class.is_shell_surface()
            || !unsafe { IsWindowVisible(hwnd).as_bool() }
            || unsafe { IsIconic(hwnd).as_bool() }
        {
            return;
        }
        let foreground = hwnd == self.foreground;
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        let app_window = style & WS_EX_APPWINDOW.0 != 0;
        let shell_popup = foreground && start_or_search(hwnd, &class);
        if !shell_popup
            && (style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0
                || (!app_window && unsafe { GetWindow(hwnd, GW_OWNER) }.is_ok()))
        {
            return;
        }
        let mut cloaked = 0u32;
        let _ = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                size_of::<u32>() as u32,
            )
        };
        if cloaked != 0 {
            return;
        }
        let monitor = monitor_for(hwnd);
        if monitor.is_invalid() {
            return;
        }
        let maximized = unsafe { IsZoomed(hwnd).as_bool() };
        let context = if shell_popup {
            TaskbarContext::StartSearch
        } else if foreground && fullscreen(hwnd, monitor, maximized) {
            TaskbarContext::Fullscreen
        } else if maximized {
            TaskbarContext::Maximized
        } else {
            TaskbarContext::Normal
        };
        self.monitors.observe(monitor, context);
    }
}

fn monitor_for(hwnd: HWND) -> HMONITOR {
    unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

fn start_or_search(hwnd: HWND, class: &WindowClass) -> bool {
    if class.is("XamlExplorerHostIslandWindow") {
        return true;
    }
    // Generic WinUI/UWP classes are shared with ordinary apps. Identify their
    // shell host by executable, including the legacy SearchUI process.
    let Some(name) = process_image(hwnd) else {
        return false;
    };
    let name = name.rsplit('\\').next().unwrap_or_default();
    [
        "StartMenuExperienceHost.exe",
        "SearchHost.exe",
        "SearchApp.exe",
        "SearchUI.exe",
    ]
    .into_iter()
    .any(|candidate| name.eq_ignore_ascii_case(candidate))
        || (class.is("Windows.UI.Core.CoreWindow")
            && name.eq_ignore_ascii_case("ShellExperienceHost.exe"))
}

pub(crate) fn process_image(hwnd: HWND) -> Option<String> {
    let pid = window_pid(hwnd);
    if pid == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buffer = [0u16; 1024];
    let mut len = buffer.len() as u32;
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut len,
        )
    };
    let _ = unsafe { CloseHandle(process) };
    result.ok()?;
    Some(String::from_utf16_lossy(&buffer[..len as usize]))
}

fn fullscreen(hwnd: HWND, monitor: HMONITOR, maximized: bool) -> bool {
    if unsafe { SHQueryUserNotificationState() }
        .is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN || state == QUNS_PRESENTATION_MODE)
    {
        return true;
    }
    if maximized {
        return false;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut bounds = RECT::default();
    let rect = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut bounds).cast(),
            size_of::<RECT>() as u32,
        )
    }
    .or_else(|_| unsafe { GetWindowRect(hwnd, &mut bounds) });
    rect.is_ok()
        && unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() }
        && covers(bounds, info.rcMonitor)
}

fn covers(window: RECT, monitor: RECT) -> bool {
    window.left <= monitor.left
        && window.right >= monitor.right
        && window.top <= monitor.top
        && window.bottom >= monitor.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_scenes_and_foreground_rules_respect_fixed_mode() {
        let mut cfg = Taskbar {
            rules: "DISPLAY2=normal;Code.exe=acrylic".into(),
            search_mode: "blur".into(),
            window_mode: "blur".into(),
            fullscreen_mode: "normal".into(),
            custom_tint: true,
            tint_hex: "#123456".into(),
            tint_opacity: 50,
            ..Default::default()
        };
        let policy = Policy::new(&cfg, false);
        assert_eq!(policy.tint, Some(0x80563412));
        let target = |scene| policy.resolve_target(scene, Some("code.exe"), Some("display2"));
        assert_eq!(target(TaskbarContext::Normal), TaskbarMode::Acrylic);
        assert_eq!(target(TaskbarContext::StartSearch), TaskbarMode::Blur);
        assert_eq!(target(TaskbarContext::Fullscreen), TaskbarMode::Normal);
        assert_eq!(
            policy.resolve_target(TaskbarContext::Normal, None, Some("display2")),
            TaskbarMode::Normal
        );
        assert_eq!(policy.resolve(TaskbarContext::Normal), TaskbarMode::Blur);
        cfg.smart_scenes = false;
        let fixed = Policy::new(&cfg, true);
        for scene in [
            TaskbarContext::Normal,
            TaskbarContext::Maximized,
            TaskbarContext::StartSearch,
            TaskbarContext::Fullscreen,
        ] {
            assert_eq!(
                fixed.resolve_target(scene, Some("code.exe"), Some("display2")),
                TaskbarMode::Clear
            );
        }
        cfg.desktop_mode = "normal".into();
        assert!(!Policy::new(&cfg, true).active());
        cfg.smart_scenes = true;
        assert!(Policy::new(&cfg, true).active());
    }

    #[test]
    fn parses_all_modes_and_defaults_unknown_values_to_normal() {
        for (text, mode) in [
            ("clear", TaskbarMode::Clear),
            ("blur", TaskbarMode::Blur),
            ("acrylic", TaskbarMode::Acrylic),
            ("normal", TaskbarMode::Normal),
            ("unknown", TaskbarMode::Normal),
        ] {
            assert_eq!(TaskbarMode::from(text), mode);
        }
    }

    #[test]
    fn resolves_all_contexts_and_restores_native_style_when_disabled() {
        let config = Taskbar {
            desktop_mode: "blur".into(),
            maximized_mode: "acrylic".into(),
            ..Default::default()
        };
        let policy = Policy::new(&config, true);
        let disabled = Policy {
            enabled: false,
            ..policy.clone()
        };
        for (context, mode) in [
            (TaskbarContext::Desktop, TaskbarMode::Blur),
            (TaskbarContext::Normal, TaskbarMode::Blur),
            (TaskbarContext::Maximized, TaskbarMode::Acrylic),
            (TaskbarContext::StartSearch, TaskbarMode::Normal),
            (TaskbarContext::Fullscreen, TaskbarMode::Normal),
        ] {
            assert_eq!(policy.resolve(context), mode);
            assert_eq!(disabled.resolve(context), TaskbarMode::Normal);
        }
        assert_eq!(
            Policy::new(&config, false).resolve(TaskbarContext::Fullscreen),
            TaskbarMode::Acrylic
        );
    }

    #[test]
    fn monitors_resolve_independently_and_search_overrides_maximized_windows() {
        let mut state = Observations::new();
        let policy = Policy::new(&Taskbar::default(), true);
        state.observe(2, TaskbarContext::Maximized);
        state.observe(2, TaskbarContext::Normal);
        assert_eq!(policy.resolve(state.context(1)), TaskbarMode::Clear);
        assert_eq!(policy.resolve(state.context(2)), TaskbarMode::Acrylic);
        state.observe(1, TaskbarContext::Maximized);
        state.observe(1, TaskbarContext::StartSearch);
        assert_eq!(policy.resolve(state.context(1)), TaskbarMode::Normal);
        assert_eq!(policy.resolve(state.context(2)), TaskbarMode::Acrylic);
    }

    #[test]
    fn a_fullscreen_window_must_cover_its_monitor_including_negative_coordinates() {
        let monitor = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert!(covers(monitor, monitor));
        assert!(!covers(
            RECT {
                bottom: 1040,
                ..monitor
            },
            monitor
        ));
    }
}
