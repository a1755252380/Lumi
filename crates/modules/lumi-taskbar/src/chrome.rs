//! Click-through layered gradient overlay and reversible Windows Explorer taskbar button preferences.

use lumi_core::config::Taskbar;
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Registry::*},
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
    (
        ((raw >> 16) & 0xff) as u8,
        ((raw >> 8) & 0xff) as u8,
        (raw & 0xff) as u8,
    )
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
        c.enabled && c.uses_gradient()
    }

    pub fn hide(&mut self) {
        if self.last_key.take().is_some() {
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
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
    if c.custom_tint || c.uses_gradient() {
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

/// 异常中断后的任务栏系统状态恢复日志（位于 data_dir/cache/taskbar-recovery.txt）。
/// 仅记录 Lumi 接管前的原始系统值，避免强杀/崩溃后把 Lumi 写入的 0 当作用户原值。
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub(super) struct RecoveryJournal {
    pub reg_originals: HashMap<String, Option<u32>>,
    /// (monitor_area, original_work_area)
    pub workareas: Vec<(RECT, RECT)>,
}

fn recovery_path() -> std::path::PathBuf {
    lumi_core::config::AppConfig::data_dir()
        .join("cache")
        .join("taskbar-recovery.txt")
}

fn fmt_rect(r: RECT) -> String {
    format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
}

fn parse_rect(s: &str) -> Option<RECT> {
    let mut parts = s.split(',').map(|p| p.trim().parse::<i32>().ok());
    Some(RECT {
        left: parts.next()??,
        top: parts.next()??,
        right: parts.next()??,
        bottom: parts.next()??,
    })
}

impl RecoveryJournal {
    fn encode(&self) -> String {
        let mut lines = Vec::new();
        let mut keys: Vec<_> = self.reg_originals.keys().collect();
        keys.sort();
        for k in keys {
            let v = match self.reg_originals.get(k).copied().flatten() {
                Some(n) => n.to_string(),
                None => "none".to_string(),
            };
            lines.push(format!("reg:{k}={v}"));
        }
        for &(monitor, work) in &self.workareas {
            lines.push(format!("workarea:{}={}", fmt_rect(monitor), fmt_rect(work)));
        }
        lines.join("\n")
    }

    fn decode(text: &str) -> Self {
        let mut journal = Self::default();
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("reg:")
                && let Some((k, v)) = rest.split_once('=')
            {
                let orig = if v == "none" {
                    None
                } else {
                    match v.parse::<u32>() {
                        Ok(n) => Some(n),
                        Err(_) => continue,
                    }
                };
                journal.reg_originals.insert(k.to_string(), orig);
            } else if let Some(rest) = line.strip_prefix("workarea:")
                && let Some((m, w)) = rest.split_once('=')
                && let (Some(mr), Some(wr)) = (parse_rect(m), parse_rect(w))
            {
                journal.workareas.push((mr, wr));
            }
        }
        journal
    }

    fn is_empty(&self) -> bool {
        self.reg_originals.is_empty() && self.workareas.is_empty()
    }

    fn load() -> Self {
        std::fs::read_to_string(recovery_path())
            .map(|s| Self::decode(&s))
            .unwrap_or_default()
    }

    fn save(&self) {
        let path = recovery_path();
        if self.is_empty() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(&path, self.encode());
    }
}

pub(super) fn persist_workarea_entry(monitor: RECT, original_work: RECT) {
    let mut journal = RecoveryJournal::load();
    journal.workareas.retain(|(m, _)| *m != monitor);
    journal.workareas.push((monitor, original_work));
    journal.save();
}

pub(super) fn clear_workarea_entry(monitor: RECT) {
    let mut journal = RecoveryJournal::load();
    let before = journal.workareas.len();
    journal.workareas.retain(|(m, _)| *m != monitor);
    if journal.workareas.len() != before {
        journal.save();
    }
}

/// 启动时调用：恢复上次异常退出残留的注册表项与工作区，保留用户在中断期间自行修改的新值。
pub(super) fn recover_orphaned_state(restore_workarea: impl Fn(RECT) -> bool) {
    let journal = RecoveryJournal::load();
    if journal.is_empty() {
        return;
    }
    let mut reg_changed = false;
    for (name, orig) in &journal.reg_originals {
        // 仅当注册表仍保持 Lumi 写入的 0 时才恢复原值；若用户已手动改回其他值则尊重用户选择。
        if read_adv_dword(name) == Some(0) {
            restore_adv_dword(name, *orig);
            reg_changed = true;
        }
    }
    if reg_changed {
        notify_tray_settings();
    }
    let displays = lumi_core::display::topology();
    for &(monitor, work) in &journal.workareas {
        if let Some(current) = displays.iter().find(|d| d.area == monitor)
            && current.work.bottom == monitor.bottom
        {
            let _ = restore_workarea(work);
        }
    }
    let _ = std::fs::remove_file(recovery_path());
}

/// 管理可逆的 Windows 任务栏原生按钮注册表项，退出或关闭时恢复用户原值。
#[derive(Default)]
pub(super) struct ShellPrefs {
    originals: HashMap<&'static str, Option<u32>>,
}

impl ShellPrefs {
    fn sync_journal(&self) {
        let mut journal = RecoveryJournal::load();
        journal.reg_originals = self
            .originals
            .iter()
            .map(|(&k, &v)| (k.to_string(), v))
            .collect();
        journal.save();
    }

    pub fn apply(&mut self, c: &Taskbar) {
        let desired = [
            ("TaskbarDa", (c.enabled && c.hide_widgets).then_some(0)),
            (
                "SearchboxTaskbarMode",
                (c.enabled && c.hide_search).then_some(0),
            ),
            (
                "ShowTaskViewButton",
                (c.enabled && c.hide_task_view).then_some(0),
            ),
        ];

        let mut changed = false;
        let mut journal_dirty = false;
        for (name, target) in desired {
            match target {
                Some(val) => {
                    if !self.originals.contains_key(name) {
                        self.originals.insert(name, read_adv_dword(name));
                        journal_dirty = true;
                    }
                    if read_adv_dword(name) != Some(val) && write_adv_dword(name, val) {
                        changed = true;
                    }
                }
                None => {
                    if let Some(orig) = self.originals.remove(name) {
                        journal_dirty = true;
                        // 仅当当前值仍为 Lumi 写入的 0 时才恢复，避免覆盖用户在运行期间手动改过的系统设置。
                        if read_adv_dword(name) == Some(0) {
                            restore_adv_dword(name, orig);
                            changed = true;
                        }
                    }
                }
            }
        }
        if journal_dirty {
            self.sync_journal();
        }
        if changed {
            notify_tray_settings();
        }
    }

    pub fn restore_all(&mut self) {
        if self.originals.is_empty() {
            return;
        }
        let mut changed = false;
        for (name, orig) in self.originals.drain() {
            if read_adv_dword(name) == Some(0) {
                restore_adv_dword(name, orig);
                changed = true;
            }
        }
        self.sync_journal();
        if changed {
            notify_tray_settings();
        }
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

    #[test]
    fn recovery_journal_roundtrips_registry_and_workarea_entries() {
        let mut journal = RecoveryJournal::default();
        journal
            .reg_originals
            .insert("SearchboxTaskbarMode".into(), Some(2));
        journal.reg_originals.insert("TaskbarDa".into(), None);
        journal.workareas.push((
            RECT {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1440,
            },
            RECT {
                left: 0,
                top: 0,
                right: 2560,
                bottom: 1392,
            },
        ));
        let encoded = journal.encode();
        let decoded = RecoveryJournal::decode(&encoded);
        assert_eq!(decoded, journal);
    }

    #[test]
    fn chrome_overlay_needed_respects_enabled_and_all_gradient_sources() {
        let mut c = Taskbar {
            enabled: false,
            desktop_mode: "gradient".into(),
            ..Default::default()
        };
        assert!(!ChromeOverlay::needed(&c));
        c.enabled = true;
        assert!(ChromeOverlay::needed(&c));
        c.desktop_mode = "clear".into();
        c.hover_mode = "gradient".into();
        assert!(ChromeOverlay::needed(&c));
        c.hover_mode = "inherit".into();
        c.separate_theme_modes = true;
        c.light_maximized_mode = "gradient".into();
        assert!(ChromeOverlay::needed(&c));
        c.separate_theme_modes = false;
        c.rules = "DISPLAY2=gradient".into();
        assert!(ChromeOverlay::needed(&c));
    }
}
