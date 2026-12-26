use super::mailbox::Mailbox;
use std::sync::Arc;

use lumi_core::{event::LumiEvent, settings_ipc::HOST_CLASS};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, Result as WinResult, w},
};

use super::tray;

pub const SERVICE_EVENTS: u32 = WM_APP + 11;
pub const CHECK_FOREGROUND: u32 = WM_APP + 12;
pub const DISPLAY_CHANGED: u32 = WM_APP + 13;
pub const TRAY_ACTION: u32 = WM_APP + 14;
pub const RECREATE_TRAY: u32 = WM_APP + 15;
pub const SPECTRUM_EVENT: u32 = WM_APP + 16;
pub const SETTINGS_CHANGED: u32 = WM_APP + 17;
pub const ACTIVATE_EXISTING: u32 = WM_APP + 18;
pub const HOVER_CHANGED: u32 = WM_APP + 19;
pub const OUTSIDE_CLICK: u32 = WM_APP + 20;
pub const LYRICS_READY: u32 = WM_APP + 21;
pub const BRIDGE_EVENTS: u32 = WM_APP + 30;
pub const OPEN_SETTINGS: u32 = WM_APP + 32;
pub const COMPANION_EVENTS: u32 = WM_APP + 33;
pub const PACKS_CHANGED: u32 = WM_APP + 34;

pub const ACTIVATE_MESSAGE: PCWSTR = w!("Lumi.ActivateExisting");

pub const RELOAD_TIMER: usize = 1;
pub const TOAST_TIMER: usize = 3;
pub const INDICATOR_TIMER: usize = 4;
pub const HOVER_TIMER: usize = 5;
pub const PANEL_TIMER: usize = 6;
pub const LYRIC_TIMER: usize = 7;
pub const SETTINGS_SAVE_TIMER: usize = 8;
pub const OLED_TIMER: usize = 9;
pub const ROBOT_BLINK_TIMER: usize = 10;
pub const COMPANION_TIMER: usize = 11;
pub const PLUGIN_TIMER: usize = 12;
pub const PACK_RELOAD_TIMER: usize = 13;
pub const ROBOT_ACTIVITY_TIMER: usize = 15;
pub const MANAGED_SLOT_TIMER: usize = 16;
pub const BUBBLE_TIMER: usize = 17;

pub struct Host(pub HWND);

impl Host {
    pub fn new() -> WinResult<Self> {
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let icon = tray::app_icon(instance)?;
            if RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                lpszClassName: HOST_CLASS,
                hIcon: icon,
                lpfnWndProc: Some(host_proc),
                ..Default::default()
            }) == 0
            {
                return Err(windows::core::Error::from_win32());
            }
            Ok(Self(CreateWindowExW(
                WS_EX_TOOLWINDOW,
                HOST_CLASS,
                w!("Lumi Host"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                instance,
                None,
            )?))
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            registered
                if registered >= 0xC000
                    && registered == RegisterWindowMessageW(ACTIVATE_MESSAGE) =>
            {
                let _ = PostMessageW(hwnd, ACTIVATE_EXISTING, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_CREATE => {
                let registered = RegisterWindowMessageW(w!("TaskbarCreated"));
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, registered as isize);
            }
            tray::TRAY_EVENT if lp.0 as u32 == WM_LBUTTONDBLCLK => {
                let _ = PostMessageW(hwnd, OPEN_SETTINGS, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            tray::TRAY_EVENT if lp.0 as u32 == WM_RBUTTONUP => {
                let _ = PostMessageW(hwnd, TRAY_ACTION, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            registered
                if registered != 0
                    && registered == GetWindowLongPtrW(hwnd, GWLP_USERDATA) as u32 =>
            {
                let _ = PostMessageW(hwnd, RECREATE_TRAY, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            WM_SETTINGCHANGE => {
                let _ = PostMessageW(hwnd, SETTINGS_CHANGED, WPARAM(0), LPARAM(0));
            }
            WM_THEMECHANGED | WM_DWMCOMPOSITIONCHANGED => {
                let _ = PostMessageW(hwnd, SETTINGS_CHANGED, WPARAM(1), LPARAM(0));
            }
            WM_POWERBROADCAST => {
                // 在宿主消息循环更新省电策略，不重建显示设备。
                // 保留电源事件类型，避免普通电量变化触发任务栏重绘。
                let _ = PostMessageW(hwnd, DISPLAY_CHANGED, WPARAM(2), LPARAM(wp.0 as isize));
            }
            WM_DISPLAYCHANGE => {
                let _ = PostMessageW(hwnd, DISPLAY_CHANGED, WPARAM(0), LPARAM(0));
            }
            WM_DEVICECHANGE if wp.0 == DBT_DEVNODES_CHANGED as usize => {
                let _ = PostMessageW(hwnd, DISPLAY_CHANGED, WPARAM(1), LPARAM(0));
            }
            WM_CLOSE => {
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

pub fn set_timer(host: HWND, id: usize, millis: u32) -> WinResult<()> {
    if unsafe { SetTimer(host, id, millis, None) } == 0 {
        return Err(windows::core::Error::from_win32());
    }
    Ok(())
}

#[derive(Clone)]
pub struct EventSink {
    pub(crate) queue: Arc<Mailbox<LumiEvent>>,
    pub thread: u32,
}

fn snapshot(e: &LumiEvent) -> bool {
    use LumiEvent::*;
    matches!(
        e,
        ConfigChanged
            | AudioEndpointsChanged
            | AudioDefaultChanged { .. }
            | DeviceUpdated(_)
            | QuotaUpdated(_)
            | WeatherUpdated(_)
            | RecentFilesUpdated(_)
            | WorkspaceUpdated(_)
            | MediaUpdated(_)
            | MediaProgressUpdated(_)
            | SystemIndicator(_)
            | WallpaperThemeChanged(_)
            | DesktopWidgetsUpdated(_)
            | IslandFileDragHover(_)
    )
}
fn same_snapshot(a: &LumiEvent, b: &LumiEvent) -> bool {
    use LumiEvent::*;
    match (a, b) {
        (SystemIndicator(x), SystemIndicator(y)) => {
            std::mem::discriminant(x) == std::mem::discriminant(y)
        }
        (AudioDefaultChanged { flow: x, .. }, AudioDefaultChanged { flow: y, .. }) => x == y,
        _ => snapshot(a) && std::mem::discriminant(a) == std::mem::discriminant(b),
    }
}

impl EventSink {
    pub fn new(thread: u32) -> Self {
        Self {
            queue: Arc::new(Mailbox::new(thread, SERVICE_EVENTS, 256)),
            thread,
        }
    }
    pub fn send(&self, event: LumiEvent) {
        self.queue.send(event, same_snapshot, snapshot);
    }
}

#[cfg(test)]
mod queue_tests {
    use super::*;
    #[test]
    fn stalled_ui_merges_snapshots_and_bounds_batches() {
        let sink = EventSink::new(0);
        for i in 0..100000 {
            sink.send(LumiEvent::IslandFileDragHover(i % 2 == 0));
        }
        assert!(matches!(
            sink.queue.take().as_slice(),
            [LumiEvent::IslandFileDragHover(false)]
        ));
        for _ in 0..1000 {
            sink.send(LumiEvent::OpenSettings);
        }
        for _ in 0..8 {
            assert_eq!(sink.queue.take().len(), 32);
        }
        assert!(sink.queue.take().is_empty());
    }
}
