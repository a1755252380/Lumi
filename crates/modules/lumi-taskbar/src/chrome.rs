//! Click-through layered gradient overlay and reversible Windows Explorer taskbar button preferences.

use std::collections::HashMap;
use lumi_core::config::Taskbar;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::{
            LibraryLoader::GetModuleHandleW,
            Registry::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, w},
};

use super::{effects::Shape, state_machine};

const CHROME_CLASS: PCWSTR = w!("LumiTaskbarChromeOverlay");
const ADV_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced");

pub(super) fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let raw = hex
        .strip_prefix('#')
        .and_then(|s| u32::from_str_radix(s, 16).ok())
        .unwrap_or(0x181818);
    (((raw >> 16) & 0xff) as u8, ((raw >> 8) & 0xff) as u8, (raw & 0xff) as u8)
}

fn ensure_chrome_class() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        unsafe extern "system" fn wnd_proc(
            hwnd: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
        ) -> LRESULT {
            if msg == WM_NCHITTEST {
                return LRESULT(HTTRANSPARENT as isize);
            }
            unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
        }
        unsafe {
            let hinst = GetModuleHandleW(None).unwrap_or_default();
            let wc = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinst.into(),
                lpszClassName: CHROME_CLASS,
                ..Default::default()
            };
            let _ = RegisterClassW(&wc);
        }
    });
}

#[derive(Clone, PartialEq, Eq)]
struct RenderKey {
    rect: [i32; 4],
    shape: Shape,
    light: bool,
    base_rgb: (u8, u8, u8),
    gradient_end_hex: String,
    tint_opacity: u32,
}

pub(super) struct ChromeOverlay {
    hwnd: HWND,
    last_key: Option<RenderKey>,
}

impl ChromeOverlay {
    pub fn needed(c: &Taskbar) -> bool {
        c.desktop_mode == "gradient"
            || c.maximized_mode == "gradient"
            || c.window_mode == "gradient"
    }

    pub fn new() -> Option<Self> {
        ensure_chrome_class();
        // SAFETY: 仅创建不可激活、鼠标完全穿透的轻量分层窗口，不拦截任何任务栏交互。
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOPMOST,
                CHROME_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )
            .ok()?
        };
        Some(Self {
            hwnd,
            last_key: None,
        })
    }

    pub fn sync(
        &mut self,
        bar_hwnd: HWND,
        bar_rect: RECT,
        shape: &Shape,
        c: &Taskbar,
        light: bool,
    ) {
        let w = (bar_rect.right - bar_rect.left).max(1);
        let h = (bar_rect.bottom - bar_rect.top).max(1);
        let base_rgb = resolve_base_rgb(c, light);
        let key = RenderKey {
            rect: [bar_rect.left, bar_rect.top, bar_rect.right, bar_rect.bottom],
            shape: shape.clone(),
            light,
            base_rgb,
            gradient_end_hex: c.gradient_end_hex.clone(),
            tint_opacity: c.tint_opacity,
        };
        if self.last_key.as_ref() == Some(&key) {
            // 保持覆盖层紧贴任务栏下方，不遮挡原生图标。
            unsafe {
                let _ = SetWindowPos(
                    self.hwnd,
                    bar_hwnd,
                    bar_rect.left,
                    bar_rect.top,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            return;
        }
        let mut pixels = vec![0u32; (w as usize) * (h as usize)];
        render_gradient(&mut pixels, w, h, shape, c, base_rgb);
        if self.upload(bar_hwnd, bar_rect, w, h, &pixels) {
            self.last_key = Some(key);
        }
    }

    fn upload(&self, bar_hwnd: HWND, bar_rect: RECT, w: i32, h: i32, pixels: &[u32]) -> bool {
        // SAFETY: 使用 32 位顶向下 DIB 更新分层窗口像素，随后立即释放临时 GDI 对象。
        unsafe {
            let screen_dc = GetDC(None);
            if screen_dc.is_invalid() {
                return false;
            }
            let mem_dc = CreateCompatibleDC(screen_dc);
            if mem_dc.is_invalid() {
                let _ = ReleaseDC(None, screen_dc);
                return false;
            }
            let bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits: *mut core::ffi::c_void = core::ptr::null_mut();
            let dib = CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits, None, 0);
            let Ok(bmp) = dib else {
                let _ = DeleteDC(mem_dc);
                let _ = ReleaseDC(None, screen_dc);
                return false;
            };
            if !bits.is_null() {
                core::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), pixels.len());
            }
            let old = SelectObject(mem_dc, bmp);
            let dst = POINT {
                x: bar_rect.left,
                y: bar_rect.top,
            };
            let sz = SIZE { cx: w, cy: h };
            let src = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd,
                screen_dc,
                Some(&dst),
                Some(&sz),
                mem_dc,
                Some(&src),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .is_ok();
            let _ = SelectObject(mem_dc, old);
            let _ = DeleteObject(bmp);
            let _ = DeleteDC(mem_dc);
            let _ = ReleaseDC(None, screen_dc);
            if ok {
                let _ = SetWindowPos(
                    self.hwnd,
                    bar_hwnd,
                    bar_rect.left,
                    bar_rect.top,
                    w,
                    h,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                );
            }
            ok
        }
    }
}

impl Drop for ChromeOverlay {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn premul(r: u8, g: u8, b: u8, a: u8) -> u32 {
    let af = a as u32;
    let pr = (r as u32 * af + 127) / 255;
    let pg = (g as u32 * af + 127) / 255;
    let pb = (b as u32 * af + 127) / 255;
    (af << 24) | (pr << 16) | (pg << 8) | pb
}

fn resolve_base_rgb(c: &Taskbar, light: bool) -> (u8, u8, u8) {
    if c.wallpaper_tint
        && let Some(bgr) = state_machine::sample_wallpaper_bgr()
    {
        return (
            (bgr & 0xff) as u8,
            ((bgr >> 8) & 0xff) as u8,
            ((bgr >> 16) & 0xff) as u8,
        );
    }
    if c.custom_tint || c.desktop_mode == "gradient" || c.maximized_mode == "gradient" || c.window_mode == "gradient" {
        return parse_hex_rgb(&c.tint_hex);
    }
    if light { (245, 247, 252) } else { (24, 26, 32) }
}

pub(super) fn render_gradient(
    pixels: &mut [u32],
    w: i32,
    h: i32,
    shape: &Shape,
    c: &Taskbar,
    base_rgb: (u8, u8, u8),
) {
    let (sr, sg, sb) = base_rgb;
    let (er, eg, eb) = parse_hex_rgb(&c.gradient_end_hex);
    let alpha = (((c.tint_opacity.min(100) * 255 + 50) / 100) as u8).max(120);
    let x1 = shape.width.min(w).max(0);
    let y0 = shape.top.clamp(0, h);
    let y1 = shape.bottom.clamp(0, h);
    let span_w = (x1 as f32).max(1.);
    for y in y0..y1 {
        let row = (y as usize) * (w as usize);
        for x in 0..x1 {
            let t = ((x as f32 + 0.5) / span_w).clamp(0., 1.);
            let r = (sr as f32 + (er as f32 - sr as f32) * t).round() as u8;
            let g = (sg as f32 + (eg as f32 - sg as f32) * t).round() as u8;
            let b = (sb as f32 + (eb as f32 - sb as f32) * t).round() as u8;
            pixels[row + x as usize] = premul(r, g, b, alpha);
        }
    }
}

/// 管理可逆的 Windows 任务栏原生按钮注册表项，退出或关闭时恢复用户原值。
#[derive(Default)]
pub(super) struct ShellPrefs {
    originals: HashMap<&'static str, Option<u32>>,
}

impl ShellPrefs {
    pub fn apply(&mut self, c: &Taskbar) {
        let desired = [
            ("TaskbarDa", c.hide_widgets.then_some(0)),
            ("SearchboxTaskbarMode", c.hide_search.then_some(0)),
            ("ShowTaskViewButton", c.hide_task_view.then_some(0)),
        ];

        let mut changed = false;
        for (name, target) in desired {
            match target {
                Some(val) => {
                    if !self.originals.contains_key(name) {
                        self.originals.insert(name, read_adv_dword(name));
                    }
                    if read_adv_dword(name) != Some(val) && write_adv_dword(name, val) {
                        changed = true;
                    }
                }
                None => {
                    if let Some(orig) = self.originals.remove(name) {
                        restore_adv_dword(name, orig);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            notify_tray_settings();
        }
    }

    pub fn restore_all(&mut self) {
        if self.originals.is_empty() {
            return;
        }
        for (name, orig) in self.originals.drain() {
            restore_adv_dword(name, orig);
        }
        notify_tray_settings();
    }
}

impl Drop for ShellPrefs {
    fn drop(&mut self) {
        self.restore_all();
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_adv_dword(name: &str) -> Option<u32> {
    let mut key = HKEY::default();
    let wname = wide(name);
    // SAFETY: 只读 HKCU 下当前用户的 Explorer\Advanced 偏好。
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, ADV_KEY, 0, KEY_QUERY_VALUE, &mut key).is_err() {
            return None;
        }
        let mut data = 0u32;
        let mut size = size_of::<u32>() as u32;
        let mut kind = REG_VALUE_TYPE::default();
        let ok = RegQueryValueExW(
            key,
            PCWSTR(wname.as_ptr()),
            None,
            Some(&mut kind),
            Some((&raw mut data).cast()),
            Some(&mut size),
        )
        .is_ok()
            && kind == REG_DWORD;
        let _ = RegCloseKey(key);
        ok.then_some(data)
    }
}

fn write_adv_dword(name: &str, value: u32) -> bool {
    let mut key = HKEY::default();
    let wname = wide(name);
    // SAFETY: 仅修改已由用户显式开启的当前用户任务栏偏好，并在退出时恢复。
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, ADV_KEY, 0, KEY_SET_VALUE, &mut key).is_err() {
            return false;
        }
        let bytes = value.to_le_bytes();
        let ok = RegSetValueExW(key, PCWSTR(wname.as_ptr()), 0, REG_DWORD, Some(&bytes)).is_ok();
        let _ = RegCloseKey(key);
        ok
    }
}

fn restore_adv_dword(name: &str, original: Option<u32>) {
    match original {
        Some(v) => {
            let _ = write_adv_dword(name, v);
        }
        None => {
            let mut key = HKEY::default();
            let wname = wide(name);
            unsafe {
                if RegOpenKeyExW(HKEY_CURRENT_USER, ADV_KEY, 0, KEY_SET_VALUE, &mut key).is_ok() {
                    let _ = RegDeleteValueW(key, PCWSTR(wname.as_ptr()));
                    let _ = RegCloseKey(key);
                }
            }
        }
    }
}

fn notify_tray_settings() {
    let tray = w!("TraySettings");
    unsafe {
        let _ = SendNotifyMessageW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(tray.0 as isize),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gradient_renderer_draws_horizontal_gradient_pixels() {
        let shape = Shape {
            width: 200,
            top: 0,
            bottom: 48,
        };
        let c = Taskbar {
            desktop_mode: "gradient".into(),
            tint_hex: "#FF0000".into(),
            gradient_end_hex: "#0000FF".into(),
            tint_opacity: 70,
            ..Default::default()
        };
        let mut pixels = vec![0u32; 200 * 48];
        render_gradient(&mut pixels, 200, 48, &shape, &c, (255, 0, 0));
        // 中心区域应有渐变填充
        assert_ne!(pixels[24 * 200 + 100], 0);
        // 左侧偏红，右侧偏蓝
        let left_px = pixels[24 * 200 + 25];
        let right_px = pixels[24 * 200 + 175];
        assert!(((left_px >> 16) & 0xff) > ((right_px >> 16) & 0xff));
        assert!((right_px & 0xff) > (left_px & 0xff));
    }
}
