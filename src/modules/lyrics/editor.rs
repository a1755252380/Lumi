slint::slint! {
    #[edition = "1.19"]
    export { LyricsTools, Theme } from "tools.slint";
}

use std::{
    cell::RefCell,
    sync::{Mutex, mpsc},
    time::Instant,
};

use lumi_core::{config::DesktopLyrics, display::to_pixels};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint},
};

use super::placement::{LyricsPlacement, rect_size};

const PANEL_WIDTH: f32 = 656.0;
const PANEL_HEIGHT: f32 = 167.0;
const COMPACT_WIDTH: f32 = 70.0;
const COMPACT_HEIGHT: f32 = 34.0;
const AUTO_COLLAPSE_MS: u128 = 1800;
const AUTO_FADE_LEAD_MS: u128 = 240;
const PANEL_LEAVE_PAD_DIP: f32 = 20.0;
const FRAME_MASK: u32 = windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW.0
    | windows::Win32::UI::WindowsAndMessaging::WS_POPUP.0;

const DEFAULT_LIT_RGB: [u8; 3] = [250, 253, 255];
const DEFAULT_DIM_RGB: [u8; 3] = [148, 163, 184];

type Action = (String, i32);

#[derive(Clone, PartialEq)]
struct View {
    bounds: RECT,
    open: bool,
    fading: bool,
    light: bool,
    size: [i32; 2],
    config: DesktopLyrics,
}

type Update = (View, mpsc::Sender<Action>);
static NEXT: Mutex<Option<Update>> = Mutex::new(None);
thread_local! {
    static UI: RefCell<Option<LyricsTools>> = const { RefCell::new(None) };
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
            match LyricsTools::new() {
                Ok(ui) => *slot = Some(ui),
                Err(e) => {
                    eprintln!("创建桌面歌词工具栏失败: {e}");
                    return;
                }
            }
        }
        let ui = slot.as_ref().unwrap();
        let cfg = &view.config;
        if !ui.window().is_visible() {
            ui.global::<Theme>().set_dark_mode(!view.light);
        }
        let resized = !ui.window().is_visible() || ui.get_expanded() != view.open;
        let style_id = DesktopLyrics::STYLES
            .iter()
            .position(|&s| s == cfg.style.as_str())
            .unwrap_or(2) as i32;

        ui.set_style_id(style_id);
        ui.set_expanded(view.open);
        ui.set_fading(view.fading);
        ui.set_locked(!cfg.can_edit_layout());
        ui.set_floating_layer(cfg.is_floating_layer());
        ui.set_click_through(cfg.click_through);
        ui.set_hover_dodge(cfg.hover_dodge);
        ui.set_word_mode(cfg.render_mode == "yrc");
        ui.set_show_translation(cfg.show_translation);
        ui.set_align_mode(cfg.align.as_str().into());
        ui.set_font_size(cfg.font_size as i32);
        ui.set_offset_ms(cfg.offset_ms);
        ui.set_alpha((cfg.opacity * 100.0).round() as i32);
        ui.set_w(view.size[0]);
        ui.set_h(view.size[1]);
        ui.set_full(cfg.width_mode == "full");

        let [lr, lg, lb] = cfg.lit_color_rgb.unwrap_or(DEFAULT_LIT_RGB);
        let [dr, dg, db] = cfg.dim_color_rgb.unwrap_or(DEFAULT_DIM_RGB);
        ui.set_lit_custom(cfg.lit_color_rgb.is_some());
        ui.set_dim_custom(cfg.dim_color_rgb.is_some());
        ui.set_lit_color(slint::Color::from_rgb_u8(lr, lg, lb));
        ui.set_dim_color(slint::Color::from_rgb_u8(dr, dg, db));
        ui.set_lit_hex(format!("#{lr:02X}{lg:02X}{lb:02X}").into());
        ui.set_dim_hex(format!("#{dr:02X}{dg:02X}{db:02X}").into());
        ui.set_color_invalid(false);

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
        ui.on_set_color(move |slot_id, text| {
            if let Some([r, g, b]) = parse_color_code(text.as_str()) {
                let packed = ((r as i32) << 16) | ((g as i32) << 8) | (b as i32);
                let hex = format!("#{r:02X}{g:02X}{b:02X}");
                if let Some(panel) = weak_color.upgrade() {
                    if slot_id == 2 {
                        panel.set_dim_custom(true);
                        panel.set_dim_color(slint::Color::from_rgb_u8(r, g, b));
                        panel.set_dim_hex(hex.into());
                    } else {
                        panel.set_lit_custom(true);
                        panel.set_lit_color(slint::Color::from_rgb_u8(r, g, b));
                        panel.set_lit_hex(hex.into());
                    }
                    panel.set_color_invalid(false);
                }
                let key = if slot_id == 2 {
                    "dim_color"
                } else {
                    "lit_color"
                };
                let _ = tx.send((key.into(), packed));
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
                eprintln!("无法显示桌面歌词工具栏: {e}");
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

/// 首次显示后复核 Win32 样式，防止 Winit 异步建窗或延迟重置样式导致任务栏图标残留。
fn schedule_style_verify(panel: &LyricsTools) {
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

/// 剥离 Winit 残留标题栏/边框并强制标记为工具窗口（不占任务栏），圆角透明完全由 Slint 自身绘制。
fn apply_window_style(panel: &LyricsTools) {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::Graphics::Dwm::{
        DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DWMWA_TRANSITIONS_FORCEDISABLED,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GWL_STYLE, GetWindowLongPtrW, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetWindowLongPtrW,
        SetWindowPos, ShowWindow, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };
    let provider = panel.window().window_handle();
    let Ok(handle) = provider.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return;
    };
    let hwnd = HWND(raw.hwnd.get() as _);
    let dark = i32::from(panel.global::<Theme>().get_dark_mode());
    let disabled = 1i32;
    let no_backdrop = DWMSBT_NONE;
    let corner = DWMWCP_DONOTROUND;
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let next_style = (style & !FRAME_MASK) | WS_POPUP.0;
        let style_changed = next_style != style;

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

fn toolbar(p: &LyricsPlacement, open: bool) -> RECT {
    let px = |x| to_pixels(x, p.dpi);
    let area = p.work;
    let max_w = (area.right - area.left).max(1);
    let (w, h) = if open {
        (px(PANEL_WIDTH).min(max_w), px(PANEL_HEIGHT))
    } else {
        (px(COMPACT_WIDTH), px(COMPACT_HEIGHT))
    };
    let r = p.bounds;
    let gap = px(if open { 14.0 } else { 8.0 });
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

#[derive(Default)]
pub struct Editor {
    since: Option<Instant>,
    leave: Option<Instant>,
    panel_leave: Option<Instant>,
    interacting: bool,
    mouse_down: bool,
    calibrate_requested: bool,
    view: Option<View>,
    channel: Option<(mpsc::Sender<Action>, mpsc::Receiver<Action>)>,
    pub open: bool,
}

impl Drop for Editor {
    fn drop(&mut self) {
        self.hide();
    }
}

impl Editor {
    pub fn visible(&self) -> bool {
        self.view.is_some()
    }

    pub fn take_calibrate_request(&mut self) -> bool {
        std::mem::take(&mut self.calibrate_requested)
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
        placement: &LyricsPlacement,
        hwnd: Option<HWND>,
        config: &DesktopLyrics,
        light: bool,
        allow_hover: bool,
        dragging: bool,
    ) -> Option<DesktopLyrics> {
        use windows::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON,
        };
        let mut change: Option<DesktopLyrics> = None;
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
                    "calibrate" => {
                        let next = change.get_or_insert_with(|| config.clone());
                        next.offset_ms = 0;
                        self.calibrate_requested = true;
                    }
                    "close" => {
                        self.hide();
                        return change;
                    }
                    _ => apply_action(
                        change.get_or_insert_with(|| config.clone()),
                        placement,
                        &key,
                        n,
                    ),
                }
            }
        }

        if !allow_hover {
            self.hide();
            return change;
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

        let inside = |r: RECT, pad: i32| {
            pt.x >= r.left - pad
                && pt.x < r.right + pad
                && pt.y >= r.top - pad
                && pt.y < r.bottom + pad
        };
        let now = Instant::now();
        let floating = config.is_floating_layer();
        let mut fading = false;

        if self.open && !opened_now {
            let over_panel = self
                .view
                .as_ref()
                .is_some_and(|view| inside(view.bounds, 0));
            let over_panel_pad = self.view.as_ref().is_some_and(|view| {
                inside(view.bounds, to_pixels(PANEL_LEAVE_PAD_DIP, placement.dpi))
            });
            let over_lyrics = inside(placement.bounds, 0) && (floating || desktop_at(pt, hwnd));
            let over_lyrics_unlocked = config.can_edit_layout() && inside(placement.bounds, 0);

            if just_pressed
                && !over_panel
                && !self.interacting
                && !dragging
                && !over_lyrics_unlocked
            {
                if over_lyrics {
                    self.open = false;
                    self.panel_leave = None;
                } else {
                    self.hide();
                    return change;
                }
            } else if over_panel_pad || self.interacting || dragging {
                self.panel_leave = None;
            } else {
                let elapsed = self.panel_leave.get_or_insert(now).elapsed().as_millis();
                if elapsed >= AUTO_COLLAPSE_MS {
                    if over_lyrics {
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
                .is_some_and(|view| inside(view.bounds, to_pixels(5.0, placement.dpi)));
            if !dragging
                && (over || (inside(placement.bounds, 0) && (floating || desktop_at(pt, hwnd))))
            {
                self.leave = None;
                let delay = if config.can_edit_layout() { 150 } else { 600 };
                if self.since.get_or_insert(now).elapsed().as_millis() < delay && !self.visible() {
                    return change;
                }
            } else {
                self.since = None;
                if !self.visible()
                    || dragging
                    || self.leave.get_or_insert(now).elapsed().as_millis() > 250
                {
                    self.hide();
                    return change;
                }
            }
        }

        let (w, h) = rect_size(placement.bounds);
        let size = [w, h].map(|n| (n as f32 * 96.0 / placement.dpi.max(1) as f32).round() as i32);
        let bounds = toolbar(placement, self.open);
        let next_cfg = change.as_ref().unwrap_or(config);
        if self.view.as_ref().is_none_or(|last| {
            last.bounds != bounds
                || last.open != self.open
                || last.fading != fading
                || last.light != light
                || last.size != size
                || &last.config != next_cfg
        }) {
            let view = View {
                bounds,
                open: self.open,
                fading,
                light,
                size,
                config: next_cfg.clone(),
            };
            let (tx, _) = self.channel.get_or_insert_with(mpsc::channel);
            publish(Some((view.clone(), tx.clone())));
            self.view = Some(view);
        }
        change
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

fn apply_action(cfg: &mut DesktopLyrics, p: &LyricsPlacement, key: &str, n: i32) {
    let scale = 96.0 / p.dpi.max(1) as f32;
    let (w, h) = rect_size(p.bounds);
    let (aw, ah) = rect_size(p.work);
    let unlocked = cfg.can_edit_layout();
    let free = |cfg: &mut DesktopLyrics| {
        let layout = p.to_dip_layout();
        cfg.position = Some(layout.position);
        cfg.size = Some(layout.size);
        cfg.anchor = "floating".into();
        cfg.width_mode = "standard".into();
    };
    match key {
        "style" => {
            if let Some(s) = DesktopLyrics::STYLES.get(n as usize) {
                cfg.style = (*s).into();
            }
        }
        "lock" | "unlock" => {
            if unlocked {
                cfg.drag_unlocked = false;
            } else {
                free(cfg);
                cfg.drag_unlocked = true;
            }
        }
        "layer" => {
            if cfg.is_floating_layer() {
                cfg.layer = "background".into();
                cfg.hover_dodge = false;
            } else {
                cfg.layer = "floating".into();
            }
        }
        "click_through" => cfg.click_through = !cfg.click_through,
        "hover_dodge" => {
            if cfg.is_floating_layer() {
                cfg.hover_dodge = !cfg.hover_dodge;
            }
        }
        "render_mode" => {
            cfg.render_mode = if cfg.render_mode == "yrc" {
                "lrc".into()
            } else {
                "yrc".into()
            };
        }
        "translation" => cfg.show_translation = !cfg.show_translation,
        "align" => {
            cfg.align = match cfg.align.as_str() {
                "left" => "center",
                "center" => "right",
                _ => "left",
            }
            .into();
        }
        "font" => {
            cfg.font_size = n.clamp(16, 38) as u32;
        }
        "offset_step" => {
            cfg.offset_ms = (cfg.offset_ms + n).clamp(-10_000, 10_000);
        }
        "lit_color" => {
            let r = ((n >> 16) & 0xff) as u8;
            let g = ((n >> 8) & 0xff) as u8;
            let b = (n & 0xff) as u8;
            cfg.lit_color_rgb = Some([r, g, b]);
        }
        "dim_color" => {
            let r = ((n >> 16) & 0xff) as u8;
            let g = ((n >> 8) & 0xff) as u8;
            let b = (n & 0xff) as u8;
            cfg.dim_color_rgb = Some([r, g, b]);
        }
        "lit_red" | "lit_green" | "lit_blue" => {
            let idx = match key {
                "lit_red" => 0,
                "lit_green" => 1,
                _ => 2,
            };
            cfg.lit_color_rgb.get_or_insert(DEFAULT_LIT_RGB)[idx] = n.clamp(0, 255) as u8;
        }
        "dim_red" | "dim_green" | "dim_blue" => {
            let idx = match key {
                "dim_red" => 0,
                "dim_green" => 1,
                _ => 2,
            };
            cfg.dim_color_rgb.get_or_insert(DEFAULT_DIM_RGB)[idx] = n.clamp(0, 255) as u8;
        }
        "color_reset" => {
            if n == 2 {
                cfg.dim_color_rgb = None;
            } else {
                cfg.lit_color_rgb = None;
            }
        }
        "alpha" => {
            cfg.opacity = n.clamp(25, 100) as f32 / 100.0;
        }
        "width" | "height" => {
            let mut size = cfg.size.unwrap_or([w as f32 * scale, h as f32 * scale]);
            if key == "width" {
                size[0] = (n as f32).clamp(400.0, (aw as f32 * scale).max(400.0));
                cfg.width_mode = "standard".into();
            } else {
                size[1] = (n as f32).clamp(120.0, (ah as f32 * scale).max(120.0));
            }
            cfg.anchor = "floating".into();
            cfg.size = Some(size);
        }
        "full" => {
            if cfg.width_mode == "full" {
                cfg.width_mode = "standard".into();
                if let Some(size) = &mut cfg.size {
                    let full_dip = aw as f32 * scale;
                    if size[0] >= full_dip * 0.98 {
                        size[0] = super::placement::default_size_dip(&cfg.style, &cfg.layer)[0]
                            .min(full_dip);
                    }
                }
            } else {
                cfg.width_mode = "full".into();
            }
        }
        "center" => {
            cfg.anchor = "floating".into();
            cfg.position = Some([
                ((aw - w) / 2).max(0) as f32 * scale,
                ((ah - h) / 2).max(0) as f32 * scale,
            ]);
        }
        "bottom" => {
            cfg.anchor = "above_taskbar".into();
            cfg.position = None;
        }
        "reset" => cfg.reset_default_layout(),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::Visualizer;

    fn sample_placement(cfg: &DesktopLyrics) -> LyricsPlacement {
        let screen = RECT {
            left: -1920,
            top: -80,
            right: 0,
            bottom: 1000,
        };
        let work = RECT {
            bottom: 960,
            ..screen
        };
        LyricsPlacement::for_config(work, screen, 144, cfg, &Visualizer::default())
    }

    #[test]
    fn toolbar_stays_within_negative_monitor_bounds() {
        let mut cfg = DesktopLyrics {
            anchor: "floating".into(),
            ..Default::default()
        };
        for xy in [[0.0, 0.0], [4000.0, 4000.0]] {
            cfg.position = Some(xy);
            let p = sample_placement(&cfg);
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
    fn apply_action_updates_all_styles_colors_and_layout_controls() {
        let mut cfg = DesktopLyrics::default();
        let p = sample_placement(&cfg);
        for (i, expected) in DesktopLyrics::STYLES.iter().enumerate() {
            apply_action(&mut cfg, &p, "style", i as i32);
            assert_eq!(cfg.style, *expected);
        }
        apply_action(&mut cfg, &p, "lock", 0);
        assert!(cfg.can_edit_layout());
        apply_action(&mut cfg, &p, "full", 0);
        assert_eq!(cfg.width_mode, "full");
        apply_action(&mut cfg, &p, "full", 0);
        assert_eq!(cfg.width_mode, "standard");
        apply_action(&mut cfg, &p, "font", 28);
        assert_eq!(cfg.font_size, 28);
        apply_action(&mut cfg, &p, "offset_step", -500);
        assert_eq!(cfg.offset_ms, -500);
        apply_action(&mut cfg, &p, "offset_step", 1000);
        assert_eq!(cfg.offset_ms, 500);
        apply_action(&mut cfg, &p, "lit_color", 0xFF8800);
        assert_eq!(cfg.lit_color_rgb, Some([0xFF, 0x88, 0x00]));
        apply_action(&mut cfg, &p, "dim_green", 200);
        assert_eq!(cfg.dim_color_rgb, Some([DEFAULT_DIM_RGB[0], 200, DEFAULT_DIM_RGB[2]]));
        apply_action(&mut cfg, &p, "color_reset", 1);
        assert_eq!(cfg.lit_color_rgb, None);
        apply_action(&mut cfg, &p, "color_reset", 2);
        assert_eq!(cfg.dim_color_rgb, None);
        assert_eq!(parse_color_code("#1a2b3c"), Some([0x1a, 0x2b, 0x3c]));
        assert_eq!(parse_color_code("rgb(10, 20, 30)"), Some([10, 20, 30]));
        assert_eq!(parse_color_code("invalid"), None);
        apply_action(&mut cfg, &p, "alpha", 75);
        assert!((cfg.opacity - 0.75).abs() < 0.001);
        apply_action(&mut cfg, &p, "render_mode", 0);
        assert_eq!(cfg.render_mode, "lrc");
        apply_action(&mut cfg, &p, "translation", 0);
        assert!(!cfg.show_translation);
        apply_action(&mut cfg, &p, "layer", 0);
        assert!(!cfg.is_floating_layer());
        assert!(!cfg.hover_dodge);
        apply_action(&mut cfg, &p, "lock", 0);
        assert!(!cfg.can_edit_layout());
        assert!(cfg.validate().is_ok());
    }
}
