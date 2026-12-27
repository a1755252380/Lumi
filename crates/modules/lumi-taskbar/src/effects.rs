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
        Foundation::{HWND, LPARAM, POINT, RECT, WPARAM},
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

/// 宿主取得单实例锁后执行。窗口属性随 Explorer 窗口销毁，异常退出时恢复曾由微光接管的矩形、工作区与原生按钮注册表项。
pub fn recover_layout() {
    for (bar, _) in state_machine::snapshot(false) {
        if bar.is_current() {
            recover_window(bar.hwnd);
        }
    }
    super::chrome::recover_orphaned_state(set_workarea);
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
    Stop,
    Scan,
    Click(u32, POINT, i16, Instant),
    UpdateConfig(Box<Taskbar>),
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

fn hovered_bar(bars: impl IntoIterator<Item = (usize, RECT)>, p: POINT) -> Option<usize> {
    bars.into_iter()
        .find_map(|(hwnd, rect)| inside(rect, p).then_some(hwnd))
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
        let scale =
            lumi_core::display::monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))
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
    let need_smart = c.smart_scenes
        || matches!(
            c.hide_mode.as_str(),
            "maximized" | "fullscreen" | "overlap" | "app"
        );
    for (bar, scene) in state_machine::snapshot(need_smart) {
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
            let controls = if c.info_widget_enabled {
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
    pub width: i32,
    pub top: i32,
    pub bottom: i32,
}
fn shape(bar: &Bar, offset: i32) -> Option<Shape> {
    if offset <= 0 {
        return None;
    }
    let r = bar.rect;
    let w = r.right - r.left;
    let h = r.bottom - r.top;
    Some(Shape {
        width: w,
        top: offset.min(h - 1),
        bottom: h,
    })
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
            let region = Self(CreateRectRgn(0, shape.top, shape.width, shape.bottom));
            (!region.0.is_invalid()).then_some(region)
        }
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

pub(super) fn system_autohide_enabled() -> bool {
    use windows::Win32::UI::Shell::{ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA, SHAppBarMessage};
    let mut data = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        ..Default::default()
    };
    // SAFETY: ABM_GETSTATE 仅读取系统任务栏自动隐藏状态标志。
    let state = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) };
    (state & ABS_AUTOHIDE as usize) != 0
}

#[derive(Default)]
struct Surface {
    original: Option<Region>,
    applied: Option<Shape>,
    overlay: Option<super::chrome::ChromeOverlay>,
    info_widget: Option<super::info_widget::InfoWidgetOverlay>,
    want_hidden: bool,
    since: Option<Instant>,
    progress: f32,
    released_workarea: Option<(RECT, RECT)>,
}
impl Surface {
    fn restore_workarea(&mut self) {
        if let Some((monitor_area, original)) = self.released_workarea.take() {
            super::chrome::clear_workarea_entry(monitor_area);
            // 仅在显示器边界未变更且工作区仍被扩展至底边时恢复，避免覆盖新分辨率或系统自动隐藏设置。
            let still_matches = lumi_core::display::topology()
                .into_iter()
                .any(|d| d.area == monitor_area && d.work.bottom == monitor_area.bottom);
            if still_matches {
                let _ = set_workarea(original);
            }
        }
    }

    fn hide_overlays(&mut self) {
        if let Some(overlay) = &mut self.overlay {
            overlay.hide();
        }
        if let Some(widget) = &mut self.info_widget {
            widget.hide();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn update(
        &mut self,
        bar: &Bar,
        c: &Taskbar,
        p: POINT,
        info_text: Option<&str>,
        light: bool,
        game_mode_suspend: bool,
        sys_autohide: bool,
    ) -> bool {
        let r = bar.rect;
        let h = r.bottom - r.top;
        let now = Instant::now();
        let inside_bar = inside(r, p)
            && (self.progress < 1.
                || p.y >= r.bottom - (c.wake_edge as f32 * bar.scale).round() as i32);
        // 系统自身开启自动隐藏时让出区域裁剪与工作区释放，避免与 Explorer 动画抢夺。
        let hide = !sys_autohide
            && !inside_bar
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
        let delay = if hide { c.hide_delay } else { c.show_delay };
        if sys_autohide
            || self
                .since
                .is_some_and(|t| t.elapsed().as_millis() >= delay as u128)
            || bar.scene == TaskbarContext::StartSearch
        {
            // 已取消任务栏动画效果，达到延迟后直接切换显示/隐藏状态。
            self.progress = if hide { 1. } else { 0. };
        }
        let next = shape(bar, if self.progress >= 1. { h - 1 } else { 0 });
        if next != self.applied {
            self.set(HWND(bar.hwnd as *mut _), next);
        }
        // 与 Runtime 共用同一份逐屏策略（含应用/屏幕规则、悬停、游戏模式与降级），避免渐变层与 SWCA 脱节。
        let win = TaskbarWindow {
            hwnd: HWND(bar.hwnd as *mut _),
            pid: bar.pid,
        };
        let policy = state_machine::Policy::new_for_theme(c, game_mode_suspend, light);
        let active_mode = policy
            .modes(&[(win, bar.scene)])
            .into_iter()
            .next()
            .map_or(super::TaskbarMode::Normal, |(_, mode)| mode);
        let chrome_needed = super::chrome::ChromeOverlay::needed(c)
            && active_mode == super::TaskbarMode::Gradient
            && self.progress < 1.;
        if chrome_needed {
            let full_shape = Shape {
                width: r.right - r.left,
                top: 0,
                bottom: h,
            };
            let visual_shape = self.applied.as_ref().unwrap_or(&full_shape);
            if self.overlay.is_none() {
                self.overlay = super::chrome::ChromeOverlay::new();
            }
            if let Some(overlay) = &mut self.overlay {
                overlay.sync(HWND(bar.hwnd as *mut _), r, visual_shape, c, light);
            }
        } else if self.overlay.is_some() {
            self.overlay = None;
        }
        // 按需同步任务栏轻量信息组件（空间不足或全屏/隐藏时自动隐去，不遮挡原生图标）。
        if c.enabled
            && c.info_widget_enabled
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
        // 隐藏完成后按需释放本屏底部工作区，显示、开启系统自动隐藏或关闭时立即还原。
        if c.enabled && c.release_workarea && !sys_autohide && self.progress >= 1. {
            if self.released_workarea.is_none() && bar.work_area.bottom == bar.rect.top {
                let mut expanded = bar.work_area;
                expanded.bottom = bar.monitor_area.bottom;
                if set_workarea(expanded) {
                    super::chrome::persist_workarea_entry(bar.monitor_area, bar.work_area);
                    self.released_workarea = Some((bar.monitor_area, bar.work_area));
                }
            }
        } else if self.released_workarea.is_some() {
            self.restore_workarea();
        }
        self.progress > 0. && self.progress < 1.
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
                let same = self.active.is_some_and(|(h, r, _)| h == hwnd && r == right);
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

struct Worker {
    handle: Option<std::thread::JoinHandle<()>>,
    alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    tx: mpsc::SyncSender<Request>,
    rx: mpsc::Receiver<Vec<Bar>>,
}

impl Worker {
    fn start(host: HWND, c: &Taskbar) -> Option<Self> {
        let (tx, requests) = mpsc::sync_channel(12);
        let (results, rx) = mpsc::sync_channel(1);
        let alive = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let active = alive.clone();
        let target = host.0 as usize;
        let mut cfg = c.clone();
        let handle = std::thread::Builder::new()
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
                                Request::Stop => break,
                                Request::Scan => {
                                    let bars = scan(&ui, &cfg);
                                    if !active.load(std::sync::atomic::Ordering::Acquire)
                                        || results.send(bars).is_err()
                                    {
                                        break;
                                    }
                                    let _ = PostMessageW(hwnd, READY, WPARAM(0), LPARAM(0));
                                }
                                Request::Click(m, p, d, t) => {
                                    click(&ui, &cfg, hwnd, (m, p, d, t), &mut last, &active)
                                }
                                Request::UpdateConfig(next) => {
                                    cfg = *next;
                                }
                            }
                        }
                    }
                    CoUninitialize();
                }
            })
            .map_err(|e| eprintln!("任务栏增强线程启动失败：{e}"))
            .ok()?;
        Some(Self {
            handle: Some(handle),
            alive,
            tx,
            rx,
        })
    }
}

// UIA 可能仍在等待外部窗口。快速重载时共用一个回收线程，清空后立即退出。
// 限制等待中的句柄数，极端拥塞或线程创建失败时由系统在线程结束后回收资源。
fn retire_worker(handle: std::thread::JoinHandle<()>) {
    type Retired = std::collections::VecDeque<std::thread::JoinHandle<()>>;
    static WAITING: std::sync::Mutex<Option<Retired>> = std::sync::Mutex::new(None);
    let mut waiting = WAITING.lock().unwrap();
    if let Some(queue) = waiting.as_mut() {
        if queue.len() < 8 {
            queue.push_back(handle);
        }
        return;
    }
    *waiting = Some(Retired::new());
    let result = std::thread::Builder::new()
        .name("lumi-taskbar-join".into())
        .spawn(move || {
            let mut current = handle;
            loop {
                let _ = current.join();
                let mut waiting = WAITING.lock().unwrap();
                match waiting.as_mut().and_then(Retired::pop_front) {
                    Some(next) => current = next,
                    None => {
                        *waiting = None;
                        break;
                    }
                }
            }
        });
    if result.is_err() {
        *waiting = None;
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.alive
            .store(false, std::sync::atomic::Ordering::Release);
        // 钩子可能仍持有发送端。主动唤醒空闲线程，队列满时由 alive 终止下一次接收。
        let _ = self.tx.try_send(Request::Stop);
        if let Some(handle) = self.handle.take() {
            retire_worker(handle);
        }
    }
}

pub(super) struct Effects {
    pub config: Taskbar,
    host: HWND,
    worker: Option<Worker>,
    timer_ms: Option<u32>,
    bars: Vec<Bar>,
    surfaces: HashMap<TaskbarWindow, Surface>,
    hot_corners: HotCornerState,
    shell_prefs: super::chrome::ShellPrefs,
    sampler: Option<super::info_widget::MetricsSampler>,
    game_mode_suspend: bool,
    light: bool,
    hovered_bar: Option<usize>,
    last: Instant,
    pending: bool,
}

impl Effects {
    pub fn needed(c: &Taskbar) -> bool {
        c.enabled
            && (c.gestures_enabled()
                || !matches!(c.hide_mode.as_str(), "system" | "always")
                || c.hot_corners_enabled()
                || c.chrome_or_shell_enabled())
    }

    pub(super) fn desired_timer_ms(c: &Taskbar) -> Option<u32> {
        let geometry = !matches!(c.hide_mode.as_str(), "system" | "always");
        let hot_corners = c.hot_corners_enabled();
        let need_timer = geometry
            || hot_corners
            || super::chrome::ChromeOverlay::needed(c)
            || c.hover_mode != "inherit"
            || c.info_widget_enabled;
        if !need_timer {
            return None;
        }
        let fast = geometry || hot_corners || c.hover_mode != "inherit";
        Some(if fast { 32 } else { 500 })
    }

    fn scan_interval(&self) -> Duration {
        let fast_scan = !matches!(self.config.hide_mode.as_str(), "system" | "always")
            || super::chrome::ChromeOverlay::needed(&self.config)
            || self.config.hover_mode != "inherit";
        if fast_scan {
            Duration::from_millis(450)
        } else {
            Duration::from_millis(self.config.info_widget_refresh_ms.max(500) as u64)
        }
    }

    #[cfg(test)]
    pub(super) fn has_worker(&self) -> bool {
        self.worker.is_some()
    }

    #[cfg(test)]
    pub(super) fn has_timer(&self) -> bool {
        self.timer_ms.is_some()
    }

    pub fn start(host: HWND, c: &Taskbar, game_mode_suspend: bool, light: bool) -> Option<Self> {
        if !Self::needed(c) {
            return None;
        }
        let mut instance = Self {
            config: c.clone(),
            host,
            worker: None,
            timer_ms: None,
            bars: Vec::new(),
            surfaces: HashMap::new(),
            hot_corners: HotCornerState::default(),
            shell_prefs: super::chrome::ShellPrefs::default(),
            sampler: None,
            game_mode_suspend,
            light,
            hovered_bar: None,
            last: Instant::now(),
            pending: false,
        };
        instance.reconfigure(c, game_mode_suspend, light);
        Some(instance)
    }

    /// 增量更新增强配置，避免改动无关滑块或材质时销毁重建覆盖层、闪烁隐藏区域或重复广播注册表变更。
    pub fn reconfigure(&mut self, c: &Taskbar, game_mode_suspend: bool, light: bool) {
        self.config = c.clone();
        self.game_mode_suspend = game_mode_suspend;
        self.light = light;
        self.shell_prefs.apply(c);

        let gestures = c.gestures_enabled();
        let desired_timer = Self::desired_timer_ms(c);
        let need_worker = gestures || desired_timer.is_some();

        if need_worker {
            if let Some(worker) = &self.worker {
                let _ = worker
                    .tx
                    .try_send(Request::UpdateConfig(Box::new(c.clone())));
            } else {
                self.worker = Worker::start(self.host, c);
            }
        } else {
            self.worker = None;
            self.pending = false;
            self.bars.clear();
        }

        if gestures {
            let tx = self.worker.as_ref().map(|w| w.tx.clone());
            INPUT.with(|slot| slot.replace(tx));
        } else {
            INPUT.with(|slot| slot.replace(None));
            PRESS.set(None);
        }

        if self.timer_ms != desired_timer {
            if self.timer_ms.is_some() {
                let _ = unsafe { KillTimer(self.host, EFFECT_TIMER) };
            }
            self.timer_ms = desired_timer.filter(|&ms| {
                // SAFETY: 定时器绑定在宿主窗口，实例销毁或关闭时清理。
                unsafe { SetTimer(self.host, EFFECT_TIMER, ms, None) != 0 }
            });
        }

        if c.info_widget_enabled {
            if self.sampler.is_none() {
                self.sampler = Some(super::info_widget::MetricsSampler::default());
            }
        } else {
            self.sampler = None;
        }

        let no_hide = matches!(c.hide_mode.as_str(), "system" | "always");
        let chrome_needed = super::chrome::ChromeOverlay::needed(c);
        for (&win, surface) in &mut self.surfaces {
            if no_hide {
                surface.progress = 0.;
                surface.want_hidden = false;
                if surface.applied.is_some() && win.is_current() {
                    surface.set(win.hwnd, None);
                }
                surface.restore_workarea();
            } else if !c.release_workarea {
                surface.restore_workarea();
            }
            if !chrome_needed {
                surface.overlay = None;
            }
            if !c.info_widget_enabled {
                surface.info_widget = None;
            }
        }

        if desired_timer.is_some()
            && !self.pending
            && let Some(worker) = &self.worker
        {
            self.pending = worker.tx.try_send(Request::Scan).is_ok();
            self.last = Instant::now();
        }
    }

    pub fn handle(&mut self, message: &MSG) -> bool {
        if message.hwnd != self.host
            || !(message.message == READY
                || message.message == WM_TIMER && message.wParam.0 == EFFECT_TIMER)
        {
            return false;
        }
        if let Some(worker) = &self.worker
            && let Ok(bars) = worker.rx.try_recv()
        {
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
        if !self.pending
            && self.last.elapsed() >= self.scan_interval()
            && let Some(worker) = &self.worker
        {
            self.pending = worker.tx.try_send(Request::Scan).is_ok();
            self.last = Instant::now();
        }
        let mut p = POINT::default();
        if unsafe { GetCursorPos(&mut p) }.is_err() {
            return true;
        }
        self.hot_corners
            .poll(&self.bars, &self.config, p, self.host);
        if self.config.hover_mode != "inherit" {
            // 相邻屏幕底边对齐时，鼠标可直接跨栏，旧屏也需要退出悬停材质。
            let hovered_now = hovered_bar(self.bars.iter().map(|b| (b.hwnd, b.rect)), p);
            if hovered_now != self.hovered_bar {
                self.hovered_bar = hovered_now;
                let _ =
                    unsafe { PostMessageW(self.host, super::SHELL_REFRESH, WPARAM(0), LPARAM(0)) };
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
        let sys_autohide = system_autohide_enabled();
        for b in &self.bars {
            let win = TaskbarWindow {
                hwnd: HWND(b.hwnd as *mut _),
                pid: b.pid,
            };
            if win.is_current() {
                let surface = self.surfaces.entry(win).or_default();
                // 实时核对任务栏窗口矩形：系统自动隐藏将其滑出屏幕时即刻隐去浮层，不等下轮 UIA 扫描。
                let mut live_rect = RECT::default();
                if unsafe { GetWindowRect(win.hwnd, &mut live_rect) }.is_ok()
                    && live_rect.bottom > b.monitor_area.bottom
                {
                    surface.hide_overlays();
                    continue;
                }
                let _ = surface.update(
                    b,
                    &self.config,
                    p,
                    info_text,
                    self.light,
                    self.game_mode_suspend,
                    sys_autohide,
                );
            }
        }
        true
    }
}
impl Drop for Effects {
    fn drop(&mut self) {
        self.worker = None;
        INPUT.with(|slot| slot.replace(None));
        PRESS.set(None);
        if self.timer_ms.take().is_some() {
            let _ = unsafe { KillTimer(self.host, EFFECT_TIMER) };
        }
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
    fn shutdown_wakes_worker_while_hook_keeps_sender() {
        for _ in 0..100 {
            let worker = Worker::start(HWND::default(), &Taskbar::default()).unwrap();
            let hook = worker.tx.clone();
            let alive = std::sync::Arc::downgrade(&worker.alive);
            drop(worker);
            let deadline = Instant::now() + Duration::from_secs(3);
            while alive.upgrade().is_some() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(alive.upgrade().is_none());
            drop(hook);
        }
    }

    #[test]
    fn crossing_adjacent_taskbars_changes_hover_without_a_gap() {
        let left = RECT {
            left: -1920,
            top: 1032,
            right: 0,
            bottom: 1080,
        };
        let right = RECT {
            left: 0,
            right: 1920,
            ..left
        };
        let bars = [(1, left), (2, right)];
        let at = |x, y| hovered_bar(bars, POINT { x, y });
        assert_eq!(at(-1, 1040), Some(1));
        assert_eq!(at(0, 1040), Some(2));
        assert_eq!(at(0, 1031), None);
    }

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
                        width: 800,
                        top: 20,
                        bottom: 48,
                    }),
                );
                assert!(surface.applied.is_some());
                assert_eq!(GetWindowRgn(hwnd, read.0), SIMPLEREGION);
                assert!(!EqualRgn(original.0, read.0).as_bool());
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
                info_widget_enabled: true,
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
                    shape(&b, 0)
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
    fn clock_fallback_behaves_safely() {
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
