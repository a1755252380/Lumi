use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;

use crate::MoyuPreviewWindow;

#[cfg(windows)]
use windows::Win32::Foundation::HWND;

/// 记录当前嵌入式挂载状态（仅在 Slint 主线程访问）
#[derive(Default)]
pub struct EmbedController {
    pub parent_hwnd: isize,
    pub original_style: Option<isize>,
}

impl EmbedController {
    pub fn is_embedded(&self) -> bool {
        self.parent_hwnd != 0
    }

    /// 获取 Slint 窗口底层 Win32 HWND
    #[cfg(windows)]
    pub fn child_hwnd(win: &MoyuPreviewWindow) -> Option<HWND> {
        let win_handle = win.window().window_handle();
        let handle = win_handle.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut std::ffi::c_void)),
            _ => None,
        }
    }

    #[cfg(not(windows))]
    pub fn child_hwnd(_win: &MoyuPreviewWindow) -> Option<isize> {
        None
    }

    /// 将 Sidecar 管理面板嵌入到设置中心宿主窗口
    #[cfg(windows)]
    pub fn attach(
        &mut self,
        win: &MoyuPreviewWindow,
        parent_hwnd: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, IsWindow, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOZORDER, SetParent, SetWindowPos, ShowWindow,
        };

        let parent = HWND(parent_hwnd as *mut std::ffi::c_void);
        if parent.0.is_null() || !unsafe { IsWindow(parent) }.as_bool() {
            self.detach(win);
            return;
        }

        // 若 HWND 已存在，先切换为无边框子窗口并挂接到宿主，避免 win.show() 闪出独立顶层窗口
        if let Some(child) = Self::child_hwnd(win) {
            unsafe {
                if self.original_style.is_none() {
                    self.original_style = Some(GetWindowLongPtrW(child, GWL_STYLE));
                }
                apply_embedded_child_style(child);
                if self.parent_hwnd != parent_hwnd {
                    let _ = SetParent(child, parent);
                }
            }
        }

        // 仅在窗口不可见时调用 win.show() 激活 Slint 渲染表面
        if !win.window().is_visible() {
            let _ = win.show();
        }
        let Some(child) = Self::child_hwnd(win) else {
            return;
        };

        // show() 之后再次强制校验无边框子窗口样式并同步几何尺寸
        unsafe {
            if self.original_style.is_none() {
                self.original_style = Some(GetWindowLongPtrW(child, GWL_STYLE));
            }
            apply_embedded_child_style(child);
            if self.parent_hwnd != parent_hwnd {
                let _ = SetParent(child, parent);
            }
            let _ = SetWindowPos(
                child,
                HWND::default(),
                x,
                y,
                width.max(1),
                height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            let _ = ShowWindow(child, SW_SHOWNOACTIVATE);
        }

        win.window().set_size(slint::PhysicalSize::new(
            width.max(1) as u32,
            height.max(1) as u32,
        ));
        win.window().request_redraw();
        self.parent_hwnd = parent_hwnd;
    }

    #[cfg(not(windows))]
    pub fn attach(
        &mut self,
        _win: &MoyuPreviewWindow,
        _parent_hwnd: isize,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
    ) {
    }

    /// 脱离宿主并隐藏，防止设置中心关闭时级联销毁插件窗口
    #[cfg(windows)]
    pub fn detach(&mut self, win: &MoyuPreviewWindow) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_NOZORDER, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_VISIBLE,
        };

        if let Some(child) = Self::child_hwnd(win) {
            unsafe {
                let _ = ShowWindow(child, SW_HIDE);
                if self.parent_hwnd != 0 {
                    let _ = SetParent(child, HWND::default());
                }
                if let Some(orig) = self.original_style.take() {
                    // 恢复样式时必须清除 WS_VISIBLE，防止脱离瞬间闪出空白顶层窗口框
                    SetWindowLongPtrW(child, GWL_STYLE, orig & !(WS_VISIBLE.0 as isize));
                    let _ = SetWindowPos(
                        child,
                        HWND::default(),
                        0,
                        0,
                        0,
                        0,
                        SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        self.parent_hwnd = 0;
        let _ = win.hide();
    }

    #[cfg(not(windows))]
    pub fn detach(&mut self, win: &MoyuPreviewWindow) {
        self.parent_hwnd = 0;
        let _ = win.hide();
    }

    /// 若已嵌入可见设置中心，前置宿主窗口
    #[cfg(windows)]
    pub fn bring_host_to_front(&self) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};

        if self.parent_hwnd == 0 {
            return false;
        }
        let parent = HWND(self.parent_hwnd as *mut std::ffi::c_void);
        unsafe {
            if IsWindow(parent).as_bool() {
                let _ = SetForegroundWindow(parent);
                return true;
            }
        }
        false
    }

    #[cfg(not(windows))]
    pub fn bring_host_to_front(&self) -> bool {
        false
    }
}

#[cfg(windows)]
unsafe fn apply_embedded_child_style(child: HWND) {
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_BORDER, WS_CAPTION, WS_CHILD,
        WS_CLIPSIBLINGS, WS_DLGFRAME, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME,
    };

    let remove_mask = (WS_POPUP.0
        | WS_CAPTION.0
        | WS_DLGFRAME.0
        | WS_THICKFRAME.0
        | WS_BORDER.0
        | WS_SYSMENU.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0) as isize;
    let add_mask = (WS_CHILD.0 | WS_CLIPSIBLINGS.0) as isize;

    let style = unsafe { GetWindowLongPtrW(child, GWL_STYLE) };
    let next = (style & !remove_mask) | add_mask;
    if next != style {
        unsafe { SetWindowLongPtrW(child, GWL_STYLE, next) };
    }
}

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
