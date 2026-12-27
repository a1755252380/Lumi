slint::slint! {
    #[edition = "1.19"]
    export { SpectrumTools, Theme } from "tools.slint";
}
use super::{SpectrumPlacement, dimensions};
use lumi_core::{
    config::{SpectrumSizeMode, Visualizer},
    display::to_pixels,
};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use std::{
    cell::RefCell,
    sync::{Mutex, mpsc},
    time::Instant,
};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint},
};

const PANEL_WIDTH: f32 = 788.;
const PANEL_HEIGHT: f32 = 167.;
const COMPACT_WIDTH: f32 = 70.;
const COMPACT_HEIGHT: f32 = 34.;
const AUTO_COLLAPSE_MS: u128 = 1800;
const AUTO_FADE_LEAD_MS: u128 = 240;
const PANEL_LEAVE_PAD_DIP: f32 = 20.;
const FRAME_MASK: u32 = windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW.0
    | windows::Win32::UI::WindowsAndMessaging::WS_POPUP.0;

const PALETTES: [&str; 7] = [
    "original",
    "prism",
    "ice_aurora",
    "warm_twilight",
    "mint_breeze",
    "violet_mist",
    "auto",
];
type Action = (String, i32);

#[derive(Clone, PartialEq)]
struct View {
    bounds: RECT,
    open: bool,
    fading: bool,
    light: bool,
    size: [i32; 2],
    config: Visualizer,
}

// Slint 使用自己的事件循环，宿主只发送有变化的视图，闲置回收由单次定时器触发。
type Update = (View, mpsc::Sender<Action>);
static NEXT: Mutex<Option<Update>> = Mutex::new(None);
thread_local! {
    static UI: RefCell<Option<SpectrumTools>> = const { RefCell::new(None) };
    static IDLE_RELEASE: slint::Timer = slint::Timer::default();
}

fn publish(update: Option<Update>) {
    *NEXT.lock().unwrap() = update;
    crate::host::slint_loop::invoke(refresh);
}
fn refresh() {
    let Some((view, tx)) = NEXT.lock().unwrap().clone() else {
        IDLE_RELEASE.with(|timer| crate::host::slint_loop::hide_tools(&UI, timer));
        return;
    };
    IDLE_RELEASE.with(slint::Timer::stop);
    UI.with_borrow_mut(|slot| {
        if slot.is_none() {
            match SpectrumTools::new() {
                Ok(ui) => *slot = Some(ui),
                Err(e) => {
                    eprintln!("创建频谱工具栏失败: {e}");
                    return;
                }
            }
        }
        let ui = slot.as_ref().unwrap();
        let v = &view.config;
        if !ui.window().is_visible() {
            ui.global::<Theme>().set_dark_mode(!view.light);
        }
        let resized = !ui.window().is_visible() || ui.get_expanded() != view.open;
        let id = Visualizer::SPECTRUM_STYLES
            .iter()
            .position(|&s| s == v.spectrum_style())
            .unwrap_or(0) as i32;

        if resized {
            ui.set_first((id - 2).clamp(0, 4));
        }
        ui.set_style_id(id);
        ui.set_expanded(view.open);
        ui.set_fading(view.fading);
        ui.set_locked(!v.can_edit_layout());
        ui.set_flipped(v.flipped);
        ui.set_pinned(v.topmost);
        ui.set_full(v.size_mode == SpectrumSizeMode::FullWidth);
        ui.set_hide_quiet(!v.idle_breathing);
        ui.set_palette_id(if v.color_rgb == Some([255; 3]) {
            -2
        } else if v.color_rgb.is_some() {
            -1
        } else {
            PALETTES
                .iter()
                .position(|&p| p == v.palette)
                .map_or(-1, |i| i as i32)
        });
        let [r, g, b] = v.color_rgb.unwrap_or([147, 128, 237]);
        ui.set_custom(slint::Color::from_rgb_u8(r, g, b));
        ui.set_hex_text(format!("#{r:02X}{g:02X}{b:02X}").into());
        ui.set_color_invalid(false);
        ui.set_gain((v.sensitivity * 100.).round() as i32);
        ui.set_damping((v.damping_decay * 100.).round() as i32);
        ui.set_alpha((v.opacity * 100.).round() as i32);
        ui.set_w(view.size[0]);
        ui.set_h(view.size[1]);
        let close = tx.clone();
        ui.window().on_close_requested(move || {
            let _ = close.send(("close".into(), 0));
            slint::CloseRequestResponse::KeepWindowShown
        });
        let weak = ui.as_weak();
        let tx_action = tx.clone();
        ui.on_action(move |name, n| {
            if name == "material" {
                if let Some(panel) = weak.upgrade() {
                    apply_window_style(&panel);
                }
                return;
            }
            let _ = tx_action.send((name.into(), n));
        });
        let weak_color = ui.as_weak();
        ui.on_set_color(move |text| {
            if let Some([r, g, b]) = parse_color_code(text.as_str()) {
                let packed = ((r as i32) << 16) | ((g as i32) << 8) | (b as i32);
                if let Some(panel) = weak_color.upgrade() {
                    panel.set_custom(slint::Color::from_rgb_u8(r, g, b));
                    panel.set_hex_text(format!("#{r:02X}{g:02X}{b:02X}").into());
                    panel.set_color_invalid(false);
                }
                let _ = tx.send(("color".into(), packed));
            } else if let Some(panel) = weak_color.upgrade() {
                panel.set_color_invalid(true);
            }
        });
        let r = view.bounds;
        let target_size = PhysicalSize::new(
            (r.right - r.left).max(1) as u32,
            (r.bottom - r.top).max(1) as u32,
        );
        ui.window()
            .set_position(PhysicalPosition::new(r.left, r.top));
        ui.window().set_size(target_size);
        let was_hidden = !ui.window().is_visible();
        if was_hidden {
            apply_window_style(ui);
            if let Err(e) = ui.show() {
                eprintln!("无法显示频谱工具栏: {e}");
                return;
            }
            apply_window_style(ui);
            schedule_style_verify(ui);
            ui.window().request_redraw();
        } else if resized {
            apply_window_style(ui);
        }
    });
}

/// 通过 Shell ITaskbarList 兜底移除任务栏按钮，防止首次异步创建窗口时残留。
unsafe fn remove_taskbar_tab(hwnd: HWND) {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    };
    use windows::Win32::UI::Shell::{ITaskbarList, TaskbarList};
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        if let Ok(list) = CoCreateInstance::<_, ITaskbarList>(&TaskbarList, None, CLSCTX_INPROC_SERVER)
            && list.HrInit().is_ok()
        {
            let _ = list.DeleteTab(hwnd);
        }
        if initialized {
            windows::Win32::System::Com::CoUninitialize();
        }
    }
}

/// 首次显示后在下一帧复核一次 Win32 样式，防止 Winit 异步建窗或延迟重置样式导致任务栏图标残留。
fn schedule_style_verify(panel: &SpectrumTools) {
    for delay_ms in [16u64, 80] {
        let weak = panel.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(delay_ms), move || {
            if let Some(ui) = weak.upgrade()
                && ui.window().is_visible()
            {
                apply_window_style(&ui);
            }
        });
    }
}

// 剥离 Winit 残留标题栏/边框并强制标记为工具窗口（不占任务栏）。
// 圆角透明完全由 Slint 自身 per-pixel alpha 绘制，不再启用会溢出圆角的系统模糊或 SetWindowRgn。
fn apply_window_style(panel: &SpectrumTools) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TRANSITIONS_FORCEDISABLED,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    let provider = panel.window().window_handle();
    let Ok(handle) = provider.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(raw.hwnd.get() as _);
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let dark = i32::from(panel.global::<Theme>().get_dark_mode());
    let disabled = 1i32;
    let no_backdrop = DWMSBT_NONE;
    let corner = DWMWCP_DONOTROUND;
    unsafe {
        // Winit 的 no-frame 仍可能保留 WS_CAPTION/WS_THICKFRAME，导致顶部出现原生标题栏和外框阴影。
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let next_style = (style & !FRAME_MASK) | WS_POPUP.0;
        let style_changed = next_style != style;

        // 无论收起还是展开，工具栏均不占任务栏；收起态额外加 WS_EX_NOACTIVATE 避免抢焦点。
        let ex_flags = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let next_ex = (ex_flags | WS_EX_TOOLWINDOW.0) & !WS_EX_APPWINDOW.0;
        let next_ex = if panel.get_expanded() {
            next_ex & !WS_EX_NOACTIVATE.0
        } else {
            next_ex | WS_EX_NOACTIVATE.0
        };
        let ex_changed = next_ex != ex_flags;
        let needs_taskbar_detach =
            (ex_flags & WS_EX_TOOLWINDOW.0 == 0) || (ex_flags & WS_EX_APPWINDOW.0 != 0);
        let was_visible = IsWindowVisible(hwnd).as_bool();

        if needs_taskbar_detach && was_visible {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        if style_changed {
            SetWindowLongPtrW(hwnd, GWL_STYLE, next_style as isize);
        }
        if ex_changed {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next_ex as isize);
        }
        if style_changed || ex_changed {
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        if needs_taskbar_detach {
            remove_taskbar_tab(hwnd);
            if was_visible {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }

        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&dark as *const i32).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&disabled as *const i32).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_SYSTEMBACKDROP_TYPE,
            (&no_backdrop.0 as *const i32).cast(),
            4,
        );
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            std::ptr::from_ref(&corner).cast(),
            std::mem::size_of_val(&corner) as u32,
        );
    }
}

#[derive(Default)]
pub(super) struct Editor {
    since: Option<Instant>,
    leave: Option<Instant>,
    panel_leave: Option<Instant>,
    interacting: bool,
    mouse_down: bool,
    view: Option<View>,
    channel: Option<(mpsc::Sender<Action>, mpsc::Receiver<Action>)>,
    pub open: bool,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.hide();
    }
}

fn toolbar(p: &SpectrumPlacement, open: bool) -> RECT {
    let px = |x| to_pixels(x, p.dpi);
    let area = p.work;
    let max_w = (area.right - area.left).max(1);
    let (w, h) = if open {
        (px(PANEL_WIDTH).min(max_w), px(PANEL_HEIGHT))
    } else {
        (px(COMPACT_WIDTH), px(COMPACT_HEIGHT))
    };
    let r = p.bounds;
    let gap = px(if open { 14. } else { 8. });
    let x = if open {
        (r.left + r.right - w) / 2
    } else {
        r.right - w - gap
    };
    let above = r.top - gap - h;
    let y = if above >= area.top {
        above
    } else if open {
        r.bottom + gap
    } else {
        r.top + gap
    };
    let left = x.clamp(area.left, (area.right - w).max(area.left));
    let top = y.clamp(area.top, (area.bottom - h).max(area.top));
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

fn desktop_at(pt: POINT, hwnd: Option<HWND>) -> bool {
    // 背景层不能因为指针经过遮挡它的应用而弹出控件。
    unsafe {
        let hit = WindowFromPoint(pt);
        if hwnd.is_some_and(|h| hit == h) {
            return true;
        }
        let mut name = [0u16; 64];
        let n = GetClassNameW(GetAncestor(hit, GA_ROOT), &mut name);
        matches!(
            String::from_utf16_lossy(&name[..n.max(0) as usize]).as_str(),
            "Progman" | "WorkerW"
        )
    }
}
impl Editor {
    pub fn visible(&self) -> bool {
        self.view.is_some()
    }
    pub fn hide(&mut self) {
        self.open = false;
        self.since = None;
        self.leave = None;
        self.panel_leave = None;
        self.interacting = false;
        self.channel = None;
        if self.view.take().is_some() {
            publish(None);
        }
    }
    pub fn poll(
        &mut self,
        p: &SpectrumPlacement,
        hwnd: Option<HWND>,
        v: &Visualizer,
        light: bool,
        drag: bool,
    ) -> Option<Visualizer> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
        };
        let mut change = None;
        let mut opened_now = false;
        if let Some((_, rx)) = &self.channel {
            for (key, n) in rx.try_iter() {
                match key.as_str() {
                    "open" => {
                        self.open = true;
                        self.panel_leave = None;
                        self.interacting = false;
                        opened_now = true;
                    }
                    "interacting" => {
                        self.interacting = n != 0;
                        if self.interacting {
                            self.panel_leave = None;
                        }
                    }
                    "close" => {
                        self.hide();
                        return change;
                    }
                    _ => apply(change.get_or_insert_with(|| v.clone()), p, &key, n),
                }
            }
        }
        let mut pt = POINT::default();
        if unsafe { GetCursorPos(&mut pt) }.is_err() {
            self.hide();
            return change;
        }
        let pressed_now = unsafe {
            GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 || GetAsyncKeyState(VK_RBUTTON.0 as i32) < 0
        };
        let just_pressed = pressed_now && !self.mouse_down;
        self.mouse_down = pressed_now;

        let inside = |r: RECT, d: i32| {
            pt.x >= r.left - d && pt.x < r.right + d && pt.y >= r.top - d && pt.y < r.bottom + d
        };
        let now = Instant::now();
        let mut fading = false;
        if self.open && !opened_now {
            let over_panel = self
                .view
                .as_ref()
                .is_some_and(|view| inside(view.bounds, 0));
            let over_panel_pad = self
                .view
                .as_ref()
                .is_some_and(|view| inside(view.bounds, to_pixels(PANEL_LEAVE_PAD_DIP, p.dpi)));
            let over_spectrum =
                inside(p.bounds, 0) && (v.topmost || desktop_at(pt, hwnd));
            let over_spectrum_unlocked = v.can_edit_layout() && inside(p.bounds, 0);

            if just_pressed
                && !over_panel
                && !self.interacting
                && !drag
                && !over_spectrum_unlocked
            {
                if over_spectrum {
                    self.open = false;
                    self.panel_leave = None;
                } else {
                    self.hide();
                    return change;
                }
            } else if over_panel_pad || self.interacting || drag {
                self.panel_leave = None;
            } else {
                let elapsed = self.panel_leave.get_or_insert(now).elapsed().as_millis();
                if elapsed >= AUTO_COLLAPSE_MS {
                    if over_spectrum {
                        self.open = false;
                        self.panel_leave = None;
                    } else {
                        self.hide();
                        return change;
                    }
                } else if elapsed >= AUTO_COLLAPSE_MS - AUTO_FADE_LEAD_MS {
                    fading = true;
                }
            }
        }
        if !self.open {
            self.panel_leave = None;
            let over = self
                .view
                .as_ref()
                .is_some_and(|view| inside(view.bounds, to_pixels(5., p.dpi)));
            if !drag && (over || (inside(p.bounds, 0) && (v.topmost || desktop_at(pt, hwnd)))) {
                self.leave = None;
                let delay = if v.can_edit_layout() { 150 } else { 600 };
                if self.since.get_or_insert(now).elapsed().as_millis() < delay && !self.visible() {
                    return change;
                }
            } else {
                self.since = None;
                if !self.visible()
                    || drag
                    || self.leave.get_or_insert(now).elapsed().as_millis() > 250
                {
                    self.hide();
                    return change;
                }
            }
        }
        let (w, h) = dimensions(p.bounds);
        let size = [w, h].map(|n| (n as f32 * 96. / p.dpi as f32).round() as i32);
        let bounds = toolbar(p, self.open);
        let config = change.as_ref().unwrap_or(v);
        if self.view.as_ref().is_none_or(|last| {
            last.bounds != bounds
                || last.open != self.open
                || last.fading != fading
                || last.light != light
                || last.size != size
                || &last.config != config
        }) {
            let view = View {
                bounds,
                open: self.open,
                fading,
                light,
                size,
                config: config.clone(),
            };
            let (tx, _) = self.channel.get_or_insert_with(mpsc::channel);
            publish(Some((view.clone(), tx.clone())));
            self.view = Some(view);
        }
        change
    }
}

fn apply(v: &mut Visualizer, p: &SpectrumPlacement, key: &str, n: i32) {
    let scale = 96. / p.dpi as f32;
    let (w, h) = dimensions(p.bounds);
    let (aw, ah) = dimensions(p.work);
    let unlocked = v.can_edit_layout();
    let free = |v: &mut Visualizer| {
        v.position = Some(p.position());
        v.size = Some([w as f32 * scale, h as f32 * scale]);
        v.anchor = "floating".into();
        v.size_mode = SpectrumSizeMode::Standard;
    };
    match key {
        "style" => {
            if let Some(s) = Visualizer::SPECTRUM_STYLES.get(n as usize) {
                v.style = (*s).into();
            }
        }
        "white" => v.color_rgb = Some([255; 3]),
        "color" => {
            let r = ((n >> 16) & 0xff) as u8;
            let g = ((n >> 8) & 0xff) as u8;
            let b = (n & 0xff) as u8;
            v.color_rgb = Some([r, g, b]);
        }
        "red" | "green" | "blue" => {
            let index = match key {
                "red" => 0,
                "green" => 1,
                _ => 2,
            };
            v.color_rgb.get_or_insert([147, 128, 237])[index] = n.clamp(0, 255) as u8;
        }
        "palette" => {
            if let Some(s) = PALETTES.get(n as usize) {
                v.palette = (*s).into();
                v.color_rgb = None;
                if *s == "auto" {
                    v.sync_album_color = true;
                }
            }
        }
        "lock" => {
            if unlocked {
                v.drag_unlocked = false;
            } else {
                free(v);
                v.drag_unlocked = true;
            }
        }
        "quiet" => v.idle_breathing = !v.idle_breathing,
        "pin" => v.topmost = !v.topmost,
        "flip" => v.flipped = !v.flipped,
        "gain" => v.sensitivity = n.clamp(50, 250) as f32 / 100.,
        "damping" => v.damping_decay = n.clamp(5, 22) as f32 / 100.,
        "alpha" => v.opacity = n.clamp(20, 100) as f32 / 100.,
        "reset" => {
            v.position = None;
            v.size = None;
            v.anchor = "floating".into();
            v.size_mode = Default::default();
        }
        "full" => {
            if v.size_mode == SpectrumSizeMode::FullWidth {
                v.size_mode = SpectrumSizeMode::Standard;
                // 若此前保存的宽度已接近全屏，切换回标准时恢复默认宽度以便看到明显变化。
                if let Some(size) = &mut v.size {
                    let full_dip = aw as f32 * scale;
                    if size[0] >= full_dip * 0.98 {
                        size[0] = (480.0_f32).min(full_dip);
                    }
                }
            } else {
                v.size_mode = SpectrumSizeMode::FullWidth;
            }
        }
        "bottom" => v.anchor = "above_taskbar".into(),
        "center" | "top" => {
            v.anchor = "floating".into();
            v.position = Some([
                ((aw - w) / 2) as f32 * scale,
                if key == "top" {
                    0.
                } else {
                    ((ah - h) / 2) as f32 * scale
                },
            ]);
        }
        "width" | "height" => {
            let mut size = v.size.unwrap_or([480., v.height_px]);
            if key == "width" {
                size[0] = (n.max(100) as f32).min(aw as f32 * scale);
                v.size_mode = SpectrumSizeMode::Standard;
            } else {
                size[1] = (n.max(40) as f32).min(ah as f32 * scale);
            }
            v.size = Some(size);
        }
        _ => {}
    }
}

fn parse_color_code(input: &str) -> Option<[u8; 3]> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    let lower = s.to_ascii_lowercase();
    if let Some(rest) = lower
        .strip_prefix("rgb(")
        .or_else(|| lower.strip_prefix("rgba("))
        .and_then(|v| v.strip_suffix(')'))
    {
        let parts: Vec<&str> = rest
            .split(|c: char| c == ',' || c == '，' || c.is_ascii_whitespace())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.len() >= 3 {
            let r = parts[0].parse::<u16>().ok()?;
            let g = parts[1].parse::<u16>().ok()?;
            let b = parts[2].parse::<u16>().ok()?;
            if r <= 255 && g <= 255 && b <= 255 {
                return Some([r as u8, g as u8, b as u8]);
            }
        }
        return None;
    }
    let hex = s.strip_prefix('#').unwrap_or(s);
    if hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some([r, g, b]);
        }
        if hex.len() == 3 {
            let mut it = hex.bytes().map(|b| (b as char).to_digit(16));
            let r = it.next()?? as u8;
            let g = it.next()?? as u8;
            let b = it.next()?? as u8;
            return Some([r * 17, g * 17, b * 17]);
        }
    }
    let parts: Vec<&str> = s
        .split(|c: char| c == ',' || c == '，' || c.is_ascii_whitespace())
        .filter(|p| !p.is_empty())
        .collect();
    if parts.len() == 3 {
        let r = parts[0].parse::<u16>().ok()?;
        let g = parts[1].parse::<u16>().ok()?;
        let b = parts[2].parse::<u16>().ok()?;
        if r <= 255 && g <= 255 && b <= 255 {
            return Some([r as u8, g as u8, b as u8]);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_and_rgb_color_codes() {
        assert_eq!(parse_color_code("#9380ed"), Some([0x93, 0x80, 0xed]));
        assert_eq!(parse_color_code("9380ED"), Some([0x93, 0x80, 0xed]));
        assert_eq!(parse_color_code("#f0a"), Some([255, 0, 170]));
        assert_eq!(parse_color_code("rgb(12, 34, 56)"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("RGB(12,34,56)"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("rgba(12, 34, 56, 0.5)"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("12, 34, 56"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("12，34，56"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("12 34 56"), Some([12, 34, 56]));
        assert_eq!(parse_color_code("rgb(300, 0, 0)"), None);
        assert_eq!(parse_color_code("#12345"), None);
        assert_eq!(parse_color_code("invalid"), None);
    }

    fn placement(v: &Visualizer) -> SpectrumPlacement {
        let work = RECT {
            left: -1920,
            top: -80,
            right: 0,
            bottom: 960,
        };
        SpectrumPlacement::for_config(work, work, 144, v)
    }

    #[test]
    fn toolbar_stays_on_negative_monitor_and_flips_below() {
        let mut v = Visualizer::default();
        for xy in [[0., 0.], [4000., 4000.]] {
            v.position = Some(xy);
            let p = placement(&v);
            for open in [false, true] {
                let r = toolbar(&p, open);
                assert!(r.left >= p.work.left && r.right <= p.work.right);
                assert!(r.top >= p.work.top && r.bottom <= p.work.bottom);
                if open {
                    assert!(r.bottom <= p.bounds.top || r.top >= p.bounds.bottom);
                }
            }
        }
    }

    #[test]
    fn switching_preserves_custom_layout_and_full_width_restores_it() {
        let mut v = Visualizer {
            position: Some([50., 70.]),
            size: Some([650., 120.]),
            bar_count: 256,
            ..Default::default()
        };
        let p = placement(&v);
        for i in (0..9).cycle().take(100) {
            apply(&mut v, &p, "style", i);
            assert_eq!(v.spectrum_style(), Visualizer::SPECTRUM_STYLES[i as usize]);
        }
        apply(&mut v, &p, "full", 0);
        assert_eq!(dimensions(placement(&v).bounds).0, 1920);
        apply(&mut v, &p, "full", 0);
        assert_eq!(placement(&v).bounds, p.bounds);
        apply(&mut v, &p, "lock", 0);
        assert!(v.can_edit_layout());
        apply(&mut v, &p, "lock", 0);
        assert!(!v.can_edit_layout());
        assert_eq!(v.bar_count, 256);
        assert_eq!(placement(&v).bounds, p.bounds);
    }

    #[test]
    fn editing_prevents_silent_hiding() {
        let mut s = super::super::DesktopSpectrum::default();
        let now = Instant::now();
        s.quiet_since = Some(now);
        assert!(s.visible_at(false, now + std::time::Duration::from_millis(650)));
        assert!(!s.visible_at(false, now + std::time::Duration::from_millis(901)));
        s.editor.open = true;
        assert!(s.visible_at(false, now));
        assert!(s.quiet_since.is_none());
        // 关闭面板（如点击 x）后恢复静音淡出，但编辑器状态清空以允许再次呼出。
        s.editor.hide();
        assert!(!s.editor.open);
        assert!(!s.tools_visible());
        assert!(!s.visible_at(false, now));
    }
}

/// 独立进程运行，避免其他 Slint 测试占用线程事件循环。
#[test]
#[ignore = "需要 Windows 桌面，单独运行"]
fn native_spectrum_toolbar_snapshot() {
    let v = Visualizer {
        style: "frosted_pillars".into(),
        ..Default::default()
    };
    let (tx, rx) = mpsc::channel();
    let view = View {
        bounds: RECT {
            left: -10000,
            top: -10000,
            right: -9456,
            bottom: -9833,
        },
        open: true,
        fading: false,
        light: false,
        size: [680, 150],
        config: v,
    };
    let mut compact = view.clone();
    compact.open = false;
    compact.bounds.right = compact.bounds.left + 70;
    compact.bounds.bottom = compact.bounds.top + 34;
    *NEXT.lock().unwrap() = Some((compact, tx.clone()));
    crate::host::slint_loop::tools_backend().select().unwrap();
    refresh();
    slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
        UI.with_borrow(|slot| {
            use slint::platform::{PointerEventButton, WindowEvent};
            let ui = slot.as_ref().unwrap();
            let position = slint::LogicalPosition::new(17., 17.);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
        });
        *NEXT.lock().unwrap() = Some((view, tx));
        refresh();
    });
    slint::Timer::single_shot(std::time::Duration::from_millis(900), move || {
        assert_eq!(rx.try_recv().unwrap(), ("open".into(), 0));
        UI.with_borrow(|slot| {
            let ui = slot.as_ref().unwrap();
            let frame = ui.window().take_snapshot().unwrap();
            assert!(frame.width() >= 540 && frame.height() >= 160);
            if let Some(path) = std::env::var_os("LUMI_TOOLBAR_SNAPSHOT") {
                image::save_buffer(
                    path,
                    frame.as_bytes(),
                    frame.width(),
                    frame.height(),
                    image::ColorType::Rgba8,
                )
                .unwrap();
            }
            use slint::platform::{PointerEventButton, WindowEvent};
            let position = slint::LogicalPosition::new(185., 28.);
            let button = PointerEventButton::Left;
            ui.window()
                .dispatch_event(WindowEvent::PointerPressed { position, button });
            ui.window()
                .dispatch_event(WindowEvent::PointerReleased { position, button });
            assert_eq!(rx.try_recv().unwrap(), ("style".into(), 5));
            ui.hide().unwrap();
        });
        slint::quit_event_loop().unwrap();
    });
    slint::run_event_loop_until_quit().unwrap();
}

#[test]
#[ignore = "需要 Windows 桌面，单独运行"]
fn native_spectrum_toolbar_reopens_after_close() {
    verify_toolbar_reopen(false);
}

#[test]
#[ignore = "需要 Windows 桌面，等待真实闲置回收周期，单独运行"]
fn native_tools_release_and_recreate_after_idle() {
    verify_toolbar_reopen(true);
}

#[cfg(test)]
fn verify_toolbar_reopen(wait_for_release: bool) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use slint::platform::{PointerEventButton, WindowEvent};
    use windows::Win32::UI::WindowsAndMessaging::{GetWindowRect, IsWindowVisible};

    let v = Visualizer {
        style: "frosted_pillars".into(),
        ..Default::default()
    };
    let (tx1, rx1) = mpsc::channel();
    let expanded = View {
        bounds: RECT {
            left: -10000,
            top: -10000,
            right: -10000 + 788,
            bottom: -10000 + 167,
        },
        open: true,
        fading: false,
        light: false,
        size: [680, 150],
        config: v,
    };
    let mut compact = expanded.clone();
    compact.open = false;
    compact.bounds.right = compact.bounds.left + 70;
    compact.bounds.bottom = compact.bounds.top + 34;

    *NEXT.lock().unwrap() = Some((compact.clone(), tx1.clone()));
    crate::host::slint_loop::tools_backend().select().unwrap();
    refresh();

    let expanded_1 = expanded.clone();
    let tx1_open = tx1.clone();
    slint::Timer::single_shot(std::time::Duration::from_millis(150), move || {
        // 1. Expand
        *NEXT.lock().unwrap() = Some((expanded_1, tx1_open));
        refresh();
    });

    let compact_2 = compact.clone();
    slint::Timer::single_shot(std::time::Duration::from_millis(350), move || {
        // 2. Click close (x at 14 + 728 + 15 = 757, y = 12 + 15 = 27)
        UI.with_borrow(|slot| {
            let ui = slot.as_ref().unwrap();
            let pos = slint::LogicalPosition::new(757., 27.);
            ui.window().dispatch_event(WindowEvent::PointerPressed {
                position: pos,
                button: PointerEventButton::Left,
            });
            ui.window().dispatch_event(WindowEvent::PointerReleased {
                position: pos,
                button: PointerEventButton::Left,
            });
        });
        assert_eq!(rx1.try_recv().unwrap(), ("close".into(), 0));
        // 3. Hide (same as Editor::hide)
        *NEXT.lock().unwrap() = None;
        refresh();
        UI.with_borrow(|slot| {
            let ui = slot.as_ref().unwrap();
            eprintln!("after hide: slint is_visible={}", ui.window().is_visible());
        });
        // 4. Re-show compact with a new channel (same as Editor::poll after re-hover)
        let (tx2, rx2) = mpsc::channel();
        assert!(IDLE_RELEASE.with(slint::Timer::running));
        *NEXT.lock().unwrap() = Some((compact_2, tx2.clone()));
        refresh();
        assert!(!IDLE_RELEASE.with(slint::Timer::running));
        let expanded_2 = expanded.clone();
        slint::Timer::single_shot(std::time::Duration::from_millis(200), move || {
            UI.with_borrow(|slot| {
                let ui = slot.as_ref().unwrap();
                let slint_vis = ui.window().is_visible();
                let provider = ui.window().window_handle();
                let mut win32_vis = false;
                let mut rect = RECT::default();
                if let Ok(h) = provider.window_handle()
                    && let RawWindowHandle::Win32(raw) = h.as_raw()
                {
                    let hwnd = HWND(raw.hwnd.get() as _);
                    unsafe {
                        win32_vis = IsWindowVisible(hwnd).as_bool();
                        let _ = GetWindowRect(hwnd, &mut rect);
                    }
                }
                eprintln!(
                    "after reopen compact: slint_vis={slint_vis} win32_vis={win32_vis} rect={rect:?}"
                );
                assert!(slint_vis, "slint window should be visible after reopen");
                assert!(win32_vis, "win32 hwnd should be visible after reopen");
                // Click open button on compact pill
                let pos = slint::LogicalPosition::new(17., 17.);
                ui.window().dispatch_event(WindowEvent::PointerPressed {
                    position: pos,
                    button: PointerEventButton::Left,
                });
                ui.window().dispatch_event(WindowEvent::PointerReleased {
                    position: pos,
                    button: PointerEventButton::Left,
                });
            });
            assert_eq!(rx2.try_recv().unwrap(), ("open".into(), 0));
            *NEXT.lock().unwrap() = Some((expanded_2, tx2));
            refresh();
            if !wait_for_release {
                UI.with_borrow(|slot| slot.as_ref().unwrap().hide().unwrap());
                slint::quit_event_loop().unwrap();
                return;
            }
            let previous = UI.with_borrow(|slot| {
                let provider = slot.as_ref().unwrap().window().window_handle();
                let RawWindowHandle::Win32(raw) = provider.window_handle().unwrap().as_raw() else {
                    unreachable!()
                };
                HWND(raw.hwnd.get() as _)
            });
            let pending = NEXT.lock().unwrap().take();
            refresh();
            let wait = crate::host::slint_loop::TOOL_IDLE_TIMEOUT + std::time::Duration::from_secs(2);
            slint::Timer::single_shot(wait, move || {
                use windows::Win32::UI::WindowsAndMessaging::{
                    GWL_EXSTYLE, GetWindowLongPtrW, IsWindow, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
                };
                UI.with_borrow(|slot| assert!(slot.is_none()));
                assert!(!unsafe { IsWindow(previous) }.as_bool());
                *NEXT.lock().unwrap() = pending;
                refresh();
                slint::Timer::single_shot(std::time::Duration::from_millis(500), || {
                    UI.with_borrow(|slot| {
                        let ui = slot.as_ref().unwrap();
                        let provider = ui.window().window_handle();
                        let RawWindowHandle::Win32(raw) = provider.window_handle().unwrap().as_raw() else {
                            unreachable!()
                        };
                        let hwnd = HWND(raw.hwnd.get() as _);
                        unsafe {
                            assert!(IsWindowVisible(hwnd).as_bool());
                            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
                            assert_ne!(style & WS_EX_TOOLWINDOW.0, 0);
                            assert_eq!(style & WS_EX_APPWINDOW.0, 0);
                        }
                        ui.hide().unwrap();
                    });
                    slint::quit_event_loop().unwrap();
                });
            });
        });
    });

    slint::run_event_loop_until_quit().unwrap();
}
