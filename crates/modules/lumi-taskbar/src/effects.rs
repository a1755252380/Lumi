use super::{TaskbarContext, TaskbarWindow, state_machine};
use lumi_core::config::Taskbar;
use std::{
    cell::RefCell,
    collections::HashMap,
    sync::mpsc,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{BOOL, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::Com::*,
        UI::{Accessibility::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Interface,
};

pub const OPEN_LUMI: u32 = WM_APP + 52;
pub const ACTION_OPEN_LUMI: usize = 0;
pub const ACTION_TOGGLE_ISLAND: usize = 1;
pub const ACTION_TOGGLE_DOCK: usize = 2;
pub const ACTION_TOGGLE_TASKBAR: usize = 3;
const OWNER: windows::core::PCWSTR = windows::core::w!("Lumi.Taskbar.Region.v1");

/// 宿主取得单实例锁后执行。窗口属性随 Explorer 窗口销毁，异常退出时只恢复曾由微光接管的矩形。
pub fn recover_layout() {
    for (bar, _) in state_machine::snapshot(false) {
        if bar.is_current() {
            recover_window(bar.hwnd);
        }
    }
}

fn recover_window(hwnd: HWND) {
    // SAFETY: 属性仅保存两种原始矩形标记，不将跨进程数值作为地址解引用。
    unsafe {
        let marker = GetPropW(hwnd, OWNER).0 as usize;
        let mut r = RECT::default();
        if !matches!(marker, 1 | 2) || GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let region = if marker == 2 {
            let rect = CreateRectRgn(0, 0, r.right - r.left, r.bottom - r.top);
            if rect.is_invalid() {
                return;
            }
            Some(Region(rect))
        } else {
            None
        };
        if SetWindowRgn(hwnd, region.as_ref().map_or(HRGN::default(), |r| r.0), true) != 0 {
            std::mem::forget(region);
            let _ = RemovePropW(hwnd, OWNER);
        }
    }
}
const EFFECT_TIMER: usize = 44;
const READY: u32 = WM_APP + 53;
enum Request {
    Scan,
    Click(u32, POINT, i16, Instant),
}
thread_local! {
    static INPUT:RefCell<Option<mpsc::SyncSender<Request>>>=const {RefCell::new(None)};
    static PRESS:std::cell::Cell<Option<(u32,POINT)>>=const {std::cell::Cell::new(None)};
}

/// 低级鼠标钩子只投递坐标，控件查询必须在工作线程处理。
pub fn pointer(message: u32, point: POINT, delta: i16) {
    INPUT.with(|slot| {
        if let Some(tx) = slot.borrow().as_ref() {
            match message {
                WM_LBUTTONDOWN | WM_MBUTTONDOWN => {
                    PRESS.set(Some((message, point)));
                    return;
                }
                WM_LBUTTONUP | WM_MBUTTONUP => {
                    let Some((down, start)) = PRESS.take() else {
                        return;
                    };
                    if down + 1 != message
                        || start.x.abs_diff(point.x) > 3
                        || start.y.abs_diff(point.y) > 3
                    {
                        return;
                    }
                }
                WM_MOUSEWHEEL => {}
                _ => return,
            }
            let _ = tx.try_send(Request::Click(message, point, delta, Instant::now()));
        }
    });
}

#[derive(Default, Debug)]
struct Content {
    occupied: Vec<RECT>,
    buttons: Vec<RECT>,
    tray: Option<RECT>,
    clock: Option<RECT>,
}
fn inside(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}
impl Content {
    fn blank(&self, p: POINT, rect: RECT) -> bool {
        inside(rect, p)
            && !self.buttons.is_empty()
            && !self.occupied.iter().any(|&r| inside(r, p))
            && self.tray.is_none_or(|r| !inside(r, p))
    }

    fn on_clock(&self, p: POINT, scale: f32) -> bool {
        if let Some(clock) = self.clock {
            return inside(clock, p);
        }
        if let Some(tray) = self.tray {
            let clock_w = (96. * scale).round() as i32;
            let fallback = RECT {
                left: (tray.right - clock_w).max(tray.left),
                top: tray.top,
                right: tray.right,
                bottom: tray.bottom,
            };
            return inside(fallback, p);
        }
        false
    }
}

// UIA 的 ElementFromPoint 可能对整条任务栏都返回根节点。仅在识别到完整控件树时允许手势。
fn content(ui: &IUIAutomation, hwnd: HWND) -> Option<Content> {
    let mut result = Content::default();
    let mut frame = false;
    // SAFETY: COM 对象只在创建它们的 MTA 工作线程使用。
    unsafe {
        let root = ui.ElementFromHandle(hwnd).ok()?;
        let nodes = root
            .FindAll(TreeScope_Descendants, &ui.CreateTrueCondition().ok()?)
            .ok()?;
        for i in 0..nodes.Length().ok()? {
            let node = nodes.GetElement(i).ok()?;
            let class = node.CurrentClassName().ok()?.to_string();
            let r = node.CurrentBoundingRectangle().ok()?;
            if r.right <= r.left || r.bottom <= r.top {
                continue;
            }
            match class.as_str() {
                "Taskbar.TaskbarFrameAutomationPeer" => {
                    frame = true;
                    continue;
                }
                "WorkerW"
                | "MSTaskListWClass"
                | "ReBarWindow32"
                | "MSTaskSwWClass"
                | "Windows.UI.Input.InputSite.WindowClass" => continue,
                "TrayNotifyWnd" => result.tray = Some(r),
                "TrayClockWClass" => {
                    result.clock = Some(r);
                    let t = result.tray.get_or_insert(r);
                    t.left = t.left.min(r.left);
                    t.right = t.right.max(r.right);
                }
                "ToggleButton" | "Taskbar.TaskListButtonAutomationPeer" => result.buttons.push(r),
                _ if class.starts_with("SystemTray.") => {
                    let t = result.tray.get_or_insert(r);
                    t.left = t.left.min(r.left);
                    t.right = t.right.max(r.right);
                    if class.contains("Clock") || class.contains("DateTime") {
                        result.clock = Some(r);
                    }
                }
                _ => {}
            }
            result.occupied.push(r);
        }
    }
    (frame && !result.buttons.is_empty()).then_some(result)
}

fn locate(p: POINT) -> Option<HWND> {
    // SAFETY: 只读命中窗口，并校验根窗口类别。
    let root = unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) };
    state_machine::is_taskbar_window(root).then_some(root)
}

fn execute_action(action: &str, host: HWND) {
    // SAFETY: 仅投递白名单宿主消息或标准快捷键，不执行任意命令或路径。
    unsafe {
        match action {
            "open_lumi" => {
                let _ = PostMessageW(host, OPEN_LUMI, WPARAM(ACTION_OPEN_LUMI), LPARAM(0));
            }
            "toggle_island" => {
                let _ = PostMessageW(host, OPEN_LUMI, WPARAM(ACTION_TOGGLE_ISLAND), LPARAM(0));
            }
            "toggle_dock" => {
                let _ = PostMessageW(host, OPEN_LUMI, WPARAM(ACTION_TOGGLE_DOCK), LPARAM(0));
            }
            "toggle_taskbar" => {
                let _ = PostMessageW(host, OPEN_LUMI, WPARAM(ACTION_TOGGLE_TASKBAR), LPARAM(0));
            }
            "show_desktop" => send_keys(&[VK_LWIN, VK_D]),
            "task_manager" => send_keys(&[VK_CONTROL, VK_SHIFT, VK_ESCAPE]),
            "mute" => send_keys(&[VK_VOLUME_MUTE]),
            "play_pause" => send_keys(&[VK_MEDIA_PLAY_PAUSE]),
            _ => {}
        }
    }
}

fn click(
    ui: &IUIAutomation,
    c: &Taskbar,
    host: HWND,
    request: (u32, POINT, i16, Instant),
    last: &mut Option<(HWND, POINT, Instant)>,
    alive: &std::sync::atomic::AtomicBool,
) {
    let (message, p, delta, at) = request;
    if !matches!(message, WM_MBUTTONUP if c.middle_open)
        && !(message == WM_LBUTTONUP && (c.double_desktop || c.clock_double_click))
        && !(message == WM_MOUSEWHEEL && (c.wheel_volume || c.wheel_brightness || c.wheel_desktop))
    {
        return;
    }
    let prior = last.take();
    let Some(hwnd) = locate(p) else { return };
    let mut rect = RECT::default();
    // SAFETY: UIA 查询完成后复核窗口，过期事件、切换配置和无法识别的区域均放弃。
    unsafe {
        if GetWindowRect(hwnd, &mut rect).is_err()
            || at.elapsed() > Duration::from_millis(450)
            || locate(p) != Some(hwnd)
            || !alive.load(std::sync::atomic::Ordering::Acquire)
        {
            return;
        }
        let Some(tree) = content(ui, hwnd) else {
            return;
        };
        let scale = lumi_core::display::monitor_info(MonitorFromWindow(
            hwnd,
            MONITOR_DEFAULTTONEAREST,
        ))
        .map_or(1., |m| m.dpi as f32 / 96.);
        let is_blank = tree.blank(p, rect);
        let is_clock = message == WM_LBUTTONUP && c.clock_double_click && tree.on_clock(p, scale);
        if !is_blank && !is_clock {
            return;
        }
        match message {
            WM_MBUTTONUP if is_blank => {
                execute_action(&c.middle_action, host);
            }
            WM_LBUTTONUP => {
                if prior.is_some_and(|(h, q, t)| {
                    h == hwnd
                        && at.duration_since(t).as_millis() <= GetDoubleClickTime() as u128
                        && (q.x - p.x).abs() <= GetSystemMetrics(SM_CXDOUBLECLK) / 2
                        && (q.y - p.y).abs() <= GetSystemMetrics(SM_CYDOUBLECLK) / 2
                }) {
                    if [VK_LWIN, VK_RWIN, VK_CONTROL, VK_SHIFT, VK_MENU]
                        .iter()
                        .all(|k| GetAsyncKeyState(k.0 as i32) >= 0)
                    {
                        if is_clock {
                            send_keys(&[VK_LWIN, VK_N]);
                        } else if is_blank && c.double_desktop {
                            execute_action(&c.double_action, host);
                        }
                    }
                } else {
                    *last = Some((hwnd, p, at));
                }
            }
            WM_MOUSEWHEEL if delta != 0 && is_blank => {
                let held = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
                if held(VK_MENU) || held(VK_LWIN) || held(VK_RWIN) {
                    return;
                }
                match (held(VK_CONTROL), held(VK_SHIFT)) {
                    (false, false) if c.wheel_volume => send_keys(&[if delta > 0 {
                        VK_VOLUME_UP
                    } else {
                        VK_VOLUME_DOWN
                    }]),
                    (true, false) if c.wheel_desktop => {
                        send_keys(&[VK_LWIN, if delta > 0 { VK_LEFT } else { VK_RIGHT }])
                    }
                    (false, true) if c.wheel_brightness => brightness(hwnd, delta > 0),
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

fn brightness(hwnd: HWND, up: bool) {
    use windows::Win32::Devices::Display::*;
    // SAFETY: DDC/CI 可能阻塞，始终在工作线程调用。镜像屏幕无法确定唯一设备时不修改亮度。
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL);
        let mut count = 0;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).is_err() || count != 1 {
            return;
        }
        let mut items = [PHYSICAL_MONITOR::default()];
        if GetPhysicalMonitorsFromHMONITOR(monitor, &mut items).is_err() {
            return;
        }
        let handle = items[0].hPhysicalMonitor;
        let (mut min, mut current, mut max) = (0, 0, 0);
        if GetMonitorBrightness(handle, &mut min, &mut current, &mut max) != 0 && max > min {
            let step = ((max - min) / 20).max(1);
            let value = if up {
                current.saturating_add(step)
            } else {
                current.saturating_sub(step)
            };
            if SetMonitorBrightness(handle, value.clamp(min, max)) == 0 {
                eprintln!("任务栏亮度调节失败");
            }
        }
        let _ = DestroyPhysicalMonitors(&items);
    }
}

fn send_keys(keys: &[VIRTUAL_KEY]) {
    let events: Vec<_> = keys
        .iter()
        .map(|k| (k, KEYBD_EVENT_FLAGS(0)))
        .chain(keys.iter().rev().map(|k| (k, KEYEVENTF_KEYUP)))
        .map(|(&key, flags)| input_event(key, flags))
        .collect();
    // SAFETY: 一次提交配对的按下与抬起，避免跨线程交错。
    unsafe {
        SendInput(&events, size_of::<INPUT>() as i32);
    }
}
fn input_event(key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

struct Bar {
    hwnd: usize,
    pid: u32,
    scene: TaskbarContext,
    rect: RECT,
    monitor_area: RECT,
    work_area: RECT,
    scale: f32,
    content: Option<Content>,
    overlap: bool,
    app_hide: bool,
}
fn scan(ui: &IUIAutomation, c: &Taskbar) -> Vec<Bar> {
    let mut bars = Vec::new();
    let hide_apps = if c.hide_mode == "app" {
        c.validated_hide_apps().unwrap_or_default()
    } else {
        Vec::new()
    };
    let fg = unsafe { GetForegroundWindow() };
    let fg_monitor = unsafe { MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) };
    let fg_app = if !hide_apps.is_empty() {
        state_machine::process_image(fg)
            .and_then(|path| path.rsplit('\\').next().map(str::to_lowercase))
    } else {
        None
    };
    for (bar, scene) in state_machine::snapshot(true) {
        let hwnd = bar.hwnd;
        let mut r = RECT::default();
        // SAFETY: 仅支持底部横向任务栏，避开系统自动隐藏移出屏幕时的过渡位置。
        unsafe {
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let Some(info) = lumi_core::display::monitor_info(monitor) else {
                continue;
            };
            if GetWindowRect(hwnd, &mut r).is_err()
                || r.bottom != info.area.bottom
                || r.right - r.left <= r.bottom - r.top
            {
                continue;
            }
            let mut bounds = RECT::default();
            let overlap = matches!(
                scene,
                TaskbarContext::Normal | TaskbarContext::Maximized | TaskbarContext::Fullscreen
            ) && fg != hwnd
                && fg != GetShellWindow()
                && GetWindowRect(fg, &mut bounds).is_ok()
                && bounds.left < r.right
                && bounds.right > r.left
                && bounds.bottom > r.top
                && bounds.top < r.bottom;
            let app_hide = !hide_apps.is_empty()
                && monitor == fg_monitor
                && scene != TaskbarContext::Desktop
                && fg_app
                    .as_deref()
                    .is_some_and(|name| hide_apps.iter().any(|item| item == name));
            let controls = if c.layout != "keep" || c.info_widget_enabled {
                content(ui, hwnd)
            } else {
                None
            };
            bars.push(Bar {
                hwnd: hwnd.0 as usize,
                pid: bar.pid(),
                scene,
                rect: r,
                monitor_area: info.area,
                work_area: info.work,
                scale: info.dpi as f32 / 96.,
                content: controls,
                overlap,
                app_hide,
            });
        }
    }
    bars
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Shape {
    pub spans: Vec<(i32, i32)>,
    pub top: i32,
    pub bottom: i32,
    pub radius: [i32; 4],
}
fn shape(bar: &Bar, c: &Taskbar, offset: i32) -> Option<Shape> {
    let r = bar.rect;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    let full = c.layout == "keep"
        || c.full_on_maximize
            && matches!(
                bar.scene,
                TaskbarContext::Maximized | TaskbarContext::Fullscreen
            );
    let px = |n: u32| (n as f32 * bar.scale).round() as i32;
    let mut out = Shape {
        spans: vec![(0, w)],
        top: 0,
        bottom: h,
        radius: [0; 4],
    };
    if !full && let Some(data) = &bar.content {
        let mut parts: Vec<_> = data
            .occupied
            .iter()
            .filter(|b| b.right > r.left && b.left < r.right)
            .map(|b| ((b.left - r.left).max(0), (b.right - r.left).min(w)))
            .collect();
        parts.sort_unstable();
        let pad = px(5 + if c.experimental_metrics { c.icon_spacing / 2 } else { 0 });
        let mut spans: Vec<(i32, i32)> = Vec::new();
        for (l, end) in parts {
            if let Some(tail) = spans.last_mut()
                && l <= tail.1 + pad * 2
            {
                tail.1 = tail.1.max(end);
            } else {
                spans.push((l, end));
            }
        }
        if !spans.is_empty() {
            let limit = match c.layout.as_str() {
                "whole" => 1,
                "two" => 2,
                "three" => 3,
                _ => usize::MAX,
            };
            while spans.len() > limit {
                let i = spans
                    .windows(2)
                    .enumerate()
                    .min_by_key(|(_, p)| p[1].0 - p[0].1)?
                    .0;
                let right = spans.remove(i + 1);
                spans[i].1 = right.1;
            }
            let inset = if c.floating { px(c.side_margin) } else { 0 };
            let right = if c.floating && c.separate_sides {
                px(c.right_margin)
            } else {
                inset
            };
            for pair in &mut spans {
                pair.0 = (pair.0 - pad).max(0);
                pair.1 = (pair.1 + pad).min(w);
            }
            // 左对齐时开始按钮和应用列表常常紧邻。仅在边界两侧都有空间时分开。
            if c.layout == "three" && spans.len() == 2 && data.buttons.len() >= 2 {
                let first = data.buttons.iter().min_by_key(|b| b.left)?;
                let cut = first.right - r.left;
                if cut - spans[0].0 >= px(36)
                    && spans[0].1 - cut >= px(36)
                    && !data
                        .buttons
                        .iter()
                        .any(|button| button.left < first.right && button.right > first.right)
                {
                    let end = spans[0].1;
                    spans[0].1 = cut - px(2);
                    spans.insert(1, (cut + px(2), end));
                }
            }
            // 左右留白受原生按钮边界约束，始终保留点击中心和托盘。
            if c.layout != "dynamic" {
                spans[0].0 = inset.min(spans[0].0);
                if let Some(last) = spans.last_mut() {
                    last.1 = (w - right).max(last.1);
                }
            }
            if c.floating {
                let left_limit = data
                    .buttons
                    .iter()
                    .map(|b| b.left - r.left + (b.right - b.left) / 4)
                    .min()
                    .unwrap_or(0);
                spans[0].0 = spans[0].0.max(inset.min(left_limit).min(spans[0].1 / 3));
                if let Some(last) = spans.last_mut() {
                    let right_limit = data
                        .occupied
                        .iter()
                        .map(|b| r.right - b.right + ((b.right - b.left) / 5).min(px(4)))
                        .min()
                        .unwrap_or(0);
                    last.1 = last.1.min(w - right.min(right_limit.max(0)));
                }
            }
            out.spans = spans;
            if c.floating {
                out.top = px(c.top_margin).min(h / 4);
                out.bottom = h - px(c.bottom_margin).min(h / 4);
            }
            let radii = if c.individual_corners {
                [c.radius_tl, c.radius_tr, c.radius_bl, c.radius_br]
            } else {
                [c.radius; 4]
            };
            out.radius = radii.map(|v| px(v).min((out.bottom - out.top) / 2));
        }
    }
    if offset == 0
        && out.radius == [0; 4]
        && out.spans == [(0, w)]
        && out.top == 0
        && out.bottom == h
    {
        return None;
    }
    out.top = (out.top + offset).min(h - 1);
    out.bottom = (out.bottom + offset).min(h);
    Some(out)
}

struct Region(HRGN);
impl Drop for Region {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0);
        }
    }
}
impl Region {
    fn make(shape: &Shape) -> Option<Self> {
        // SAFETY: 临时区域由 RAII 释放，成功交给系统后才转移所有权。
        unsafe {
            let region = Self(CreateRectRgn(0, 0, 0, 0));
            if region.0.is_invalid() {
                return None;
            }
            for &(l, r) in &shape.spans {
                let split = shape.radius.iter().any(|&v| v != shape.radius[0]);
                let d = shape.radius[0] * 2;
                if split {
                    let (x, y) = ((l + r) / 2, (shape.top + shape.bottom) / 2);
                    for (i, &radius) in shape.radius.iter().enumerate() {
                        let (a, b) = if i % 2 == 0 { (l, x) } else { (x, r) };
                        let (t, u) = if i < 2 {
                            (shape.top, y)
                        } else {
                            (y, shape.bottom)
                        };
                        if t == u || a == b {
                            continue;
                        }
                        let piece = Self(CreateRectRgn(a, t, b, u));
                        if piece.0.is_invalid() {
                            return None;
                        }
                        if radius > 0 {
                            let mask = Self(CreateRoundRectRgn(
                                l,
                                shape.top,
                                r + 1,
                                shape.bottom + 1,
                                2 * radius,
                                2 * radius,
                            ));
                            if mask.0.is_invalid()
                                || CombineRgn(piece.0, piece.0, mask.0, RGN_AND) == RGN_ERROR
                            {
                                return None;
                            }
                        }
                        if CombineRgn(region.0, region.0, piece.0, RGN_OR) == RGN_ERROR {
                            return None;
                        }
                    }
                    continue;
                }
                let piece = Self(if d == 0 {
                    CreateRectRgn(l, shape.top, r, shape.bottom)
                } else {
                    CreateRoundRectRgn(l, shape.top, r + 1, shape.bottom + 1, d, d)
                });
                if piece.0.is_invalid()
                    || CombineRgn(region.0, region.0, piece.0, RGN_OR) == RGN_ERROR
                {
                    return None;
                }
            }
            Some(region)
        }
    }
}

fn ease(motion: &str, t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    match motion {
        "gentle" => 1. - (1. - t).powi(2),
        "smooth" => t * t * (3. - 2. * t),
        "spring" => 1. - (1. - t).powi(2) * (t * 5.).cos().abs(),
        _ => t,
    }
}

fn lerp_i32(a: i32, b: i32, t: f32) -> i32 {
    (a as f32 + (b - a) as f32 * t).round() as i32
}

fn lerp_shape(from: &Shape, to: &Shape, t: f32) -> Shape {
    if from.spans.len() != to.spans.len() || t >= 1. {
        return to.clone();
    }
    if t <= 0. {
        return from.clone();
    }
    let spans = from
        .spans
        .iter()
        .zip(&to.spans)
        .map(|(&(l1, r1), &(l2, r2))| (lerp_i32(l1, l2, t), lerp_i32(r1, r2, t)))
        .collect();
    let radius = [
        lerp_i32(from.radius[0], to.radius[0], t).max(0),
        lerp_i32(from.radius[1], to.radius[1], t).max(0),
        lerp_i32(from.radius[2], to.radius[2], t).max(0),
        lerp_i32(from.radius[3], to.radius[3], t).max(0),
    ];
    Shape {
        spans,
        top: lerp_i32(from.top, to.top, t),
        bottom: lerp_i32(from.bottom, to.bottom, t),
        radius,
    }
}

fn set_workarea(rect: RECT) -> bool {
    let mut area = rect;
    // SAFETY: SPI_SETWORKAREA 仅恢复或扩展本屏底部任务栏区域，不触碰其他显示器。
    unsafe {
        SystemParametersInfoW(
            SPI_SETWORKAREA,
            0,
            Some((&raw mut area).cast()),
            SPIF_SENDCHANGE,
        )
        .is_ok()
    }
}

#[derive(Default)]
struct Surface {
    original: Option<Region>,
    applied: Option<Shape>,
    overlay: Option<super::chrome::ChromeOverlay>,
    info_widget: Option<super::info_widget::InfoWidgetOverlay>,
    shape_from: Option<Shape>,
    shape_target: Option<Shape>,
    shape_progress: f32,
    want_hidden: bool,
    since: Option<Instant>,
    progress: f32,
    tick: Option<Instant>,
    released_workarea: Option<RECT>,
}
impl Surface {
    fn restore_workarea(&mut self) {
        if let Some(original) = self.released_workarea.take() {
            let _ = set_workarea(original);
        }
    }

    fn update(
        &mut self,
        bar: &Bar,
        c: &Taskbar,
        p: POINT,
        animate: bool,
        info_text: Option<&str>,
        light: bool,
    ) -> bool {
        let r = bar.rect;
        let h = r.bottom - r.top;
        let now = Instant::now();
        let allow_anim = animate
            && c.motion != "off"
            && bar.scene != TaskbarContext::Fullscreen;
        let inside_bar = inside(r, p)
            && (self.progress < 1.
                || p.y >= r.bottom - (c.wake_edge as f32 * bar.scale).round() as i32);
        let hide = !inside_bar
            && bar.scene != TaskbarContext::StartSearch
            && match c.hide_mode.as_str() {
                "auto" => true,
                "maximized" => bar.scene == TaskbarContext::Maximized,
                "fullscreen" => bar.scene == TaskbarContext::Fullscreen,
                "overlap" => bar.overlap,
                "app" => bar.app_hide,
                _ => false,
            };
        if hide != self.want_hidden || self.since.is_none() {
            self.want_hidden = hide;
            self.since = Some(now);
        }
        let elapsed = self
            .tick
            .replace(now)
            .map_or(0., |t| now.duration_since(t).as_secs_f32());
        let delay = if hide { c.hide_delay } else { c.show_delay };
        if self
            .since
            .is_some_and(|t| t.elapsed().as_millis() >= delay as u128)
            || bar.scene == TaskbarContext::StartSearch
        {
            let duration_ms = if hide {
                c.hide_duration_ms
            } else {
                c.show_duration_ms
            };
            let duration = if duration_ms == 0 {
                match c.motion.as_str() {
                    "gentle" => 0.18,
                    "smooth" => 0.26,
                    "spring" => 0.35,
                    _ => 0.,
                }
            } else {
                duration_ms as f32 / 1000.
            };
            let step = if allow_anim && duration > 0. {
                elapsed / duration
            } else {
                1.
            };
            self.progress = (self.progress + if hide { step } else { -step }).clamp(0., 1.);
        }
        let motion = ease(&c.motion, self.progress);
        let target = shape(bar, c, ((h - 1) as f32 * motion).round() as i32);
        let next = if allow_anim && self.progress == 0. {
            if target != self.shape_target {
                self.shape_from = self.applied.clone();
                self.shape_target = target.clone();
                self.shape_progress = if self.shape_from.is_some() && target.is_some() {
                    0.
                } else {
                    1.
                };
            }
            if self.shape_progress < 1. {
                let dur = (c.show_duration_ms.max(120) as f32) / 1000.;
                self.shape_progress = (self.shape_progress + elapsed / dur).clamp(0., 1.);
                match (&self.shape_from, &self.shape_target) {
                    (Some(from), Some(to)) if from.spans.len() == to.spans.len() => {
                        Some(lerp_shape(from, to, ease(&c.motion, self.shape_progress)))
                    }
                    _ => {
                        self.shape_progress = 1.;
                        target
                    }
                }
            } else {
                target
            }
        } else {
            self.shape_target = target.clone();
            self.shape_progress = 1.;
            target
        };
        if next != self.applied {
            self.set(HWND(bar.hwnd as *mut _), next);
        }
        // 同步边框、阴影、渐变、分段材质以及 Win11 TAP 下的圆角分段底板（完全按需创建）。
        let policy = state_machine::Policy::new_for_theme(c, false, light);
        let active_mode = if c.hover_mode != "inherit" && inside(r, p) {
            c.hover_mode.as_str().into()
        } else {
            policy.resolve(bar.scene)
        };
        let shaped_backdrop = c.use_win11_tap
            && policy.is_shaped(bar.scene)
            && active_mode != super::TaskbarMode::Normal;
        let chrome_needed =
            (super::chrome::ChromeOverlay::needed(c) || shaped_backdrop) && self.progress < 1.;
        if chrome_needed {
            let full_shape = Shape {
                spans: vec![(0, r.right - r.left)],
                top: 0,
                bottom: h,
                radius: [0; 4],
            };
            let visual_shape = self.applied.as_ref().unwrap_or(&full_shape);
            if self.overlay.is_none() {
                self.overlay = super::chrome::ChromeOverlay::new();
            }
            if let Some(overlay) = &mut self.overlay {
                overlay.sync(
                    HWND(bar.hwnd as *mut _),
                    r,
                    Some(visual_shape),
                    c,
                    bar.scale,
                    active_mode,
                    shaped_backdrop,
                    light,
                );
            }
        } else if self.overlay.is_some() {
            self.overlay = None;
        }
        // 按需同步任务栏轻量信息组件（空间不足或全屏/隐藏时自动隐去，不遮挡原生图标）。
        if c.info_widget_enabled
            && self.progress < 0.05
            && bar.scene != TaskbarContext::Fullscreen
            && let (Some(text), Some(tree)) = (info_text, bar.content.as_ref())
        {
            if self.info_widget.is_none() {
                self.info_widget = super::info_widget::InfoWidgetOverlay::new();
            }
            if let Some(widget) = &mut self.info_widget {
                widget.sync(r, &tree.occupied, tree.tray, c, text, (bar.scale, light));
            }
        } else if let Some(widget) = &mut self.info_widget {
            widget.hide();
        }
        // 隐藏完成后按需释放本屏底部工作区，显示或关闭时立即还原。
        if c.release_workarea && self.progress >= 1. {
            if self.released_workarea.is_none() && bar.work_area.bottom == bar.rect.top {
                let mut expanded = bar.work_area;
                expanded.bottom = bar.monitor_area.bottom;
                if set_workarea(expanded) {
                    self.released_workarea = Some(bar.work_area);
                }
            }
        } else if self.released_workarea.is_some() {
            self.restore_workarea();
        }
        (self.progress > 0. && self.progress < 1.) || self.shape_progress < 1.
    }

    fn set(&mut self, hwnd: HWND, next: Option<Shape>) {
        // SAFETY: 不覆盖其他工具已有的窗口区域；还原前复核本次写入的区域。
        unsafe {
            let current = Region(CreateRectRgn(0, 0, 0, 0));
            if current.0.is_invalid() {
                return;
            }
            let kind = GetWindowRgn(hwnd, current.0);
            if self.applied.is_none() {
                // Explorer 可能已为整个矩形设置区域，保存原始副本，非矩形或部分裁剪不接管。
                self.original = None;
                if kind != RGN_ERROR {
                    let mut bounds = RECT::default();
                    let mut rect = RECT::default();
                    if GetRgnBox(current.0, &mut bounds) != SIMPLEREGION
                        || GetWindowRect(hwnd, &mut rect).is_err()
                        || bounds.left != 0
                        || bounds.top != 0
                        || bounds.right != rect.right - rect.left
                        || bounds.bottom != rect.bottom - rect.top
                    {
                        return;
                    }
                    self.original = Some(current);
                }
            } else if let Some(previous) = self.applied.as_ref().and_then(Region::make) {
                if kind == RGN_ERROR || !EqualRgn(current.0, previous.0).as_bool() {
                    self.applied = None;
                    self.original = None;
                    let _ = RemovePropW(hwnd, OWNER);
                    return;
                }
            } else {
                return;
            }
            if let Some(s) = next.as_ref() {
                let Some(region) = Region::make(s) else {
                    return;
                };
                if self.applied.is_none() {
                    let marker = 1 + usize::from(self.original.is_some());
                    if SetPropW(
                        hwnd,
                        OWNER,
                        windows::Win32::Foundation::HANDLE(marker as *mut _),
                    )
                    .is_err()
                    {
                        return;
                    }
                }
                if SetWindowRgn(hwnd, region.0, true) == 0 {
                    if self.applied.is_none() {
                        let _ = RemovePropW(hwnd, OWNER);
                    }
                    return;
                }
                std::mem::forget(region);
            } else {
                let original = self.original.as_ref().map_or(HRGN::default(), |r| r.0);
                if SetWindowRgn(hwnd, original, true) == 0 {
                    return;
                }
                if let Some(region) = self.original.take() {
                    std::mem::forget(region);
                }
                let _ = RemovePropW(hwnd, OWNER);
            }
            self.applied = next;
        }
    }
    fn restore(&mut self, window: TaskbarWindow) {
        self.overlay = None;
        self.info_widget = None;
        self.restore_workarea();
        if self.applied.is_some() && window.is_current() {
            self.set(window.hwnd, None);
        }
    }
}

#[derive(Default)]
struct HotCornerState {
    active: Option<(usize, bool, Instant)>,
    fired: bool,
}

impl HotCornerState {
    fn poll(&mut self, bars: &[Bar], c: &Taskbar, p: POINT, host: HWND) {
        if !c.hot_corners_enabled() {
            self.active = None;
            self.fired = false;
            return;
        }
        let mut hit = None;
        for b in bars {
            let pad = (6. * b.scale).round().max(4.) as i32;
            let bl = RECT {
                left: b.rect.left,
                top: b.rect.bottom - pad,
                right: b.rect.left + pad,
                bottom: b.rect.bottom,
            };
            let br = RECT {
                left: b.rect.right - pad,
                top: b.rect.bottom - pad,
                right: b.rect.right,
                bottom: b.rect.bottom,
            };
            if c.corner_bl_action != "none" && inside(bl, p) {
                hit = Some((b.hwnd, false, c.corner_bl_action.as_str()));
                break;
            }
            if c.corner_br_action != "none" && inside(br, p) {
                hit = Some((b.hwnd, true, c.corner_br_action.as_str()));
                break;
            }
        }
        match hit {
            Some((hwnd, right, action)) => {
                let same = self
                    .active
                    .is_some_and(|(h, r, _)| h == hwnd && r == right);
                if !same {
                    self.active = Some((hwnd, right, Instant::now()));
                    self.fired = false;
                } else if !self.fired
                    && self
                        .active
                        .is_some_and(|(_, _, t)| t.elapsed() >= Duration::from_millis(180))
                {
                    self.fired = true;
                    execute_action(action, host);
                }
            }
            None => {
                self.active = None;
                self.fired = false;
            }
        }
    }
}

pub(super) struct Effects {
    pub config: Taskbar,
    host: HWND,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<Vec<Bar>>,
    bars: Vec<Bar>,
    surfaces: HashMap<TaskbarWindow, Surface>,
    hot_corners: HotCornerState,
    shell_prefs: super::chrome::ShellPrefs,
    sampler: Option<super::info_widget::MetricsSampler>,
    light: bool,
    hovered_any: bool,
    last: Instant,
    pending: bool,
    animate: bool,
}

impl Effects {
    pub fn set_light(&mut self, light: bool) {
        self.light = light;
    }

    pub fn start(host: HWND, c: &Taskbar, light: bool) -> Option<Self> {
        let gestures = c.gestures_enabled();
        let geometry = c.layout != "keep" || !matches!(c.hide_mode.as_str(), "system" | "always");
        let hot_corners = c.hot_corners_enabled();
        let chrome_or_shell = c.chrome_or_shell_enabled();
        if !gestures && !geometry && !hot_corners && !chrome_or_shell {
            return None;
        }
        let mut shell_prefs = super::chrome::ShellPrefs::default();
        shell_prefs.apply(c);
        let (tx, requests) = mpsc::sync_channel(12);
        let (results, rx) = mpsc::channel();
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let active = alive.clone();
        let target = host.0 as usize;
        let cfg = c.clone();
        std::thread::Builder::new()
            .name("lumi-taskbar-ui-automation".into())
            .spawn(move || {
                // SAFETY: 工作线程独占 COM 公寓，先释放所有 UIA 对象再反初始化。
                unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return;
                    }
                    if let Ok(ui) = CoCreateInstance::<_, IUIAutomation>(
                        &CUIAutomation8,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ) {
                        if let Ok(opts) = ui.cast::<IUIAutomation2>() {
                            let _ = opts.SetConnectionTimeout(400);
                            let _ = opts.SetTransactionTimeout(400);
                        }
                        let mut last = None;
                        let hwnd = HWND(target as *mut _);
                        while let Ok(req) = requests.recv() {
                            if !active.load(std::sync::atomic::Ordering::Acquire) {
                                break;
                            }
                            match req {
                                Request::Scan => {
                                    if results.send(scan(&ui, &cfg)).is_err() {
                                        break;
                                    }
                                    let _ = PostMessageW(hwnd, READY, WPARAM(0), LPARAM(0));
                                }
                                Request::Click(m, p, d, t) => {
                                    click(&ui, &cfg, hwnd, (m, p, d, t), &mut last, &active)
                                }
                            }
                        }
                    }
                    CoUninitialize();
                }
            })
            .map_err(|e| eprintln!("任务栏增强线程启动失败：{e}"))
            .ok()?;
        let mut animate = BOOL(0);
        let mut pending = false;
        let need_timer = geometry
            || hot_corners
            || super::chrome::ChromeOverlay::needed(c)
            || c.hover_mode != "inherit"
            || c.info_widget_enabled;
        if need_timer {
            let fast_timer = !matches!(c.hide_mode.as_str(), "system" | "always")
                || hot_corners
                || c.hover_mode != "inherit"
                || (c.layout != "keep" && c.motion != "off");
            // SAFETY: 该定时器随增强实例清理，查询失败时禁用动效。
            unsafe {
                let _ = SystemParametersInfoW(
                    SPI_GETCLIENTAREAANIMATION,
                    0,
                    Some((&raw mut animate).cast()),
                    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                );
                if SetTimer(
                    host,
                    EFFECT_TIMER,
                    if fast_timer { 32 } else { 500 },
                    None,
                ) == 0
                {
                    return None;
                }
            }
            pending = tx.try_send(Request::Scan).is_ok();
        }
        if gestures {
            INPUT.with(|slot| slot.replace(Some(tx.clone())));
        }
        Some(Self {
            config: c.clone(),
            host,
            alive,
            tx,
            rx,
            bars: Vec::new(),
            surfaces: HashMap::new(),
            hot_corners: HotCornerState::default(),
            shell_prefs,
            sampler: c
                .info_widget_enabled
                .then(super::info_widget::MetricsSampler::default),
            light,
            hovered_any: false,
            last: Instant::now(),
            pending,
            animate: animate.as_bool(),
        })
    }
    pub fn handle(&mut self, message: &MSG) -> bool {
        if message.hwnd != self.host
            || !(message.message == READY
                || message.message == WM_TIMER && message.wParam.0 == EFFECT_TIMER)
        {
            return false;
        }
        if let Ok(bars) = self.rx.try_recv() {
            self.pending = false;
            self.bars = bars;
            self.surfaces.retain(|win, surface| {
                if self
                    .bars
                    .iter()
                    .any(|b| b.hwnd == win.hwnd.0 as usize && b.pid == win.pid())
                {
                    true
                } else {
                    surface.restore(*win);
                    false
                }
            });
        }
        if !self.pending && self.last.elapsed() >= Duration::from_millis(450) {
            self.pending = self.tx.try_send(Request::Scan).is_ok();
            self.last = Instant::now();
        }
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            return true;
        }
        self.hot_corners.poll(&self.bars, &self.config, p, self.host);
        if self.config.hover_mode != "inherit" {
            let hovered_now = self.bars.iter().any(|b| inside(b.rect, p));
            if hovered_now != self.hovered_any {
                self.hovered_any = hovered_now;
                let _ = unsafe { PostMessageW(self.host, super::SHELL_REFRESH, WPARAM(0), LPARAM(0)) };
            }
        }
        let info_text = if let Some(sampler) = &mut self.sampler {
            sampler.poll(
                Instant::now(),
                &self.config.info_widget_mode,
                self.config.info_widget_refresh_ms,
            );
            Some(sampler.text.as_str())
        } else {
            None
        };
        for b in &self.bars {
            let win = TaskbarWindow {
                hwnd: HWND(b.hwnd as *mut _),
                pid: b.pid,
            };
            if win.is_current() {
                let _ = self.surfaces.entry(win).or_default().update(
                    b,
                    &self.config,
                    p,
                    self.animate,
                    info_text,
                    self.light,
                );
            }
        }
        true
    }
}
impl Drop for Effects {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
        INPUT.with(|slot| slot.replace(None));
        PRESS.set(None);
        let _ = unsafe { KillTimer(self.host, EFFECT_TIMER) };
        self.shell_prefs.restore_all();
        for (win, surface) in &mut self.surfaces {
            surface.restore(*win);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_window_after_close_or_interruption() {
        // SAFETY: 只在测试线程自己的不可见窗口上执行区域写入。
        unsafe {
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WS_POPUP,
                0,
                0,
                800,
                48,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let original = Region(CreateRectRgn(0, 0, 800, 48));
            assert_ne!(SetWindowRgn(hwnd, CreateRectRgn(0, 0, 800, 48), false), 0);
            let read = Region(CreateRectRgn(0, 0, 0, 0));
            for interrupted in [false, true] {
                let mut surface = Surface::default();
                surface.set(
                    hwnd,
                    Some(Shape {
                        spans: vec![(20, 200), (450, 760)],
                        top: 0,
                        bottom: 40,
                        radius: [12; 4],
                    }),
                );
                assert!(surface.applied.is_some());
                assert_eq!(GetWindowRgn(hwnd, read.0), COMPLEXREGION);
                if interrupted {
                    drop(surface);
                    recover_window(hwnd);
                } else {
                    surface.set(hwnd, None);
                }
                assert_eq!(GetWindowRgn(hwnd, read.0), SIMPLEREGION);
                assert!(EqualRgn(original.0, read.0).as_bool());
                assert!(GetPropW(hwnd, OWNER).is_invalid());
            }
            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    #[ignore = "只读检查真实双屏控件树，不发送按键或修改任务栏"]
    fn live_blank_ranges() {
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let ui: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).unwrap();
            let c = Taskbar {
                layout: "three".into(),
                full_on_maximize: false,
                middle_open: true,
                ..Default::default()
            };
            let sink = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                windows::core::w!("STATIC"),
                windows::core::w!(""),
                WINDOW_STYLE::default(),
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                None,
                None,
                None,
            )
            .unwrap();
            let active = std::sync::atomic::AtomicBool::new(true);
            let bars = scan(&ui, &c);
            assert!(!bars.is_empty());
            for b in bars {
                let data = b.content.as_ref().unwrap();
                let y = (b.rect.top + b.rect.bottom) / 2;
                let blanks = (b.rect.left..b.rect.right)
                    .filter(|&x| data.blank(POINT { x, y }, b.rect))
                    .count();
                let mut msg = MSG::default();
                let test_click = |point: POINT| {
                    click(
                        &ui,
                        &c,
                        sink,
                        (WM_MBUTTONUP, point, 0, Instant::now()),
                        &mut None,
                        &active,
                    );
                };
                if let Some(point) = (b.rect.left..b.rect.right)
                    .map(|x| POINT { x, y })
                    .find(|&p| data.blank(p, b.rect) && locate(p) == Some(HWND(b.hwnd as *mut _)))
                {
                    test_click(point);
                    assert!(
                        PeekMessageW(&mut msg, sink, OPEN_LUMI, OPEN_LUMI, PM_REMOVE).as_bool()
                    );
                    eprintln!("blank middle click routed to isolated test window");
                }
                let first = data.buttons[0];
                test_click(POINT {
                    x: (first.left + first.right) / 2,
                    y,
                });
                assert!(!PeekMessageW(&mut msg, sink, OPEN_LUMI, OPEN_LUMI, PM_REMOVE).as_bool());
                let region = Region(CreateRectRgn(0, 0, 0, 0));
                let original = GetWindowRgn(HWND(b.hwnd as *mut _), region.0);
                let mut bounds = RECT::default();
                GetRgnBox(region.0, &mut bounds);
                eprintln!("original bounds={bounds:?}, rect={:?}", b.rect);
                eprintln!(
                    "blank={blanks} buttons={} original={original:?} shape={:?}",
                    data.buttons.len(),
                    shape(&b, &c, 0)
                );
                for r in &data.buttons {
                    assert!(!data.blank(
                        POINT {
                            x: (r.left + r.right) / 2,
                            y
                        },
                        b.rect
                    ));
                }
                if let Some(r) = data.tray {
                    assert!(!data.blank(
                        POINT {
                            x: (r.left + r.right) / 2,
                            y
                        },
                        b.rect
                    ));
                }
            }
            DestroyWindow(sink).unwrap();
            drop(ui);
            CoUninitialize();
        }
    }

    #[test]
    fn floating_is_independent_and_never_cuts_a_button_center() {
        let rect = |left, right| RECT {
            left,
            right,
            top: 0,
            bottom: 48,
        };
        let parts = vec![rect(0, 60), rect(400, 570), rect(900, 1000)];
        let mut bar = Bar {
            hwnd: 0,
            pid: 0,
            scene: TaskbarContext::Desktop,
            rect: rect(0, 1000),
            monitor_area: RECT {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 48,
            },
            work_area: RECT {
                left: 0,
                top: 0,
                right: 1000,
                bottom: 0,
            },
            scale: 1.,
            overlap: false,
            app_hide: false,
            content: Some(Content {
                occupied: parts.clone(),
                buttons: parts.clone(),
                tray: None,
                clock: None,
            }),
        };
        for layout in ["whole", "two", "three", "dynamic"] {
            let mut c = Taskbar {
                layout: layout.into(),
                ..Default::default()
            };
            let a = shape(&bar, &c, 0).unwrap();
            c.floating = true;
            let b = shape(&bar, &c, 0).unwrap();
            assert!(a.bottom > b.bottom);
            let region = Region::make(&b).unwrap();
            for r in &parts {
                assert!(unsafe { PtInRegion(region.0, (r.left + r.right) / 2, 24).as_bool() });
            }
            bar.scene = TaskbarContext::Maximized;
            assert!(shape(&bar, &c, 0).is_none());
            bar.scene = TaskbarContext::Desktop;
        }
    }

    #[test]
    fn shape_interpolation_and_clock_fallback_behave_safely() {
        let a = Shape {
            spans: vec![(0, 1000)],
            top: 0,
            bottom: 48,
            radius: [0; 4],
        };
        let b = Shape {
            spans: vec![(100, 900)],
            top: 4,
            bottom: 40,
            radius: [16, 16, 16, 16],
        };
        let mid = lerp_shape(&a, &b, 0.5);
        assert_eq!(mid.spans, vec![(50, 950)]);
        assert_eq!(mid.top, 2);
        assert_eq!(mid.bottom, 44);
        assert_eq!(mid.radius, [8, 8, 8, 8]);

        let tree = Content {
            occupied: vec![],
            buttons: vec![],
            tray: Some(RECT {
                left: 800,
                top: 0,
                right: 1000,
                bottom: 48,
            }),
            clock: None,
        };
        assert!(tree.on_clock(POINT { x: 960, y: 24 }, 1.0));
        assert!(!tree.on_clock(POINT { x: 820, y: 24 }, 1.0));
    }
}
