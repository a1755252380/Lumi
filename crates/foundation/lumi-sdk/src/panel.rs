//! Sidecar 面板挂载。仅在 Slint 事件线程使用，数据插件无需启用 panel 特性。
use crate::rpc::PanelEmbed;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::Cell, rc::Rc, time::Duration};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::ScreenToClient,
    UI::WindowsAndMessaging::*,
};

/// 不缓存 Slint 原生句柄。首次显示或恢复窗口时后端可能重新创建 HWND。
pub fn hwnd(window: &slint::Window) -> Option<HWND> {
    let handle = window.window_handle();
    match handle.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(h) => Some(HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Original {
    child: HWND,
    style: isize,
    extended: isize,
    rect: RECT,
}

#[derive(Default)]
struct State {
    original: Cell<Option<Original>>,
    mounted: Cell<Option<HWND>>,
    verify: Timer,
}

/// 每个可独立打开的主面板持有一个控制器。实时预览等辅助窗口不参与挂载。
#[derive(Default)]
pub struct EmbedController(Rc<State>);

const STRIP: u32 = WS_POPUP.0
    | WS_CAPTION.0
    | WS_THICKFRAME.0
    | WS_MINIMIZEBOX.0
    | WS_MAXIMIZEBOX.0
    | WS_SYSMENU.0;
const CHILD: u32 = WS_CHILD.0 | WS_CLIPSIBLINGS.0;

impl EmbedController {
    /// 仅在实际的父子关系和子窗口样式均已确认后返回 true。
    pub fn is_embedded(&self) -> bool {
        self.0.parent().is_some()
    }

    /// 由明确的打开操作调用。已嵌入时只激活宿主，避免同时弹出第二个窗口。
    pub fn bring_host_to_front(&self) -> bool {
        let Some(parent) = self.0.parent() else {
            return false;
        };
        // SAFETY: parent 来自当前已核验的父子关系，不跨线程等待宿主。
        unsafe {
            if IsIconic(parent).as_bool() {
                let _ = ShowWindowAsync(parent, SW_RESTORE);
            }
            let _ = SetForegroundWindow(parent);
        }
        true
    }

    /// 首次 show 可能只登记显示请求，待事件循环创建 HWND 后再挂载。
    /// 短期复核也覆盖后端延迟恢复顶层样式或首选尺寸的情况。
    pub fn attach<C: ComponentHandle + 'static>(
        &self,
        win: &C,
        req: PanelEmbed,
        failed: impl Fn(&C) + 'static,
    ) {
        self.0.verify.stop();
        let parent = HWND(req.parent_hwnd as *mut _);
        if !req.visible
            || req.width <= 0
            || req.height <= 0
            || parent.0.is_null()
            || !unsafe { IsWindow(parent) }.as_bool()
        {
            self.detach(win);
            failed(win);
            return;
        }
        self.0.sync(win.window(), parent, req);
        let weak = win.as_weak();
        let state = Rc::downgrade(&self.0);
        let mut checks = 0;
        self.0
            .verify
            .start(TimerMode::Repeated, Duration::from_millis(50), move || {
                let Some(state) = state.upgrade() else { return };
                let Some(win) = weak.upgrade() else {
                    state.verify.stop();
                    return;
                };
                checks += 1;
                // SAFETY: HWND 只作有效性查询，父窗口可能在两帧之间关闭。
                let valid = unsafe { IsWindow(parent) }.as_bool();
                let ok = valid && state.sync(win.window(), parent, req);
                if checks >= 6 || !valid {
                    state.verify.stop();
                    if !ok {
                        state.restore(win.window());
                        failed(&win);
                    }
                }
            });
    }

    /// 先取消复核，再隐藏和还原。重复脱离不能关闭用户主动打开的独立窗口。
    pub fn detach<C: ComponentHandle>(&self, win: &C) {
        if self.0.verify.running() || self.0.original.get().is_some() {
            self.0.verify.stop();
            self.0.restore(win.window());
        }
    }
}

impl State {
    fn parent(&self) -> Option<HWND> {
        let parent = self.mounted.get()?;
        let child = self.original.get()?.child;
        Self::linked(child, parent).then_some(parent)
    }

    fn linked(child: HWND, parent: HWND) -> bool {
        // SAFETY: 只查询实际 HWND，不能凭上次请求的父窗口推断本次挂载成功。
        unsafe {
            let style = GetWindowLongPtrW(child, GWL_STYLE) as u32;
            let ex = GetWindowLongPtrW(child, GWL_EXSTYLE) as u32;
            GetAncestor(child, GA_PARENT) == parent
                && style & (STRIP | CHILD) == CHILD
                && ex & WS_EX_APPWINDOW.0 == 0
        }
    }

    fn positioned(child: HWND, parent: HWND, req: PanelEmbed) -> bool {
        let mut rect = RECT::default();
        // SAFETY: rect 与 point 都是本地可写缓冲区，宿主给出客户区物理坐标。
        unsafe {
            if GetWindowRect(child, &mut rect).is_err() {
                return false;
            }
            let mut point = POINT {
                x: rect.left,
                y: rect.top,
            };
            ScreenToClient(parent, &mut point).as_bool()
                && (point.x, point.y) == (req.x, req.y)
                && (rect.right - rect.left, rect.bottom - rect.top) == (req.width, req.height)
                && GetWindowLongPtrW(child, GWL_STYLE) as u32 & WS_VISIBLE.0 != 0
        }
    }

    fn link(&self, child: HWND, parent: HWND) -> bool {
        if child == parent {
            return false;
        }
        // SAFETY: 仅改动当前 Slint 组件拥有的 HWND。先隐藏顶层窗口，再改样式与父窗口。
        unsafe {
            let style = GetWindowLongPtrW(child, GWL_STYLE);
            let extended = GetWindowLongPtrW(child, GWL_EXSTYLE);
            if self.original.get().is_none_or(|old| old.child != child) {
                let mut rect = RECT::default();
                if GetWindowRect(child, &mut rect).is_err() {
                    return false;
                }
                self.original.set(Some(Original {
                    child,
                    style,
                    extended,
                    rect,
                }));
            }
            if Self::linked(child, parent) {
                return true;
            }
            let _ = ShowWindow(child, SW_HIDE);
            SetWindowLongPtrW(child, GWL_EXSTYLE, extended & !(WS_EX_APPWINDOW.0 as isize));
            SetWindowLongPtrW(
                child,
                GWL_STYLE,
                (style & !((STRIP | WS_VISIBLE.0) as isize)) | CHILD as isize,
            );
            if GetAncestor(child, GA_PARENT) != parent {
                // 顶层窗口原父句柄为 NULL 时 SetParent 的返回值有歧义，以读回结果为准。
                let _ = SetParent(child, parent);
            }
            Self::linked(child, parent)
        }
    }

    fn sync(&self, window: &slint::Window, parent: HWND, req: PanelEmbed) -> bool {
        self.mounted.set(None);
        if let Some(child) = hwnd(window) {
            if !self.link(child, parent) {
                return false;
            }
        }
        if !window.is_visible() && window.show().is_err() {
            return false;
        }
        let Some(child) = hwnd(window) else {
            return false;
        };
        if !self.link(child, parent) {
            return false;
        }
        if !Self::positioned(child, parent, req) {
            window.set_size(slint::PhysicalSize::new(
                req.width as u32,
                req.height as u32,
            ));
            // SAFETY: 子窗口归当前线程所有，最后以宿主的客户区坐标定位，不激活焦点。
            let result = unsafe {
                SetWindowPos(
                    child,
                    None,
                    req.x,
                    req.y,
                    req.width,
                    req.height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
                )
            };
            if result.is_err()
                || !Self::linked(child, parent)
                || !Self::positioned(child, parent, req)
            {
                // SAFETY: 挂载不完整时禁止以顶层窗口留在桌面。
                unsafe {
                    let _ = ShowWindow(child, SW_HIDE);
                }
                return false;
            }
            window.request_redraw();
        }
        self.mounted.set(Some(parent));
        true
    }

    fn restore(&self, window: &slint::Window) {
        self.mounted.set(None);
        if let Some(old) = self
            .original
            .take()
            .filter(|old| Some(old.child) == hwnd(window))
        {
            // SAFETY: 只还原同一原生窗口。脱离时保持隐藏，避免从宿主切出时闪现。
            unsafe {
                let _ = ShowWindow(old.child, SW_HIDE);
                let _ = SetParent(old.child, HWND::default());
                SetWindowLongPtrW(old.child, GWL_STYLE, old.style & !(WS_VISIBLE.0 as isize));
                SetWindowLongPtrW(old.child, GWL_EXSTYLE, old.extended);
                let r = old.rect;
                let _ = SetWindowPos(
                    old.child,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                );
            }
        }
        let _ = window.hide();
    }
}
