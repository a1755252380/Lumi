use crate::NetGuardWindow;
use slint::ComponentHandle;

/// 独立无边框窗口模式下，拖动自定义标题栏移动窗口
#[cfg(windows)]
pub fn start_window_drag(win: &NetGuardWindow) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTCAPTION, SendMessageW, WM_NCLBUTTONDOWN};

    if let Some(hwnd) = lumi_sdk::panel::hwnd(win.window()) {
        unsafe {
            ReleaseCapture();
            SendMessageW(hwnd.0, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
        }
    }
}

#[cfg(not(windows))]
pub fn start_window_drag(_win: &NetGuardWindow) {}
