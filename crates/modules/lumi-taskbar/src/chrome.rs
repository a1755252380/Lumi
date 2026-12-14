//! Click-through layered chrome (border, shadow, gradient, per-segment surfaces)
//! and reversible Windows Explorer Advanced taskbar preferences.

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

use super::{TaskbarMode, effects::Shape, state_machine};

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
    border_width: u32,
    border_hex: String,
    border_opacity: u32,
    shadow_enabled: bool,
    gradient: bool,
    shaped_backdrop: bool,
    active_mode: u8,
    light: bool,
    base_rgb: (u8, u8, u8),
    gradient_end_hex: String,
    tint_opacity: u32,
    tinted: bool,
    segment_materials: bool,
    seg_modes: [String; 3],
}

pub(super) struct ChromeOverlay {
    hwnd: HWND,
    last_key: Option<RenderKey>,
}

impl ChromeOverlay {
    pub fn needed(c: &Taskbar) -> bool {
        c.border_width > 0
            || c.shadow_enabled
            || c.segment_materials
            || c.desktop_mode == "gradient"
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
        shape: Option<&Shape>,
        c: &Taskbar,
        scale: f32,
        active_mode: TaskbarMode,
        shaped_backdrop: bool,
        light: bool,
    ) {
        let Some(shape) = shape else {
            self.hide();
            return;
        };
        let w = (bar_rect.right - bar_rect.left).max(1);
        let h = (bar_rect.bottom - bar_rect.top).max(1);
        let gradient = active_mode == TaskbarMode::Gradient
            || (!shaped_backdrop
                && (c.desktop_mode == "gradient"
                    || c.maximized_mode == "gradient"
                    || c.window_mode == "gradient"));
        let base_rgb = resolve_base_rgb(c, light, gradient);
        let key = RenderKey {
            rect: [bar_rect.left, bar_rect.top, bar_rect.right, bar_rect.bottom],
            shape: shape.clone(),
            border_width: c.border_width,
            border_hex: c.border_hex.clone(),
            border_opacity: c.border_opacity,
            shadow_enabled: c.shadow_enabled,
            gradient,
            shaped_backdrop,
            active_mode: mode_tag(active_mode),
            light,
            base_rgb,
            gradient_end_hex: c.gradient_end_hex.clone(),
            tint_opacity: c.tint_opacity,
            tinted: c.wallpaper_tint || c.custom_tint,
            segment_materials: c.segment_materials,
            seg_modes: [
                c.segment_left_mode.clone(),
                c.segment_center_mode.clone(),
                c.segment_right_mode.clone(),
            ],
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
        render_chrome(
            &mut pixels,
            w,
            h,
            shape,
            c,
            scale,
            gradient,
            active_mode,
            shaped_backdrop,
            light,
            base_rgb,
        );
        if self.upload(bar_hwnd, bar_rect, w, h, &pixels) {
            self.last_key = Some(key);
        }
    }

    pub fn hide(&mut self) {
        self.last_key = None;
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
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

fn blend_pixel(dst: &mut u32, r: u8, g: u8, b: u8, a: u8) {
    if a == 0 {
        return;
    }
    if a == 255 || *dst == 0 {
        *dst = premul(r, g, b, a);
        return;
    }
    let sa = a as u32;
    let inv = 255 - sa;
    let da = (*dst >> 24) & 0xff;
    let dr = (*dst >> 16) & 0xff;
    let dg = (*dst >> 8) & 0xff;
    let db = *dst & 0xff;
    let out_a = sa + (da * inv + 127) / 255;
    let out_r = (r as u32 * sa + dr * inv + 127) / 255;
    let out_g = (g as u32 * sa + dg * inv + 127) / 255;
    let out_b = (b as u32 * sa + db * inv + 127) / 255;
    *dst = (out_a.min(255) << 24)
        | (out_r.min(255) << 16)
        | (out_g.min(255) << 8)
        | out_b.min(255);
}

/// 计算点到带四角独立圆角矩形的有符号距离（<=0 表示在矩形内）。
pub(super) fn sdf_rounded_rect(
    px: f32,
    py: f32,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    radii: [f32; 4],
) -> f32 {
    let cx = (left + right) * 0.5;
    let cy = (top + bottom) * 0.5;
    let hw = (right - left) * 0.5;
    let hh = (bottom - top) * 0.5;
    let dx = px - cx;
    let dy = py - cy;
    let r = match (dx >= 0., dy >= 0.) {
        (false, false) => radii[0],
        (true, false) => radii[1],
        (false, true) => radii[2],
        (true, true) => radii[3],
    }
    .min(hw)
    .min(hh);
    let qx = dx.abs() - hw + r;
    let qy = dy.abs() - hh + r;
    qx.max(0.).hypot(qy.max(0.)) + qx.max(qy).min(0.) - r
}

fn mode_tag(mode: TaskbarMode) -> u8 {
    match mode {
        TaskbarMode::Clear => 0,
        TaskbarMode::Blur => 1,
        TaskbarMode::Acrylic => 2,
        TaskbarMode::Mica => 3,
        TaskbarMode::Solid => 4,
        TaskbarMode::Gradient => 5,
        TaskbarMode::Normal => 6,
    }
}

fn mode_name(mode: TaskbarMode) -> &'static str {
    match mode {
        TaskbarMode::Clear => "clear",
        TaskbarMode::Blur => "blur",
        TaskbarMode::Acrylic => "acrylic",
        TaskbarMode::Mica => "mica",
        TaskbarMode::Solid => "solid",
        TaskbarMode::Gradient => "gradient",
        TaskbarMode::Normal => "normal",
    }
}

fn resolve_base_rgb(c: &Taskbar, light: bool, gradient: bool) -> (u8, u8, u8) {
    if c.wallpaper_tint
        && let Some(bgr) = state_machine::sample_wallpaper_bgr()
    {
        return (
            (bgr & 0xff) as u8,
            ((bgr >> 8) & 0xff) as u8,
            ((bgr >> 16) & 0xff) as u8,
        );
    }
    if c.custom_tint || gradient {
        return parse_hex_rgb(&c.tint_hex);
    }
    if light { (245, 247, 252) } else { (24, 26, 32) }
}

fn segment_fill_mode(
    c: &Taskbar,
    span_idx: usize,
    span_count: usize,
    gradient: bool,
    active_mode: TaskbarMode,
    shaped_backdrop: bool,
) -> Option<&str> {
    if c.segment_materials && span_count >= 2 {
        let mode = if span_count == 2 {
            if span_idx == 0 {
                c.segment_center_mode.as_str()
            } else {
                c.segment_right_mode.as_str()
            }
        } else {
            match span_idx {
                0 => c.segment_left_mode.as_str(),
                1 => c.segment_center_mode.as_str(),
                _ => c.segment_right_mode.as_str(),
            }
        };
        if mode != "inherit" && mode != "clear" && mode != "normal" {
            return Some(mode);
        }
    }
    if gradient {
        return Some("gradient");
    }
    if shaped_backdrop && active_mode != TaskbarMode::Normal {
        return Some(mode_name(active_mode));
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_chrome(
    pixels: &mut [u32],
    w: i32,
    h: i32,
    shape: &Shape,
    c: &Taskbar,
    scale: f32,
    gradient: bool,
    active_mode: TaskbarMode,
    shaped_backdrop: bool,
    light: bool,
    base_rgb: (u8, u8, u8),
) {
    let (sr, sg, sb) = base_rgb;
    let (er, eg, eb) = parse_hex_rgb(&c.gradient_end_hex);
    let (br, bg, bb, border_a, bw) = if c.border_width > 0 {
        let (r, g, b) = parse_hex_rgb(&c.border_hex);
        let a = ((c.border_opacity.min(100) * 255 + 50) / 100) as u8;
        let width = (c.border_width as f32 * scale).max(1.);
        (r, g, b, a, width)
    } else if shaped_backdrop && active_mode != TaskbarMode::Normal {
        // TAP + 自定义布局启用时补充 1px 柔和玻璃高光边，保证圆角与分段轮廓在全透明下清晰可辨。
        let (r, g, b, a) = if light {
            (0, 0, 0, 28)
        } else {
            (255, 255, 255, 42)
        };
        (r, g, b, a, scale.max(1.))
    } else {
        (0, 0, 0, 0, 0.)
    };
    let tint_a = ((c.tint_opacity.min(100) * 255 + 50) / 100) as u8;
    let tinted = c.wallpaper_tint || c.custom_tint;
    let shadow_r = (6. * scale).max(3.);
    let radii = shape.radius.map(|v| v as f32);
    let top = shape.top as f32;
    let bottom = shape.bottom as f32;

    for (idx, &(l, r)) in shape.spans.iter().enumerate() {
        let lf = l as f32;
        let rf = r as f32;
        let span_w = (rf - lf).max(1.);
        let fill = segment_fill_mode(c, idx, shape.spans.len(), gradient, active_mode, shaped_backdrop);
        let pad = if c.shadow_enabled { shadow_r.ceil() as i32 + 2 } else { 2 };
        let x0 = (l - pad).max(0);
        let x1 = (r + pad).min(w);
        let y0 = (shape.top - pad).max(0);
        let y1 = (shape.bottom + pad).min(h);
        for y in y0..y1 {
            let py = y as f32 + 0.5;
            let row = (y as usize) * (w as usize);
            for x in x0..x1 {
                let px = x as f32 + 0.5;
                let dist = sdf_rounded_rect(px, py, lf, top, rf, bottom, radii);
                let slot = &mut pixels[row + x as usize];
                if c.shadow_enabled && dist > 0. && dist < shadow_r {
                    let s = 1. - dist / shadow_r;
                    let a = (s * s * 68.).round() as u8;
                    blend_pixel(slot, 0, 0, 0, a);
                }
                if dist <= 0.5 {
                    let cov = (0.5 - dist).clamp(0., 1.);
                    if let Some(mode) = fill {
                        let (fr, fg, fb, fa) = match mode {
                            "gradient" => {
                                let t = ((px - lf) / span_w).clamp(0., 1.);
                                (
                                    (sr as f32 + (er as f32 - sr as f32) * t).round() as u8,
                                    (sg as f32 + (eg as f32 - sg as f32) * t).round() as u8,
                                    (sb as f32 + (eb as f32 - sb as f32) * t).round() as u8,
                                    tint_a.max(120),
                                )
                            }
                            "clear" => (
                                sr,
                                sg,
                                sb,
                                if tinted {
                                    tint_a.clamp(32, 195)
                                } else if light {
                                    72
                                } else {
                                    48
                                },
                            ),
                            "solid" => (sr, sg, sb, 255),
                            "mica" => (sr, sg, sb, 205),
                            "blur" => (sr, sg, sb, if light { 165 } else { 135 }),
                            "acrylic" => (
                                sr,
                                sg,
                                sb,
                                if tinted {
                                    tint_a.clamp(80, 225)
                                } else if light {
                                    195
                                } else {
                                    172
                                },
                            ),
                            _ => (sr, sg, sb, tint_a.max(110)),
                        };
                        blend_pixel(slot, fr, fg, fb, (fa as f32 * cov).round() as u8);
                    }
                    if bw > 0. && dist >= -bw - 0.5 {
                        let inner = (dist + bw + 0.5).clamp(0., 1.);
                        let edge = cov.min(inner);
                        blend_pixel(slot, br, bg, bb, (border_a as f32 * edge).round() as u8);
                    }
                }
            }
        }
    }
}

/// 管理可逆的 Windows 任务栏原生元素与实验性尺寸注册表项，退出或关闭时恢复用户原值。
#[derive(Default)]
pub(super) struct ShellPrefs {
    originals: HashMap<&'static str, Option<u32>>,
}

impl ShellPrefs {
    pub fn apply(&mut self, c: &Taskbar) {
        let mut desired: Vec<(&'static str, Option<u32>)> = Vec::new();
        desired.push(("TaskbarDa", c.hide_widgets.then_some(0)));
        desired.push(("SearchboxTaskbarMode", c.hide_search.then_some(0)));
        desired.push(("ShowTaskViewButton", c.hide_task_view.then_some(0)));
        let size_val = if c.experimental_metrics {
            match c.taskbar_size.as_str() {
                "small" => Some(0),
                "medium" => Some(1),
                "large" => Some(2),
                _ => None,
            }
        } else {
            None
        };
        desired.push(("TaskbarSi", size_val));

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
    fn chrome_renderer_draws_border_shadow_and_gradient_pixels() {
        let shape = Shape {
            spans: vec![(10, 190)],
            top: 4,
            bottom: 44,
            radius: [12, 12, 12, 12],
        };
        let c = Taskbar {
            border_width: 2,
            border_hex: "#FFFFFF".into(),
            border_opacity: 80,
            shadow_enabled: true,
            desktop_mode: "gradient".into(),
            tint_hex: "#FF0000".into(),
            gradient_end_hex: "#0000FF".into(),
            tint_opacity: 70,
            ..Default::default()
        };
        let mut pixels = vec![0u32; 200 * 48];
        render_chrome(
            &mut pixels,
            200,
            48,
            &shape,
            &c,
            1.0,
            true,
            TaskbarMode::Gradient,
            false,
            false,
            (255, 0, 0),
        );
        // 中心区域应有渐变填充
        assert_ne!(pixels[24 * 200 + 100], 0);
        // 顶部边缘外侧应有阴影
        assert_ne!(pixels[2 * 200 + 100], 0);
        // 左侧偏红，右侧偏蓝
        let left_px = pixels[24 * 200 + 25];
        let right_px = pixels[24 * 200 + 175];
        assert!(((left_px >> 16) & 0xff) > ((right_px >> 16) & 0xff));
        assert!((right_px & 0xff) > (left_px & 0xff));
    }

    #[test]
    fn shaped_backdrop_renders_capsules_and_keeps_segment_gaps_transparent() {
        let shape = Shape {
            spans: vec![(10, 80), (140, 210)],
            top: 4,
            bottom: 44,
            radius: [12, 12, 12, 12],
        };
        let c = Taskbar {
            use_win11_tap: true,
            desktop_mode: "clear".into(),
            layout: "two".into(),
            ..Default::default()
        };
        let mut pixels = vec![0u32; 240 * 48];
        render_chrome(
            &mut pixels,
            240,
            48,
            &shape,
            &c,
            1.0,
            false,
            TaskbarMode::Clear,
            true,
            false,
            (24, 26, 32),
        );
        // 胶囊内部应有半透明玻璃底色
        assert_ne!(pixels[24 * 240 + 45], 0);
        assert_ne!(pixels[24 * 240 + 175], 0);
        // 两段之间的间隙必须完全透明
        assert_eq!(pixels[24 * 240 + 110], 0);
    }
}
