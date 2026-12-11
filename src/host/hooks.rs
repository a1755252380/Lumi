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

use super::window::{CHECK_FOREGROUND, HOVER_CHANGED, OUTSIDE_CLICK};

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
            let _ =
                PostThreadMessageW(GetCurrentThreadId(), CHECK_FOREGROUND, WPARAM(0), LPARAM(0));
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

pub struct MouseHook(HHOOK);

impl MouseHook {
    pub fn new() -> WinResult<Self> {
        let instance = unsafe { GetModuleHandleW(None)? };
        unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_event), instance, 0) }.map(Self)
    }
}

impl Drop for MouseHook {
    fn drop(&mut self) {
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
        HOVER_REGION.set(None);
        POINTER_INSIDE.set(false);
    }
}

unsafe extern "system" fn mouse_event(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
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
