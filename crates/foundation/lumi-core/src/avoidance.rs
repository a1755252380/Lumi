use windows::Win32::{
    Foundation::{BOOL, HWND, LPARAM, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{HMONITOR, MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
    },
    UI::{
        Shell::{
            QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState,
        },
        WindowsAndMessaging::{
            EnumWindows, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
            GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed,
            WS_EX_TOOLWINDOW,
        },
    },
};

use crate::display::monitor_rect;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ForegroundState {
    #[default]
    Desktop,
    AppOpen,
    Fullscreen,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ForegroundWindow {
    pub state: ForegroundState,
    pub monitor: Option<HMONITOR>,
    pub bounds: Option<RECT>,
    pub visible_bounds: Option<RECT>,
    pub maximized: bool,
}

impl ForegroundWindow {
    pub fn fullscreen_on(self, monitor: HMONITOR) -> bool {
        self.state == ForegroundState::Fullscreen && self.monitor.is_none_or(|target| target == monitor)
    }

    pub fn fullscreen_on_dock_monitor(self, monitor: HMONITOR, single_screen: bool) -> bool {
        self.state == ForegroundState::Fullscreen
            && self.monitor.map_or(single_screen, |target| target == monitor)
    }
}

fn classify(app_open: bool, fullscreen: bool) -> ForegroundState {
    match (app_open, fullscreen) {
        (_, true) => ForegroundState::Fullscreen,
        (true, false) => ForegroundState::AppOpen,
        (false, false) => ForegroundState::Desktop,
    }
}

fn is_taskbar_class(class: &[u16]) -> bool {
    [
        "Shell_TrayWnd",
        "Shell_SecondaryTrayWnd",
        "TaskListThumbnailWnd",
        "NotifyIconOverflowWindow",
    ]
    .into_iter()
    .any(|name| class.iter().copied().eq(name.encode_utf16()))
}

/// 判断窗口是否为系统任务栏及其切换预览/溢出托盘表面。
pub fn is_taskbar_window(window: HWND) -> bool {
    if window.is_invalid() {
        return false;
    }
    let mut class = [0u16; 256];
    let len = unsafe { GetClassNameW(window, &mut class) } as usize;
    len > 0 && is_taskbar_class(&class[..len])
}

fn excluded(pid: u32, own_pid: u32, class: &[u16]) -> bool {
    pid == own_pid
        || [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
        ]
        .into_iter()
        .any(|name| class.iter().copied().eq(name.encode_utf16()))
}

fn fills_monitor(window: RECT, monitor: RECT) -> bool {
    window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

pub fn is_fullscreen() -> bool {
    foreground_state() == ForegroundState::Fullscreen
}

pub fn foreground_state() -> ForegroundState {
    foreground_window(unsafe { GetForegroundWindow() }).state
}

pub fn foreground_window(window: HWND) -> ForegroundWindow {
    let shell = unsafe { SHQueryUserNotificationState() };
    let shell_fullscreen = shell.is_ok_and(|state| {
        state == QUNS_PRESENTATION_MODE || state == QUNS_RUNNING_D3D_FULL_SCREEN
    });
    if window.is_invalid()
        || unsafe { IsIconic(window).as_bool() || !IsWindowVisible(window).as_bool() }
    {
        return ForegroundWindow { state: classify(false, shell_fullscreen), ..Default::default() };
    }
    let mut pid = 0;
    let mut class = [0; 256];
    let len = unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
        GetClassNameW(window, &mut class)
    } as usize;
    if pid == 0 || excluded(pid, std::process::id(), &class[..len]) {
        return ForegroundWindow { state: classify(false, shell_fullscreen), ..Default::default() };
    }
    let mut bounds = RECT::default();
    let bounds = unsafe { GetWindowRect(window, &mut bounds) }.ok().map(|()| bounds);
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST) };
    let maximized = unsafe { IsZoomed(window) }.as_bool();
    let fills = !maximized && bounds.is_some_and(|bounds| {
        monitor_rect(monitor).is_some_and(|area| fills_monitor(bounds, area))
    });
    ForegroundWindow {
        state: classify(true, shell_fullscreen || fills),
        monitor: (!monitor.is_invalid()).then_some(monitor),
        bounds,
        visible_bounds: visible_bounds(window).or(bounds),
        maximized,
    }
}

/// Visible top-level window bounds in physical screen coordinates.
pub fn visible_windows_on(monitor: RECT) -> Vec<RECT> {
    struct Scan {
        monitor: RECT,
        own_pid: u32,
        trace: bool,
        windows: Vec<RECT>,
    }

    unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
        // EnumWindows calls synchronously with the live Scan pointer below.
        let scan = unsafe { &mut *(data.0 as *mut Scan) };
        if unsafe {
            !IsWindowVisible(window).as_bool()
                || IsIconic(window).as_bool()
                || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0
        } {
            return true.into();
        }

        let mut pid = 0;
        let mut class = [0; 256];
        let len = unsafe {
            GetWindowThreadProcessId(window, Some(&mut pid));
            GetClassNameW(window, &mut class)
        } as usize;
        let mut cloaked = 0u32;
        if pid == 0 || excluded(pid, scan.own_pid, &class[..len]) || unsafe {
            DwmGetWindowAttribute(
                window,
                DWMWA_CLOAKED,
                (&raw mut cloaked).cast(),
                std::mem::size_of::<u32>() as u32,
            )
        }.is_err() || cloaked != 0 {
            return true.into();
        }

        if let Some(bounds) = visible_bounds(window)
            && bounds.left < scan.monitor.right
            && bounds.right > scan.monitor.left
            && bounds.top < scan.monitor.bottom
            && bounds.bottom > scan.monitor.top
        {
            scan.windows.push(bounds);
            if scan.trace {
                eprintln!("  {window:?} pid={pid} {} {bounds:?}", String::from_utf16_lossy(&class[..len]));
            }
        }
        true.into()
    }

    let mut scan = Scan {
        monitor,
        own_pid: std::process::id(),
        trace: window_avoidance_trace(),
        windows: Vec::new(),
    };
    if scan.trace {
        eprintln!("Island visible windows on {monitor:?}:");
    }
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut scan) as isize)) };
    scan.windows
}

pub fn window_avoidance_trace() -> bool {
    std::env::var_os("LUMI_TRACE_AVOIDANCE").is_some()
}

fn visible_bounds(window: HWND) -> Option<RECT> {
    let mut bounds = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut bounds).cast(),
            std::mem::size_of::<RECT>() as u32,
        )
    }
    .ok()
    .filter(|_| bounds.left < bounds.right && bounds.top < bounds.bottom)
    .map(|()| bounds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_full_monitor_on_negative_coordinates() {
        let monitor = RECT {
            left: -1920,
            top: 0,
            right: 0,
            bottom: 1080,
        };
        assert!(fills_monitor(monitor, monitor));
        assert!(!fills_monitor(
            RECT {
                bottom: 1040,
                ..monitor
            },
            monitor
        ));
    }

    #[test]
    fn excludes_shell_and_own_windows() {
        assert!(excluded(1, 1, &[]));
        assert!(excluded(
            2,
            1,
            &"WorkerW".encode_utf16().collect::<Vec<_>>()
        ));
        assert!(!excluded(2, 1, &[]));
        assert!(is_taskbar_class(&"Shell_TrayWnd".encode_utf16().collect::<Vec<_>>()));
        assert!(is_taskbar_class(&"Shell_SecondaryTrayWnd".encode_utf16().collect::<Vec<_>>()));
        assert!(is_taskbar_class(&"TaskListThumbnailWnd".encode_utf16().collect::<Vec<_>>()));
        assert!(!is_taskbar_class(&"Progman".encode_utf16().collect::<Vec<_>>()));
    }

    #[test]
    fn classifies_desktop_open_apps_and_fullscreen() {
        assert_eq!(classify(false, false), ForegroundState::Desktop);
        assert_eq!(classify(true, false), ForegroundState::AppOpen);
        assert_eq!(classify(true, true), ForegroundState::Fullscreen);
        assert_eq!(classify(false, true), ForegroundState::Fullscreen);
    }

    #[test]
    fn fullscreen_suspends_only_the_known_monitor() {
        let primary = HMONITOR(std::ptr::dangling_mut());
        let secondary = HMONITOR(2usize as *mut _);
        let active = ForegroundWindow {
            state: ForegroundState::Fullscreen,
            monitor: Some(secondary),
            ..Default::default()
        };
        assert!(!active.fullscreen_on(primary));
        assert!(active.fullscreen_on(secondary));
        assert!(ForegroundWindow { monitor: None, ..active }.fullscreen_on(primary));
        assert!(!active.fullscreen_on_dock_monitor(primary, false));
        assert!(active.fullscreen_on_dock_monitor(secondary, false));
        let unknown = ForegroundWindow { monitor: None, ..active };
        assert!(!unknown.fullscreen_on_dock_monitor(primary, false));
        assert!(!unknown.fullscreen_on_dock_monitor(secondary, false));
        assert!(unknown.fullscreen_on_dock_monitor(primary, true));
    }
}
