use std::{cell::RefCell, ptr::null_mut as nil};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};
const TRAY: u32 = WM_APP + 12;
pub enum Event {
    Down(i32, i32),
    Up(i32, i32),
    Move(i32, i32),
    Lost,
    Zoom(i32),
    Action(usize),
    Tray,
}
thread_local! {static EVENTS:RefCell<Vec<Event>>=const{RefCell::new(Vec::new())};}
fn post(e: Event) {
    EVENTS.with(|v| v.borrow_mut().push(e))
}
pub fn events() -> Vec<Event> {
    EVENTS.with(|v| v.take())
}
pub fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p);
    }
    p
}
pub fn area(x: i32, y: i32) -> RECT {
    // SAFETY: 使用最近屏幕的工作区，允许副屏为负坐标。
    unsafe {
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        if GetMonitorInfoW(
            MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST),
            &mut m,
        ) != 0
        {
            m.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    }
}
unsafe extern "system" fn proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // SAFETY: 系统回调只复制坐标及命令，避免嵌套消息重入角色状态。
    unsafe {
        let point = || {
            let mut p = POINT {
                x: lp as i16 as i32,
                y: (lp >> 16) as i16 as i32,
            };
            ClientToScreen(h, &mut p);
            p
        };
        match msg {
            WM_MOUSEACTIVATE => return MA_NOACTIVATE as _,
            WM_LBUTTONDOWN => {
                let p = point();
                SetCapture(h);
                post(Event::Down(p.x, p.y))
            }
            WM_MOUSEMOVE if GetCapture() == h => {
                let p = point();
                post(Event::Move(p.x, p.y))
            }
            WM_LBUTTONUP => {
                let p = point();
                post(Event::Up(p.x, p.y));
                if GetCapture() == h {
                    ReleaseCapture();
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE => post(Event::Lost),
            WM_MOUSEWHEEL => post(Event::Zoom(((wp >> 16) as i16).signum() as i32)),
            WM_RBUTTONUP => post(Event::Action(1)),
            TRAY => match lp as u32 {
                WM_LBUTTONUP => post(Event::Action(1)),
                WM_RBUTTONUP => post(Event::Action(2)),
                _ => {}
            },
            WM_CLOSE => post(Event::Action(3)),
            _ if msg == RegisterWindowMessageW(w!("TaskbarCreated")) => post(Event::Tray),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        0
    }
}
pub struct PetWindow(pub HWND);
impl PetWindow {
    pub fn new() -> std::io::Result<Self> {
        // SAFETY: 类和窗口在 Slint 事件线程注册，生命周期由 Drop 管理。
        unsafe {
            let class = w!("LumiPetPrototype");
            let inst = GetModuleHandleW(nil());
            let wc = WNDCLASSW {
                hInstance: inst,
                lpfnWndProc: Some(proc),
                lpszClassName: class,
                hCursor: LoadCursorW(nil(), IDC_ARROW),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(std::io::Error::last_os_error());
            }
            let h = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class,
                w!("LumiPet"),
                WS_POPUP,
                0,
                0,
                1,
                1,
                nil(),
                nil(),
                inst,
                nil(),
            );
            if h.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self(h))
        }
    }
    pub fn tray(&self, add: bool) -> bool {
        unsafe {
            let mut n = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as _,
                hWnd: self.0,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: TRAY,
                hIcon: LoadIconW(nil(), IDI_APPLICATION),
                ..Default::default()
            };
            for (dst, c) in n
                .szTip
                .iter_mut()
                .zip("LumiPet · 左键打开面板 / 右键召回".encode_utf16())
            {
                *dst = c
            }
            Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &n) != 0
        }
    }
    pub fn hide(&self) {
        // SAFETY: 仅操作当前线程创建且仍存活的桌宠窗口。
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }
    pub fn pass_through(&self, on: bool) -> bool {
        // SAFETY: 仅切换本分层窗口的输入穿透位，保持非激活和置顶标志。
        unsafe {
            let old = GetWindowLongW(self.0, GWL_EXSTYLE) as u32;
            let flags = if on {
                old | WS_EX_TRANSPARENT
            } else {
                old & !WS_EX_TRANSPARENT
            };
            SetWindowLongW(self.0, GWL_EXSTYLE, flags as i32);
            GetWindowLongW(self.0, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0
        }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.0, SW_SHOWNOACTIVATE);
        }
    }
    pub fn paint(&self, p: &tiny_skia::Pixmap, x: i32, y: i32) -> std::io::Result<()> {
        // SAFETY: DIB 尺寸与方形预乘 RGBA 缓冲一致，提交前交换红蓝通道，随后恢复 GDI 对象。
        unsafe {
            let n = p.width() as i32;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as _,
                    biWidth: n,
                    biHeight: -n,
                    biPlanes: 1,
                    biBitCount: 32,
                    ..Default::default()
                },
                ..Default::default()
            };
            let dc = CreateCompatibleDC(nil());
            if dc.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let mut bits = nil();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, nil(), 0);
            if bmp.is_null() {
                let err = std::io::Error::last_os_error();
                DeleteDC(dc);
                return Err(err);
            }
            let buf = std::slice::from_raw_parts_mut(bits.cast::<u8>(), p.data().len());
            buf.copy_from_slice(p.data());
            for pixel in buf.as_chunks_mut::<4>().0 {
                pixel.swap(0, 2)
            }
            let old = SelectObject(dc, bmp);
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as _,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as _,
            };
            let ok = UpdateLayeredWindow(
                self.0,
                nil(),
                &POINT { x, y },
                &SIZE { cx: n, cy: n },
                dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            );
            let err = std::io::Error::last_os_error();
            SelectObject(dc, old);
            DeleteObject(bmp);
            DeleteDC(dc);
            if ok == 0 { Err(err) } else { Ok(()) }
        }
    }
}
impl Drop for PetWindow {
    fn drop(&mut self) {
        self.tray(false);
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
pub fn command(i: usize) {
    post(Event::Action(i))
}
pub fn left_pressed() -> bool {
    // SAFETY: 仅读取当前主键是否按下，不安装全局钩子。
    unsafe {
        GetAsyncKeyState(if GetSystemMetrics(SM_SWAPBUTTON) == 0 {
            VK_LBUTTON
        } else {
            VK_RBUTTON
        } as i32)
            < 0
    }
}
