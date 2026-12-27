use std::cell::Cell;

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::PtInRect,
        System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::*,
        },
    },
    core::Result as WinResult,
};

use super::{
    mailbox::Mailbox,
    window::{CHECK_FOREGROUND, HOVER_CHANGED, OUTSIDE_CLICK},
};

thread_local! {
    // OUTOFCONTEXT 回调在注册钩子的宿主线程执行。处理时重新读取前台状态，
    // 同一批窗口创建、移动和销毁只需一次唤醒，不保存可能已失效的 HWND。
    static FOREGROUND_CHECK: Mailbox<()> =
        Mailbox::new(unsafe { GetCurrentThreadId() }, CHECK_FOREGROUND, 1);
}

pub(crate) fn recover_foreground_check() {
    FOREGROUND_CHECK.with(Mailbox::recover);
}

pub(crate) fn take_foreground_check() -> bool {
    FOREGROUND_CHECK.with(|queue| !queue.take().is_empty())
}

#[test]
fn startup_window_burst_coalesces_and_recovers_a_consumed_wake() {
    // 在独立线程上模拟托盘模态循环吞掉唤醒，不安装真实系统钩子。
    std::thread::spawn(|| {
        let pop = || unsafe {
            PeekMessageW(&mut MSG::default(), None, CHECK_FOREGROUND, CHECK_FOREGROUND, PM_REMOVE)
                .as_bool()
        };
        assert!(!pop()); // 建立线程消息队列
        let notify = || unsafe {
            window_event(HWINEVENTHOOK::default(), EVENT_SYSTEM_FOREGROUND, HWND::default(), 0, 0, 0, 0);
        };
        for _ in 0..1_000 {
            notify();
        }
        assert!(pop());
        assert!(!pop());
        recover_foreground_check();
        assert!(pop());
        assert!(take_foreground_check());
        assert!(!take_foreground_check());
        notify();
        assert!(pop() && take_foreground_check());
    })
    .join()
    .unwrap();
}

pub struct WinEventHook(HWINEVENTHOOK);

impl WinEventHook {
    pub fn new(event: u32) -> WinResult<Self> {
        let hook = unsafe {
            SetWinEventHook(
                event,
                event,
                None,
                Some(window_event),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        };
        if hook.is_invalid() {
            return Err(windows::core::Error::from_win32());
        }
        Ok(Self(hook))
    }
}

impl Drop for WinEventHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    unsafe {
        if event == EVENT_SYSTEM_FOREGROUND
            || (object == OBJID_WINDOW.0
                && child == CHILDID_SELF as i32
                && !hwnd.is_invalid()
                && (matches!(event, EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY)
                    || GetAncestor(hwnd, GA_ROOT) == hwnd))
        {
            FOREGROUND_CHECK.with(|queue| queue.send((), |_, _| true, |_| true));
        }
    }
}

#[derive(Clone, Copy)]
pub struct HoverRegion {
    pub host: HWND,
    pub trigger: Option<RECT>,
    pub watch_click: bool,
    pub island: Option<RECT>,
}

impl HoverRegion {
    pub fn contains(self, point: POINT) -> bool {
        unsafe {
            self.trigger
                .is_some_and(|bounds| PtInRect(&bounds, point).as_bool())
                || self
                    .island
                    .is_some_and(|bounds| PtInRect(&bounds, point).as_bool())
        }
    }
}

thread_local! {
    static HOVER_REGION: Cell<Option<HoverRegion>> = const { Cell::new(None) };
    static POINTER_INSIDE: Cell<bool> = const { Cell::new(false) };
}

pub fn set_hover_region(region: Option<HoverRegion>) {
    HOVER_REGION.set(region);
}

pub fn hover_region() -> Option<HoverRegion> {
    HOVER_REGION.get()
}

pub fn set_pointer_inside(inside: bool) {
    POINTER_INSIDE.set(inside);
}

thread_local! {
    static SHARED_MOUSE: std::cell::RefCell<std::rc::Weak<InstalledMouse>> = const { std::cell::RefCell::new(std::rc::Weak::new()) };
}

struct InstalledMouse(HHOOK);
pub struct MouseHook {
    _hook: std::rc::Rc<InstalledMouse>,
}

impl MouseHook {
    pub fn new() -> WinResult<Self> {
        if let Some(hook) = SHARED_MOUSE.with(|slot| slot.borrow().upgrade()) {
            return Ok(Self { _hook: hook });
        }
        let instance = unsafe { GetModuleHandleW(None)? };
        let hook = std::rc::Rc::new(InstalledMouse(unsafe {
            SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_event), instance, 0)?
        }));
        SHARED_MOUSE.with(|slot| slot.replace(std::rc::Rc::downgrade(&hook)));
        Ok(Self { _hook: hook })
    }
}

impl Drop for InstalledMouse {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
        HOVER_REGION.set(None);
        POINTER_INSIDE.set(false);
    }
}

unsafe extern "system" fn mouse_event(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32
        && matches!(
            wp.0 as u32,
            WM_MBUTTONDOWN | WM_LBUTTONDOWN | WM_MBUTTONUP | WM_LBUTTONUP | WM_MOUSEWHEEL
        )
    {
        // SAFETY: HC_ACTION 下系统在回调期间提供有效的鼠标数据。仅异步投递，不拦截系统输入。
        let event = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if event.flags & LLMHF_INJECTED == 0 {
            lumi_taskbar::pointer(wp.0 as u32, event.pt, (event.mouseData >> 16) as i16);
        }
    }
    if code == HC_ACTION as i32
        && let Some(region) = HOVER_REGION.get()
    {
        let message = wp.0 as u32;
        if message == WM_MOUSEMOVE
            || (region.watch_click
                && matches!(
                    message,
                    WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
                ))
        {
            let point = unsafe { (*(lp.0 as *const MSLLHOOKSTRUCT)).pt };
            let inside = region.contains(point);
            if message == WM_MOUSEMOVE {
                if inside != POINTER_INSIDE.get()
                    && unsafe { PostMessageW(region.host, HOVER_CHANGED, WPARAM(0), LPARAM(0)) }
                        .is_ok()
                {
                    POINTER_INSIDE.set(inside);
                }
            } else if !inside {
                let _ = unsafe { PostMessageW(region.host, OUTSIDE_CLICK, WPARAM(0), LPARAM(0)) };
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}
