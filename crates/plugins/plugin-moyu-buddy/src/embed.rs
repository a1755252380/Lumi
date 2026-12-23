use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;

#[cfg(windows)]
use windows::Win32::Foundation::HWND;

/// 切换独立实时预览窗口的置顶状态
#[cfg(windows)]
pub fn set_always_on_top(win: &crate::LivePreviewWindow, pinned: bool) {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };

    let win_handle = win.window().window_handle();
    let Ok(handle) = win_handle.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(h) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(h.hwnd.get() as *mut std::ffi::c_void);
    let insert_after = if pinned { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

#[cfg(not(windows))]
pub fn set_always_on_top(_win: &crate::LivePreviewWindow, _pinned: bool) {}
