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
    #[default]
    Normal,
}

impl From<&str> for TaskbarMode {
    fn from(value: &str) -> Self {
        match value {
            "clear" => Self::Clear,
            "blur" => Self::Blur,
            "acrylic" => Self::Acrylic,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Policy {
    pub enabled: bool,
    pub desktop: TaskbarMode,
    pub maximized: TaskbarMode,
    pub suspend_fullscreen: bool,
}

impl Policy {
    pub fn new(config: &Taskbar, game_mode_suspend: bool) -> Self {
        Self {
            enabled: config.enabled,
            desktop: config.desktop_mode.as_str().into(),
            maximized: config.maximized_mode.as_str().into(),
            suspend_fullscreen: game_mode_suspend,
        }
    }

    pub fn resolve(self, context: TaskbarContext) -> TaskbarMode {
        if !self.enabled {
            return TaskbarMode::Normal;
        }
        match context {
            TaskbarContext::Desktop | TaskbarContext::Normal => self.desktop,
            TaskbarContext::Maximized => self.maximized,
            TaskbarContext::Fullscreen if !self.suspend_fullscreen => self.maximized,
            TaskbarContext::StartSearch | TaskbarContext::Fullscreen => TaskbarMode::Normal,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct TaskbarWindow {
    pub hwnd: HWND,
    pid: u32,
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
        window_pid(self.hwnd) == self.pid && WindowClass::get(self.hwnd).is_taskbar()
    }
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

pub(crate) fn snapshot() -> Vec<(TaskbarWindow, TaskbarContext)> {
    let mut scan = Scan {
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
        if hwnd == self.desktop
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

fn process_image(hwnd: HWND) -> Option<String> {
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
            ..policy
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
