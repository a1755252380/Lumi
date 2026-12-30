use crate::{ChatState, CompanionChat, Theme, native};
use lumi_core::settings_ipc::{
    CHAT_DOCK, CHAT_DOCK_RELEASE, CHAT_FACE, ChatDockLayout, ChatFaceSync, HOST_CLASS,
};
use slint::{ComponentHandle, PhysicalPosition, PhysicalSize};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, DeleteObject, HRGN, SetWindowRgn};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const FRAME_MASK: u32 = WS_OVERLAPPEDWINDOW.0 | WS_POPUP.0;
thread_local! {
    static ISLAND_FRAME: Cell<bool> = const { Cell::new(false) };
    static CHAT: std::cell::RefCell<Option<std::rc::Weak<Morph>>> = const { std::cell::RefCell::new(None) };
}

// 只在聊天窗口所属线程接收布局与表情同步消息。异步回到 Slint 后再更新，避免重入窗口过程。
unsafe extern "system" fn receive(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    dock_id: usize,
    face_id: usize,
) -> LRESULT {
    // Winit 在焦点、DPI 和窗口状态切换时可能重新设置样式。岛内整块区域都是客户区，
    // 也要拦住系统的非客户区重绘，防止原生标题在透明缩略内容下方闪现。
    if ISLAND_FRAME.get() {
        match msg {
            WM_NCCALCSIZE | WM_NCPAINT => return LRESULT(0),
            WM_NCACTIVATE => return LRESULT(1),
            WM_STYLECHANGING if wp.0 as i32 == GWL_STYLE.0 && lp.0 != 0 => {
                // SAFETY: 该同步窗口消息的 STYLESTRUCT 在回调返回前由 Windows 保持可写。
                let style = unsafe { &mut *(lp.0 as *mut STYLESTRUCT) };
                style.styleNew = (style.styleNew & !FRAME_MASK) | WS_POPUP.0;
            }
            _ => {}
        }
    }
    // 聊天重新获得焦点时，避免 Windows 把聊天置于缩略内容上方。
    if msg == WM_ACTIVATE && wp.0 & 0xffff != 0 && face_id != 0 {
        slint::Timer::single_shot(Duration::ZERO, refresh_face);
    }
    if dock_id != 0 && msg as usize == dock_id {
        CHAT.with(|slot| {
            if let Some(weak) = slot.borrow().clone() {
                slint::Timer::single_shot(Duration::ZERO, move || {
                    if let Some(motion) = weak.upgrade() {
                        let pos =
                            PhysicalPosition::new(lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
                        motion.open(ChatDockLayout::unpack(wp.0), pos);
                    }
                });
            }
        });
        return LRESULT(0);
    }
    if face_id != 0 && msg as usize == face_id {
        if let Some(face) = ChatFaceSync::unpack(wp.0) {
            CHAT.with(|slot| {
                if let Some(weak) = slot.borrow().clone() {
                    slint::Timer::single_shot(Duration::ZERO, move || {
                        if let Some(motion) = weak.upgrade() {
                            motion.apply_face(face, lp.0);
                        }
                    });
                }
            });
        }
        return LRESULT(0);
    }
    // SAFETY: 原样转发系统提供的子类窗口消息。
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

/// 配置与历史加载在后台完成，晚到的结果不能覆盖宿主已经解析的壁纸主题。
pub(super) fn apply_profile_theme(ui: &CompanionChat, fallback_dark: bool) {
    let dark = CHAT.with(|slot| {
        slot.borrow()
            .as_ref()
            .and_then(|w| w.upgrade())
            .and_then(|motion| motion.host_dark.get())
            .unwrap_or(fallback_dark)
    });
    ui.global::<Theme>().set_dark_mode(dark);
}

/// 前台切换时仅请求宿主同步，不在收到回包时再次发送请求。
pub(super) fn refresh_face() {
    CHAT.with(|slot| {
        if let Some(motion) = slot.borrow().as_ref().and_then(|w| w.upgrade()) {
            motion.apply_face(motion.face.get(), 0);
            if motion.docked_host.get()
                && let Some(ui) = motion.ui.upgrade()
            {
                let light = !ui.global::<Theme>().get_dark_mode();
                unsafe {
                    let msg = RegisterWindowMessageW(CHAT_FACE);
                    if msg != 0 {
                        let _ = FindWindowW(HOST_CLASS, None).and_then(|host| {
                            PostMessageW(
                                host,
                                msg,
                                WPARAM(lumi_core::settings_ipc::CHAT_FACE_FOREGROUND),
                                LPARAM(light as isize),
                            )
                        });
                    }
                }
            }
        }
    });
}

/// 聊天窗口关闭或离开岛内态时停止动画并通知宿主恢复灵动岛。
pub(super) fn release_dock() {
    CHAT.with(|slot| {
        if let Some(motion) = slot.borrow().as_ref().and_then(|w| w.upgrade()) {
            motion.timer.stop();
            motion.notify_undock();
        }
    });
}

pub(super) fn bind(ui: &CompanionChat, attempts: u8) {
    let Some(hwnd) = native::hwnd(ui.window()) else {
        // 首轮调度可能早于窗口创建。只在初始化阶段短暂重试，关闭后弱引用失效。
        if attempts == 0 {
            ui.global::<ChatState>()
                .set_problem("聊天窗口尚未就绪，无法切换到岛内".into());
            return;
        }
        let weak = ui.as_weak();
        slint::Timer::single_shot(std::time::Duration::from_millis(32), move || {
            if let Some(ui) = weak.upgrade() {
                bind(&ui, attempts - 1);
            }
        });
        return;
    };
    native::apply_rounded_corners(ui.window());
    watch_display(hwnd);
    // SAFETY: 在窗口所属线程安装，不向系统借出 Rust 指针。
    let msg = unsafe { RegisterWindowMessageW(CHAT_DOCK) };
    let face_msg = unsafe { RegisterWindowMessageW(CHAT_FACE) };
    let motion = Rc::new(Morph::new(ui, hwnd, msg, face_msg));
    CHAT.with(|slot| slot.replace(Some(Rc::downgrade(&motion))));
    let installed = msg != 0
        && unsafe { SetWindowSubclass(hwnd, Some(receive), msg as usize, face_msg as usize) }
            .as_bool();
    if !installed {
        eprintln!("Lumi chat: cannot install dock handler");
    } else if face_msg != 0 {
        let _ = unsafe {
            FindWindowW(HOST_CLASS, None)
                .and_then(|host| PostMessageW(host, face_msg, WPARAM(0), LPARAM(0)))
        };
    }
    let weak = ui.as_weak();
    let pop = motion.clone();
    ui.on_dock_chat(move |dock| {
        let Some(ui) = weak.upgrade() else { return };
        if dock {
            if !installed
                || unsafe {
                    FindWindowW(HOST_CLASS, None)
                        .and_then(|host| PostMessageW(host, msg, WPARAM(0), LPARAM(0)))
                }
                .is_err()
            {
                ui.global::<ChatState>()
                    .set_problem("无法连接灵动岛，请确认 Lumi 正在运行".into());
            }
        } else {
            pop.animate(End::Pop);
        }
    });
    let fold = motion.clone();
    ui.on_fold_chat(move || fold.animate(End::Fold));
    if std::env::args().any(|arg| arg == "--chat-island") {
        if installed && unsafe { FindWindowW(HOST_CLASS, None) }.is_ok() {
            // 等待宿主的实际锚点，旧版本宿主没有回应时恢复独立窗。
            unsafe {
                let _ = ShowWindow(hwnd, SW_HIDE);
            }
            let weak = Rc::downgrade(&motion);
            motion.timer.start(
                slint::TimerMode::SingleShot,
                Duration::from_millis(900),
                move || {
                    if let Some(m) = weak.upgrade() {
                        m.show();
                    }
                },
            );
        }
        ui.invoke_dock_chat(true);
    }
}

// 显示拓扑变化后，系统可能留下已断开副屏的旧坐标。只移动越界窗口，绝不抢焦点。
fn fit_position(
    pos: PhysicalPosition,
    size: PhysicalSize,
    area: windows::Win32::Foundation::RECT,
) -> PhysicalPosition {
    PhysicalPosition::new(
        pos.x
            .clamp(area.left, area.left.max(area.right - size.width as i32)),
        pos.y
            .clamp(area.top, area.top.max(area.bottom - size.height as i32)),
    )
}
pub(super) fn watch_settings(ui: &crate::SettingsCenter, attempts: u8) {
    // 首次 show 时 Winit 仍可能没有创建 HWND，与独立轻语共用同样的短期重试策略。
    if let Some(hwnd) = native::hwnd(ui.window()) {
        watch_display(hwnd);
    } else if attempts > 0 {
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_millis(32), move || {
            if let Some(ui) = weak.upgrade() {
                watch_settings(&ui, attempts - 1);
            }
        });
    }
}
fn watch_display(hwnd: HWND) {
    // SAFETY: 仅在窗口所属 UI 线程安装，无外借数据。系统销毁窗口时清除子类。
    unsafe {
        let _ = SetWindowSubclass(hwnd, Some(display_message), 1, 0);
    }
}
unsafe extern "system" fn display_message(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    // SAFETY: 先让 Winit 处理 DPI 建议尺寸，之后读取实际物理像素。岛内动画由宿主定位。
    unsafe {
        let result = DefSubclassProc(hwnd, msg, wp, lp);
        if matches!(msg, WM_DISPLAYCHANGE | WM_DPICHANGED)
            && !ISLAND_FRAME.get()
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
            && !IsZoomed(hwnd).as_bool()
        {
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            let mut rect = windows::Win32::Foundation::RECT::default();
            if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info)
                .as_bool()
                && GetWindowRect(hwnd, &mut rect).is_ok()
            {
                let pos = PhysicalPosition::new(rect.left, rect.top);
                let size = PhysicalSize::new(
                    (rect.right - rect.left) as u32,
                    (rect.bottom - rect.top) as u32,
                );
                let target = fit_position(pos, size, info.rcWork);
                if target != pos {
                    let _ = SetWindowPos(
                        hwnd,
                        HWND::default(),
                        target.x,
                        target.y,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                    );
                }
            }
        }
        result
    }
}
#[cfg(test)]
#[test]
fn left_display_and_dpi_bounds() {
    let area = windows::Win32::Foundation::RECT {
        left: -1920,
        top: 9,
        right: 0,
        bottom: 1049,
    };
    let size = slint::LogicalSize::new(426., 636.).to_physical(1.5);
    assert_eq!(
        fit_position(PhysicalPosition::new(-50, 300), size, area),
        PhysicalPosition::new(-639, 95)
    );
    assert_eq!(
        fit_position(PhysicalPosition::new(-3000, -500), size, area),
        PhysicalPosition::new(-1920, 9)
    );
    assert_eq!(
        fit_position(PhysicalPosition::new(-900, 50), size, area),
        PhysicalPosition::new(-900, 50)
    );
}
fn pop_out(ui: &CompanionChat, hwnd: HWND) {
    ui.set_docked(false);
    native::set_topmost(ui.window(), ui.global::<ChatState>().get_pinned());
    let scale = ui.window().scale_factor();
    let pos = ui.window().position();
    let size: PhysicalSize = slint::LogicalSize::new(426., 636.).to_physical(scale);
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
    };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let mut target = PhysicalPosition::new(pos.x, pos.y + (48. * scale) as i32);
    // SAFETY: 只读取当前聊天窗口所在屏的可用区域，防止底部或右侧弹出后越界。
    if unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut info) }
        .as_bool()
    {
        target = fit_position(target, size, info.rcWork);
    }
    ui.window().set_size(size);
    ui.window().set_position(target);
}

#[derive(Clone, Copy, PartialEq)]
enum End {
    Open,
    Fold,
    Pop,
}

struct Morph {
    ui: slint::Weak<CompanionChat>,
    hwnd: HWND,
    dock_msg: u32,
    face_msg: u32,
    host: Cell<Option<HWND>>,
    timer: slint::Timer,
    layout: Cell<ChatDockLayout>,
    progress: Cell<f32>,
    docked_host: Cell<bool>,
    standalone_style: Cell<Option<u32>>,
    face: Cell<ChatFaceSync>,
    host_dark: Cell<Option<bool>>,
    rendered_face: Cell<Option<(ChatFaceSync, bool)>>,
}

// 两个方向共用同一条时间轴，反向时从当前帧接续，避免打断动画后尺寸跳变。
const MORPH_MS: f32 = 520.;

#[cfg(test)]
pub(super) fn verify_theme_sync(ui: &CompanionChat, render: impl Fn(&str, u32, u32)) {
    use lumi_core::settings_ipc::{WALLPAPER_THEME_DARK, WALLPAPER_THEME_LIGHT};
    let motion = Rc::new(Morph::new(ui, HWND::default(), 0, 0));
    CHAT.with(|slot| slot.replace(Some(Rc::downgrade(&motion))));
    let face = ChatFaceSync {
        expression: Some(lumi_core::expressions::Expression::Love as usize),
        frame: 0,
    };
    let draft = ui.global::<ChatState>().get_draft();
    for (theme, dark, stage) in [
        (WALLPAPER_THEME_DARK, true, "chat-follow-dark"),
        (WALLPAPER_THEME_LIGHT, false, "chat-follow-light"),
    ] {
        motion.apply_face(face, theme as isize);
        apply_profile_theme(ui, !dark);
        assert_eq!(ui.global::<Theme>().get_dark_mode(), dark);
        assert_eq!(motion.rendered_face.get(), Some((face, dark)));
        assert!(ui.global::<ChatState>().get_has_island_face());
        assert_eq!(ui.global::<ChatState>().get_draft(), draft);
        render(stage, 392, 470);
    }
    motion.apply_face(ChatFaceSync::default(), 0);
    assert!(!ui.global::<ChatState>().get_has_island_face());
    CHAT.with(|slot| slot.replace(None));
}

fn expansion(progress: f32) -> f32 {
    let t = progress.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Morph {
    fn new(ui: &CompanionChat, hwnd: HWND, dock_msg: u32, face_msg: u32) -> Self {
        Self {
            ui: ui.as_weak(),
            hwnd,
            dock_msg,
            face_msg,
            host: Cell::new(None),
            timer: Default::default(),
            layout: Cell::new(ChatDockLayout::default()),
            progress: Cell::new(0.),
            docked_host: Cell::new(false),
            standalone_style: Cell::new(None),
            face: Cell::new(ChatFaceSync::default()),
            host_dark: Cell::new(None),
            rendered_face: Cell::new(None),
        }
    }

    fn notify_undock(&self) {
        if self.docked_host.replace(false) && self.dock_msg != 0 {
            let _ = unsafe {
                FindWindowW(HOST_CLASS, None).and_then(|host| {
                    PostMessageW(host, self.dock_msg, WPARAM(CHAT_DOCK_RELEASE), LPARAM(0))
                })
            };
        }
    }

    fn apply_face(&self, face: ChatFaceSync, theme: isize) {
        use lumi_core::settings_ipc::{WALLPAPER_THEME_DARK, WALLPAPER_THEME_LIGHT};
        self.face.set(face);
        let Some(ui) = self.ui.upgrade() else { return };
        // 旧宿主传零时保留本地回退。先切换窗口颜色，再按相同主题生成 SVG。
        match theme as usize {
            WALLPAPER_THEME_DARK => self.host_dark.set(Some(true)),
            WALLPAPER_THEME_LIGHT => self.host_dark.set(Some(false)),
            _ => {}
        }
        if let Some(dark) = self.host_dark.get()
            && dark != ui.global::<Theme>().get_dark_mode()
        {
            ui.global::<Theme>().set_dark_mode(dark);
        }
        let dark = ui.global::<Theme>().get_dark_mode();
        if self.rendered_face.get() == Some((face, dark)) {
            return;
        }
        self.rendered_face.set(Some((face, dark)));
        super::render_face(ui.global::<ChatState>(), dark, face);
    }

    /// Winit 的 no-frame 仍保留 WS_CAPTION 和 WS_THICKFRAME。DWM 会按完整窗口
    /// 绘制这层外框和阴影，不随客户区的 SetWindowRgn 收缩。岛内由裁剪区域独占轮廓。
    fn island_frame(&self, dock: bool) {
        use windows::Win32::Graphics::Dwm::{
            DWMWA_TRANSITIONS_FORCEDISABLED, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
            DWMWCP_ROUND, DwmSetWindowAttribute,
        };
        ISLAND_FRAME.set(dock);
        // SAFETY: 仅在所属线程调整聊天 HWND。保留可见性、最小化等运行期间变化的标志。
        unsafe {
            let current = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
            let frame = if dock {
                if self.standalone_style.get().is_none() {
                    self.standalone_style.set(Some(current & FRAME_MASK));
                }
                WS_POPUP.0
            } else {
                let Some(saved) = self.standalone_style.take() else {
                    return;
                };
                saved
            };
            let corner = if dock {
                DWMWCP_DONOTROUND
            } else {
                DWMWCP_ROUND
            };
            let disabled = i32::from(dock);
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_TRANSITIONS_FORCEDISABLED,
                (&disabled as *const i32).cast(),
                std::mem::size_of_val(&disabled) as u32,
            );
            let _ = DwmSetWindowAttribute(
                self.hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                std::ptr::from_ref(&corner).cast(),
                std::mem::size_of_val(&corner) as u32,
            );
            if current & FRAME_MASK != frame {
                SetWindowLongW(
                    self.hwnd,
                    GWL_STYLE,
                    ((current & !FRAME_MASK) | frame) as i32,
                );
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    0,
                    0,
                    0,
                    0,
                    SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
        }
    }

    fn show(&self) {
        // SAFETY: 只操作聊天窗口自己的 HWND。
        unsafe {
            let _ = ShowWindow(
                self.hwnd,
                if IsIconic(self.hwnd).as_bool() {
                    SW_RESTORE
                } else {
                    SW_SHOW
                },
            );
            let _ = SetForegroundWindow(self.hwnd);
        }
    }

    fn open(self: &Rc<Self>, layout: ChatDockLayout, pos: PhysicalPosition) {
        let Some(ui) = self.ui.upgrade() else { return };
        if !(48..=768).contains(&layout.dpi) || ui.global::<ChatState>().get_managing() {
            self.docked_host.set(true);
            self.notify_undock();
            ui.global::<ChatState>()
                .set_problem("请先返回聊天页，并确认灵动岛已显示".into());
            self.show();
            return;
        }
        self.timer.stop();
        self.layout.set(layout);
        self.host.set(unsafe { FindWindowW(HOST_CLASS, None) }.ok());
        self.island_frame(true);
        self.docked_host.set(true);
        ui.global::<ChatState>().set_search_open(false);
        ui.set_strip_edge(layout.edge as i32);
        ui.set_docked(true);
        self.frame(&ui, self.progress.get());
        ui.window().set_position(pos);
        ui.window()
            .set_size(slint::LogicalSize::new(392., 470.).to_physical(layout.dpi as f32 / 96.));
        native::set_topmost(ui.window(), true);
        self.show();
        // 已经处于前台的独立聊天窗口收回岛内时不会再收到 WM_ACTIVATE。
        refresh_face();
        self.animate(End::Open);
    }

    // 仅改变可见区域和命中范围，避免每帧缩放窗口时消息重排、输入法失焦。
    fn frame(&self, ui: &CompanionChat, k: f32) {
        let layout = self.layout.get();
        let scale = layout.dpi as f32 / 96.;
        let px = |n: f32| (n * scale).round() as i32;
        let amount = expansion(k);
        let w = 392. - (392. - (layout.width as f32).min(392.)) * (1. - amount);
        let h = 470. - (470. - (layout.height as f32).min(470.)) * (1. - amount);
        let x = match layout.edge {
            2 => 0.,
            3 => 392. - w,
            _ => (392. - w) * 0.5,
        };
        let y = match layout.edge {
            0 => 0.,
            1 => 470. - h,
            _ => (470. - h) * 0.5,
        };
        let radius = if layout.pill {
            (w.min(h) * 0.5).min(24.)
        } else {
            17.5 + 6.5 * amount
        };
        let top = if layout.pill { px(y) } else { -px(radius) };
        let diameter = px(2. * radius);
        // SAFETY: 成功时区域归系统所有。失败时自行释放并恢复无裁剪，避免留下不可点击的窗口。
        unsafe {
            let region =
                CreateRoundRectRgn(px(x), top, px(x + w) + 1, px(y + h) + 1, diameter, diameter);
            if region.is_invalid() || SetWindowRgn(self.hwnd, region, true) == 0 {
                if !region.is_invalid() {
                    let _ = DeleteObject(region);
                }
                SetWindowRgn(self.hwnd, HRGN::default(), true);
            }
        }
        self.progress.set(k);
        // 只在形变期间通知宿主。图标的位置和窗口裁剪使用同一进度，不驱动第二套计时器。
        if layout.edge < 2
            && self.face_msg != 0
            && let Some(host) = self.host.get()
        {
            let _ = unsafe {
                PostMessageW(
                    host,
                    self.face_msg,
                    WPARAM(lumi_core::settings_ipc::CHAT_FACE_PROGRESS),
                    LPARAM((amount * 1000.).round() as isize),
                )
            };
        }
        // 缩略内容交由原生岛持续绘制，正文仅在轮廓接近完整时进入。
        ui.set_chat_reveal(((amount - 0.87) / 0.13).clamp(0., 1.));
    }

    fn animate(self: &Rc<Self>, end: End) {
        self.timer.stop();
        let start = Instant::now();
        let from = self.progress.get();
        let to = if end == End::Open { 1. } else { 0. };
        if !native::animations_enabled() || from == to {
            self.finish(end);
            return;
        }
        let weak = Rc::downgrade(self);
        self.timer.start(
            slint::TimerMode::Repeated,
            Duration::from_millis(16),
            move || {
                let Some(m) = weak.upgrade() else { return };
                let Some(ui) = m.ui.upgrade() else { return };
                let ms = start.elapsed().as_secs_f32() * 1000.;
                if ms >= MORPH_MS * (to - from).abs() {
                    m.timer.stop();
                    m.finish(end);
                } else {
                    m.frame(&ui, from + (to - from).signum() * ms / MORPH_MS);
                }
            },
        );
    }

    fn finish(&self, end: End) {
        let Some(ui) = self.ui.upgrade() else { return };
        match end {
            End::Open => self.frame(&ui, 1.),
            End::Fold | End::Pop => {
                // 在隐藏状态下恢复窗口样式和尺寸，防止解除裁剪时在原地闪出完整矩形。
                unsafe {
                    let _ = ShowWindow(self.hwnd, SW_HIDE);
                }
                self.notify_undock();
                self.island_frame(false);
                self.progress.set(0.);
                ui.set_chat_reveal(1.);
                pop_out(&ui, self.hwnd);
                unsafe {
                    SetWindowRgn(self.hwnd, HRGN::default(), true);
                }
                if end == End::Pop {
                    self.show();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::expansion;

    #[test]
    fn chat_expansion_is_continuous_and_reversible() {
        assert_eq!(expansion(0.), 0.);
        assert_eq!(expansion(1.), 1.);
        for step in 1..100 {
            let t = step as f32 / 100.;
            assert!(expansion(t) > expansion(t - 0.01));
            assert!((expansion(t) + expansion(1. - t) - 1.).abs() < 1e-5);
        }
    }
}
