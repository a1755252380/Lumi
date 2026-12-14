use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::ComponentHandle;

use crate::NetGuardWindow;

#[cfg(windows)]
use windows_sys::Win32::Foundation::HWND;

/// 记录当前嵌入式挂载状态（仅在主线程访问）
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
    pub fn child_hwnd(win: &NetGuardWindow) -> Option<HWND> {
       let win_handle = win.window().window_handle();
        let handle = win_handle.window_handle().ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get() as HWND),
            _ => None,
        }
    }

    #[cfg(not(windows))]
    pub fn child_hwnd(_win: &NetGuardWindow) -> Option<isize> {
        None
    }

    /// 将 Sidecar 管理面板嵌入到设置中心宿主窗口
    #[cfg(windows)]
    pub fn attach(
        &mut self,
        win: &NetGuardWindow,
        parent_hwnd: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) {
      use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongPtrW, IsWindow, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOZORDER, SetParent, SetWindowPos, ShowWindow,
        };

        let parent = parent_hwnd as HWND;
        if parent.is_null() || unsafe { IsWindow(parent) } == 0 {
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
                    SetParent(child, parent);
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
                SetParent(child, parent);
            }
            SetWindowPos(
                child,
                std::ptr::null_mut(),
                x,
                y,
                width.max(1),
                height.max(1),
                SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
            ShowWindow(child, SW_SHOWNOACTIVATE);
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
        _win: &NetGuardWindow,
        _parent_hwnd: isize,
        _x: i32,
        _y: i32,
        _width: i32,
        _height: i32,
    ) {
    }

    /// 脱离宿主并隐藏，防止设置中心关闭时级联销毁插件窗口
    #[cfg(windows)]
    pub fn detach(&mut self, win: &NetGuardWindow) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, SW_HIDE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
            SWP_NOZORDER, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, WS_VISIBLE,
        };

        if let Some(child) = Self::child_hwnd(win) {
            unsafe {
                ShowWindow(child, SW_HIDE);
                if self.parent_hwnd != 0 {
                    SetParent(child, std::ptr::null_mut());
                }
                if let Some(orig) = self.original_style.take() {
                    // 恢复样式时必须清除 WS_VISIBLE，防止脱离瞬间闪出空白顶层窗口框。
                    SetWindowLongPtrW(child, GWL_STYLE, orig & !(WS_VISIBLE as isize));
                    SetWindowPos(
                        child,
                        std::ptr::null_mut(),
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
    pub fn detach(&mut self, win: &NetGuardWindow) {
        self.parent_hwnd = 0;
        let _ = win.hide();
    }

    /// 若已嵌入可见设置中心，前置宿主窗口
    #[cfg(windows)]
    pub fn bring_host_to_front(&self) -> bool {
        use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SetForegroundWindow};

        if self.parent_hwnd == 0 {
            return false;
        }
        let parent = self.parent_hwnd as HWND;
        unsafe {
            if IsWindow(parent) != 0 {
                SetForegroundWindow(parent);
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
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GWL_STYLE, GetWindowLongPtrW, SetWindowLongPtrW, WS_BORDER, WS_CAPTION, WS_CHILD,
        WS_CLIPSIBLINGS, WS_DLGFRAME, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU,
        WS_THICKFRAME,
    };

    let remove_mask = (WS_POPUP
        | WS_CAPTION
        | WS_DLGFRAME
        | WS_THICKFRAME
        | WS_BORDER
        | WS_SYSMENU
        | WS_MINIMIZEBOX
        | WS_MAXIMIZEBOX) as isize;
    let add_mask = (WS_CHILD | WS_CLIPSIBLINGS) as isize;

    let style = GetWindowLongPtrW(child, GWL_STYLE);
    let next = (style & !remove_mask) | add_mask;
    if next != style {
        SetWindowLongPtrW(child, GWL_STYLE, next);
    }
}

/// 独立无边框窗口模式下，拖动自定义标题栏移动窗口
#[cfg(windows)]
pub fn start_window_drag(win: &NetGuardWindow) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows_sys::Win32::UI::WindowsAndMessaging::{HTCAPTION, SendMessageW, WM_NCLBUTTONDOWN};

    if let Some(hwnd) = EmbedController::child_hwnd(win) {
        unsafe {
            ReleaseCapture();
            SendMessageW(hwnd, WM_NCLBUTTONDOWN, HTCAPTION as usize, 0);
        }
    }
}

#[cfg(not(windows))]
pub fn start_window_drag(_win: &NetGuardWindow) {}
