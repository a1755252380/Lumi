//! 多屏虚拟桌面截图与剪贴板 RAII 封装（Windows）
//! 严格遵循资源红线：所有 HDC / HBITMAP / HGDIOBJ 均通过 Drop 自动释放；
//! 截图位图只驻留内存，绝不落盘 cache_dir()。

use std::io;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone)]
pub struct CapturedFrame {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    /// Tightly packed RGBA8 pixels (width * height * 4)
    pub rgba: Vec<u8>,
}

impl CapturedFrame {
    pub fn crop(&self, x: i32, y: i32, w: u32, h: u32) -> Option<CapturedFrame> {
        let sx = x.max(0) as u32;
        let sy = y.max(0) as u32;
        if sx >= self.width || sy >= self.height || w == 0 || h == 0 {
            return None;
        }
        let cw = w.min(self.width - sx);
        let ch = h.min(self.height - sy);
        let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
        let src_stride = (self.width as usize) * 4;
        let dst_stride = (cw as usize) * 4;
        for row in 0..(ch as usize) {
            let src_off = ((sy as usize) + row) * src_stride + (sx as usize) * 4;
            let dst_off = row * dst_stride;
            out[dst_off..dst_off + dst_stride]
                .copy_from_slice(&self.rgba[src_off..src_off + dst_stride]);
        }
        Some(CapturedFrame {
            origin_x: self.origin_x + sx as i32,
            origin_y: self.origin_y + sy as i32,
            width: cw,
            height: ch,
            rgba: out,
        })
    }
}

#[cfg(windows)]
mod win_impl {
    use super::*;
    use std::ffi::c_void;
    use windows::Win32::Foundation::{HANDLE, HGLOBAL, HWND, POINT};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC,
        GetDIBits, GetMonitorInfoW, MonitorFromPoint, ReleaseDC, SelectObject, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, MONITORINFO,
        MONITOR_DEFAULTTONEAREST, SRCCOPY,
    };
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GetCursorPos, GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };

    /// 在首次截图或创建窗口前启用 Per-Monitor DPI v2，确保冻结全屏帧为真实物理像素。
    pub fn enable_per_monitor_dpi_awareness() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    pub fn monitor_rect_for_point(x: i32, y: i32) -> Option<ScreenRect> {
        unsafe {
            let hmon = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            if hmon.is_invalid() {
                return None;
            }
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !GetMonitorInfoW(hmon, &mut info).as_bool() {
                return None;
            }
            let rc = info.rcMonitor;
            Some(ScreenRect {
                x: rc.left,
                y: rc.top,
                width: rc.right - rc.left,
                height: rc.bottom - rc.top,
            })
        }
    }

    pub fn monitor_rect_at_cursor() -> Option<ScreenRect> {
        unsafe {
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_ok() {
                monitor_rect_for_point(pt.x, pt.y)
            } else {
                None
            }
        }
    }

    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;

    struct ScreenDc(HDC);
    impl Drop for ScreenDc {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = ReleaseDC(HWND::default(), self.0);
                }
            }
        }
    }

    struct MemDc(HDC);
    impl Drop for MemDc {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteDC(self.0);
                }
            }
        }
    }

    struct OwnedBitmap(HBITMAP);
    impl Drop for OwnedBitmap {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                unsafe {
                    let _ = DeleteObject(HGDIOBJ(self.0 .0));
                }
            }
        }
    }

    struct SelectedGuard {
        dc: HDC,
        prev: HGDIOBJ,
    }
    impl Drop for SelectedGuard {
        fn drop(&mut self) {
            if !self.prev.is_invalid() {
                unsafe {
                    let _ = SelectObject(self.dc, self.prev);
                }
            }
        }
    }

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseClipboard();
            }
        }
    }

    pub fn capture_virtual_screen() -> io::Result<CapturedFrame> {
        enable_per_monitor_dpi_awareness();
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            if w <= 0 || h <= 0 {
                return Err(io::Error::new(io::ErrorKind::Other, "empty virtual screen"));
            }

            let screen_dc = ScreenDc(GetDC(HWND::default()));
            if screen_dc.0.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            let mem_dc = MemDc(CreateCompatibleDC(screen_dc.0));
            if mem_dc.0.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            let bmp = OwnedBitmap(CreateCompatibleBitmap(screen_dc.0, w, h));
            if bmp.0.is_invalid() {
                return Err(io::Error::last_os_error());
            }
            let _selected = SelectedGuard {
                dc: mem_dc.0,
                prev: SelectObject(mem_dc.0, HGDIOBJ(bmp.0 .0)),
            };

            BitBlt(
                mem_dc.0,
                0,
                0,
                w,
                h,
                screen_dc.0,
                x,
                y,
                SRCCOPY | CAPTUREBLT,
            )
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

            // GetDIBits 要求目标位图已从设备上下文中移出。
            drop(_selected);
            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let mut bgra = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                mem_dc.0,
                bmp.0,
                0,
                h as u32,
                Some(bgra.as_mut_ptr() as *mut c_void),
                &mut bmi,
                DIB_RGB_COLORS,
            );
            if lines != h {
                return Err(io::Error::new(io::ErrorKind::Other, "GetDIBits failed"));
            }

            for px in bgra.chunks_exact_mut(4) {
                px.swap(0, 2);
                px[3] = 255;
            }

            Ok(CapturedFrame {
                origin_x: x,
                origin_y: y,
                width: w as u32,
                height: h as u32,
                rgba: bgra,
            })
        }
    }

    pub fn copy_text_to_clipboard(text: &str) -> io::Result<()> {
        unsafe {
            OpenClipboard(HWND::default())
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            let _guard = ClipboardGuard;
            EmptyClipboard()
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let bytes = wide.len() * std::mem::size_of::<u16>();
            let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            let ptr = GlobalLock(hmem);
            if ptr.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr as *mut u8, bytes);
            let _ = GlobalUnlock(hmem);

            SetClipboardData(CF_UNICODETEXT, HANDLE(hmem.0))
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            Ok(())
        }
    }

    pub fn copy_image_to_clipboard(frame: &CapturedFrame) -> io::Result<()> {
        unsafe {
            OpenClipboard(HWND::default())
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            let _guard = ClipboardGuard;
            EmptyClipboard()
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

            let header = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: frame.width as i32,
                biHeight: -(frame.height as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                biSizeImage: frame.rgba.len() as u32,
                ..Default::default()
            };

            let header_size = std::mem::size_of::<BITMAPINFOHEADER>();
            let total_bytes = header_size + frame.rgba.len();
            let hmem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, total_bytes)
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                return Err(io::Error::last_os_error());
            }
            std::ptr::copy_nonoverlapping(
                &header as *const BITMAPINFOHEADER as *const u8,
                ptr,
                header_size,
            );
            let dst_pixels = std::slice::from_raw_parts_mut(ptr.add(header_size), frame.rgba.len());
            for (src, dst) in frame.rgba.chunks_exact(4).zip(dst_pixels.chunks_exact_mut(4)) {
                dst[0] = src[2];
                dst[1] = src[1];
                dst[2] = src[0];
                dst[3] = src[3];
            }
            let _ = GlobalUnlock(hmem);

            SetClipboardData(CF_DIB, HANDLE(hmem.0))
                .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
            Ok(())
        }
    }
}

#[cfg(windows)]
pub use win_impl::{
    capture_virtual_screen, copy_image_to_clipboard, copy_text_to_clipboard,
    enable_per_monitor_dpi_awareness, monitor_rect_at_cursor, monitor_rect_for_point,
};

#[cfg(not(windows))]
pub fn enable_per_monitor_dpi_awareness() {}

#[cfg(not(windows))]
pub fn monitor_rect_for_point(_x: i32, _y: i32) -> Option<ScreenRect> {
    None
}

#[cfg(not(windows))]
pub fn monitor_rect_at_cursor() -> Option<ScreenRect> {
    None
}

#[cfg(not(windows))]
pub fn capture_virtual_screen() -> io::Result<CapturedFrame> {
    Ok(CapturedFrame {
        origin_x: 0,
        origin_y: 0,
        width: 1,
        height: 1,
        rgba: vec![0, 0, 0, 255],
    })
}

#[cfg(not(windows))]
pub fn copy_text_to_clipboard(_text: &str) -> io::Result<()> {
    Ok(())
}

#[cfg(not(windows))]
pub fn copy_image_to_clipboard(_frame: &CapturedFrame) -> io::Result<()> {
    Ok(())
}
