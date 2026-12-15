//! Per-monitor Explorer taskbar appearance on the host UI thread.

mod chrome;
mod effects;
mod info_widget;
#[path = "../../../apps/lumi-taskbar-tap/src/protocol.rs"]
mod protocol;
mod state_machine;
pub use effects::{
    ACTION_OPEN_LUMI, ACTION_TOGGLE_DOCK, ACTION_TOGGLE_ISLAND, ACTION_TOGGLE_TASKBAR, OPEN_LUMI,
    pointer, recover_layout,
};
mod swca;
mod tap_bridge;
#[path = "../../../apps/lumi-taskbar-tap/src/ipc.rs"]
mod tap_ipc;

use std::{
    cell::Cell,
    collections::HashMap,
    time::{Duration, Instant},
};

use lumi_core::config::Taskbar;
use state_machine::{Policy, TaskbarWindow};
pub use state_machine::{TaskbarContext, TaskbarMode};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        WindowsAndMessaging::*,
    },
};

const WINDOW_CHANGE: u32 = WM_APP + 49;
pub(crate) const SHELL_REFRESH: u32 = WM_APP + 51;
const REFRESH_TIMER: usize = 42;
const REFRESH_DELAY_MS: u32 = 80;
const RECOVERY_TIMER: usize = 43;
const RECOVERY_DELAY_MS: u32 = 750;
const FADE_TIMER: usize = 45;
const STARTUP_TIMER: usize = 46;
// 登录时 Explorer 先创建窗口，稍后才挂载 XAML，期间还可能重置材质。
// 相邻检查的间隔逐渐增大，累计约 3、8、18、38、68 秒，此后回到事件驱动。
const STARTUP_DELAYS_MS: &[u32] = &[3_000, 5_000, 10_000, 20_000, 30_000];
const FADE_TICK_MS: u32 = 16;
const RECOVERY_LIMIT: u8 = 8;
const REAPPLY_INTERVAL: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Style {
    mode: TaskbarMode,
    light: bool,
    tint: Option<u32>,
}

impl Style {
    const NATIVE: Self = Self {
        mode: TaskbarMode::Normal,
        light: false,
        tint: None,
    };

    fn new(mode: TaskbarMode, light: bool) -> Self {
        Self {
            mode,
            light: mode == TaskbarMode::Acrylic && light,
            tint: None,
        }
    }

    fn tinted(mut self, tint: Option<u32>) -> Self {
        if tint.is_some()
            && matches!(
                self.mode,
                TaskbarMode::Clear
                    | TaskbarMode::Acrylic
                    | TaskbarMode::Mica
                    | TaskbarMode::Solid
            )
        {
            self.light = false;
            self.tint = tint;
        }
        self
    }
}

pub(crate) trait Backend {
    /// None 表示系统不支持读回，不能将其视作确认成功。
    fn matches_style(&self, _: TaskbarWindow, _: Style) -> Option<bool> {
        None
    }

    /// Returns whether this window accepted the appearance change.
    fn apply(&mut self, window: TaskbarWindow, style: Style) -> bool;
}

/// Owns taskbar hooks and previously modified windows on the host's UI thread.
pub struct TaskbarController {
    login_pending: bool,
    effects: Option<effects::Effects>,
    host: HWND,
    runtime: Option<Runtime>,
}

impl TaskbarController {
    pub fn new(host: HWND) -> Self {
        Self {
            login_pending: std::env::args_os().any(|arg| arg == "--lumi-login"),
            effects: None,
            host,
            runtime: None,
        }
    }

    pub fn configure(&mut self, config: &Taskbar, game_mode_suspend: bool, light: bool) {
        let login = std::mem::take(&mut self.login_pending);
        if self.effects.as_ref().is_none_or(|e| e.config != *config) {
            self.effects = None;
            self.effects = effects::Effects::start(self.host, config, light);
        } else if let Some(effects) = &mut self.effects {
            effects.set_light(light);
        }
        let policy = Policy::new_for_theme(config, game_mode_suspend, light);
        // 全部场景均为系统默认时，不启动 Explorer 扩展或注册全局事件。
        if !policy.active() {
            self.runtime = None;
            return;
        }
        if let Some(runtime) = &mut self.runtime {
            let tap_changed = runtime.tap.enabled() != config.use_win11_tap;
            runtime.tap.set_enabled(config.use_win11_tap);
            if runtime.policy != policy || runtime.light != light || tap_changed {
                runtime.policy = policy;
                runtime.light = light;
                runtime.failures = 0;
                runtime.refresh(tap_changed, false);
                if tap_changed {
                    runtime.schedule_recovery(true);
                }
            }
            return;
        }
        let backend = match swca::Swca::load() {
            Ok(backend) => backend,
            Err(error) => {
                eprintln!("Unable to initialize taskbar composition: {error}");
                return;
            }
        };
        let mut runtime = Runtime::new(self.host, Box::new(backend), policy, light);
        runtime.tap.set_enabled(config.use_win11_tap);
        runtime.refresh(false, false);
        // Explorer can restore its own appearance shortly after the first application.
        runtime.schedule_recovery(true);
        if login {
            runtime.arm_startup_check(0);
        }
        self.runtime = Some(runtime);
    }

    /// Called for a foreground or display change from the host.
    pub fn window_changed(&mut self) {
        if let Some(runtime) = &mut self.runtime {
            runtime.schedule(false);
        }
    }

    /// Called when system composition resets.
    pub fn shell_changed(&mut self) {
        if let Some(runtime) = &mut self.runtime {
            runtime.failures = 0;
            runtime.schedule(true);
            runtime.schedule_recovery(true);
        }
    }

    pub fn explorer_restarted(&mut self) {
        if let Some(runtime) = &mut self.runtime {
            runtime.tap.reset();
            runtime.failures = 0;
            runtime.schedule(true);
            runtime.schedule_recovery(true);
            runtime.arm_startup_check(0);
        }
    }

    pub fn handle_message(&mut self, message: &MSG) -> bool {
        if let Some(effects) = &mut self.effects
            && effects.handle(message)
        {
            return true;
        }
        if message.hwnd == self.host && message.message == SHELL_REFRESH {
            self.shell_changed();
            return self.runtime.is_some();
        }
        let Some(runtime) = &mut self.runtime else {
            return false;
        };
        if message.hwnd != self.host {
            return false;
        }
        match message.message {
            WINDOW_CHANGE => {
                runtime.hooks.acknowledge();
                runtime.schedule(false);
            }
            // 探测失败只需收取结果并安排重试，不重刷已经工作的传统材质。
            tap_bridge::TAP_RESULT => runtime.schedule(message.wParam.0 != 0),
            WM_TIMER if message.wParam.0 == REFRESH_TIMER => {
                if runtime.timer {
                    runtime.stop_timer();
                    let force = std::mem::take(&mut runtime.force);
                    runtime.refresh(force, false);
                }
            }
            WM_TIMER if message.wParam.0 == RECOVERY_TIMER => {
                if let Some(force) = runtime.stop_recovery_timer()
                    && runtime.refresh(force, true)
                {
                    let _ = runtime.stop_startup_check();
                }
            }
            WM_TIMER if message.wParam.0 == STARTUP_TIMER => {
                if let Some(step) = runtime.stop_startup_check() {
                    runtime.tap.allow_late_probe();
                    if let Some(trace) = &runtime.trace {
                        let _ = trace.try_send(format!("startup_check={}", step + 1));
                    }
                    if !runtime.refresh(true, true) {
                        runtime.arm_startup_check(step + 1);
                    }
                }
            }
            WM_TIMER if message.wParam.0 == FADE_TIMER => {
                runtime.step_fades();
            }
            _ => return false,
        }
        true
    }
}

struct TintFade {
    from: u32,
    to: u32,
    target: Style,
    started: Instant,
    duration_ms: u32,
}

struct Runtime {
    trace: Option<std::sync::mpsc::SyncSender<String>>,
    host: HWND,
    backend: Box<dyn Backend>,
    tap: tap_bridge::TapBridge,
    hooks: WindowHooks,
    policy: Policy,
    light: bool,
    styles: HashMap<TaskbarWindow, Style>,
    fades: HashMap<TaskbarWindow, TintFade>,
    fade_timer: bool,
    timer: bool,
    recovery_force: Option<bool>,
    startup_step: Option<usize>,
    failures: u8,
    last_reapply: Instant,
    force: bool,
}

// 诊断仅显式启用。输出拥塞时丢弃记录，避免宿主消息线程等待日志 IO。
fn start_trace() -> Option<std::sync::mpsc::SyncSender<String>> {
    if std::env::var_os("LUMI_TASKBAR_TRACE")?.as_os_str() != "1" {
        return None;
    }
    let (send, receive) = std::sync::mpsc::sync_channel::<String>(64);
    std::thread::Builder::new()
        .name("lumi-taskbar-trace".into())
        .spawn(move || {
            use std::io::Write;
            for line in receive {
                let _ = writeln!(std::io::stderr(), "[taskbar] {line}");
            }
        })
        .ok()?;
    Some(send)
}

impl Runtime {
    fn new(host: HWND, backend: Box<dyn Backend>, policy: Policy, light: bool) -> Self {
        Self {
            host,
            backend,
            tap: tap_bridge::TapBridge::default(),
            hooks: WindowHooks::new(host),
            policy,
            light,
            styles: HashMap::new(),
            fades: HashMap::new(),
            fade_timer: false,
            timer: false,
            recovery_force: None,
            startup_step: None,
            failures: 0,
            last_reapply: Instant::now(),
            force: false,
            trace: start_trace(),
        }
    }

    fn stop_fade_timer(&mut self) {
        if std::mem::take(&mut self.fade_timer) {
            let _ = unsafe { KillTimer(self.host, FADE_TIMER) };
        }
    }

    fn effective_tint(style: Style) -> Option<u32> {
        match style.mode {
            TaskbarMode::Clear => Some(style.tint.unwrap_or(0)),
            TaskbarMode::Acrylic => Some(
                style
                    .tint
                    .unwrap_or(if style.light { 0x80f4f6fa } else { 0x66181818 }),
            ),
            TaskbarMode::Mica => Some(
                style
                    .tint
                    .unwrap_or(if style.light { 0xb8f3f5f9 } else { 0xb8202020 }),
            ),
            TaskbarMode::Solid => Some(
                style
                    .tint
                    .map(|c| c | 0xff00_0000)
                    .unwrap_or(if style.light { 0xfff3f5f9 } else { 0xff202020 }),
            ),
            _ => None,
        }
    }

    fn lerp_argb(a: u32, b: u32, t: f32) -> u32 {
        let ch = |shift: u32| {
            let ca = ((a >> shift) & 0xff) as f32;
            let cb = ((b >> shift) & 0xff) as f32;
            ((ca + (cb - ca) * t).round().clamp(0., 255.) as u32) << shift
        };
        ch(24) | ch(16) | ch(8) | ch(0)
    }

    fn step_fades(&mut self) {
        let now = Instant::now();
        let mut finished = Vec::new();
        for (&win, fade) in &self.fades {
            let t = (now.duration_since(fade.started).as_secs_f32()
                / (fade.duration_ms.max(1) as f32 / 1000.))
                .clamp(0., 1.);
            let eased = t * t * (3. - 2. * t);
            let mut step_style = fade.target;
            step_style.tint = Some(Self::lerp_argb(fade.from, fade.to, eased));
            let _ = self.backend.apply(win, step_style);
            if t >= 1. {
                finished.push((win, fade.target));
            }
        }
        for (win, final_style) in finished {
            self.fades.remove(&win);
            let _ = self.backend.apply(win, final_style);
            self.styles.insert(win, final_style);
        }
        if self.fades.is_empty() {
            self.stop_fade_timer();
        }
    }

    fn schedule(&mut self, force: bool) {
        self.force |= force;
        if !self.timer {
            self.timer = unsafe { SetTimer(self.host, REFRESH_TIMER, REFRESH_DELAY_MS, None) } != 0;
            if !self.timer {
                let force = std::mem::take(&mut self.force);
                self.refresh(force, false);
            }
        }
    }

    fn stop_timer(&mut self) {
        if std::mem::take(&mut self.timer) {
            let _ = unsafe { KillTimer(self.host, REFRESH_TIMER) };
        }
    }

    // 独立于 750ms 的失败重试。一次 SWCA 成功不能证明后续 XAML 初始化已经完成。
    fn arm_startup_check(&mut self, step: usize) {
        let _ = self.stop_startup_check();
        if let Some(&delay) = STARTUP_DELAYS_MS.get(step) {
            // SAFETY: 只使用宿主自己的定时器编号，回调由同线程消息循环处理。
            if unsafe { SetTimer(self.host, STARTUP_TIMER, delay, None) } != 0 {
                self.startup_step = Some(step);
            } else {
                eprintln!("任务栏启动复查定时器创建失败");
            }
        }
    }

    fn stop_startup_check(&mut self) -> Option<usize> {
        let step = self.startup_step.take()?;
        // SAFETY: 此编号仅在上面成功注册后才会被清理。
        let _ = unsafe { KillTimer(self.host, STARTUP_TIMER) };
        Some(step)
    }

    fn schedule_recovery(&mut self, force: bool) {
        // 多个原因共用一次定时器。TAP 重试不能覆盖已排队的 Shell 强制恢复。
        if let Some(pending) = &mut self.recovery_force {
            *pending |= force;
        } else if unsafe { SetTimer(self.host, RECOVERY_TIMER, RECOVERY_DELAY_MS, None) } != 0 {
            self.recovery_force = Some(force);
        }
    }

    fn stop_recovery_timer(&mut self) -> Option<bool> {
        let force = self.recovery_force.take()?;
        let _ = unsafe { KillTimer(self.host, RECOVERY_TIMER) };
        Some(force)
    }

    fn refresh(&mut self, force: bool, retry_tap: bool) -> bool {
        // Explorer 会在窗口句柄和策略均未改变时覆盖效果。借用已有窗口事件
        // 限频重发，不在桌面空闲时轮询，也不反复触碰原生样式窗口。
        let force = force || (!retry_tap && self.last_reapply.elapsed() >= REAPPLY_INTERVAL);
        if force {
            self.last_reapply = Instant::now();
        }
        self.apply_snapshot(state_machine::snapshot(self.policy.smart), force, retry_tap)
    }

    fn apply_snapshot(
        &mut self,
        windows: Vec<(TaskbarWindow, TaskbarContext)>,
        force: bool,
        retry_tap: bool,
    ) -> bool {
        let mut failed = windows.is_empty();
        let mut verified = force && retry_tap && !failed;
        let modes = self.policy.modes(&windows);
        // 定时复查已确认的 XAML 会话时仍交给 publish 比对窗口和模式，避免重新提交相同请求。
        let force_tap = force && !(retry_tap && self.tap.verified(&modes, self.light));
        if self
            .tap
            .update(self.host, &modes, self.light, force_tap, retry_tap)
        {
            self.schedule_recovery(false);
        }
        self.styles.retain(|window, _| {
            if windows.iter().any(|(candidate, _)| candidate == window) {
                return true;
            }
            let pending = window.is_current() && !self.backend.apply(*window, Style::NATIVE);
            failed |= pending;
            pending
        });
        if let Some(trace) = &self.trace {
            let _ = trace.try_send(format!(
                "bars={} force={force} recovery={retry_tap} failures={} tap={:?}",
                windows.len(),
                self.failures,
                self.tap.diagnostics()
            ));
        }
        for ((window, context), (_, mode)) in windows.into_iter().zip(modes.iter().copied()) {
            let style = Style::new(mode, self.light).tinted(self.policy.tint);
            let prev = self.styles.get(&window).copied();
            if force && prev == Some(style) && style != Style::NATIVE {
                match self.backend.matches_style(window, style) {
                    Some(true) => continue,
                    None if retry_tap => {
                        // 部分系统禁止跨进程读回。沿用此前成功写入的材质，
                        // 此时只允许已启用且逐屏确认的 XAML 引擎提前结束复查。
                        verified &= self.tap.enabled();
                        continue;
                    }
                    _ => {}
                }
            }
            let update = needs_update(prev, style, force);
            verified &= !update;
            let can_fade = update
                && !force
                && self.policy.motion != "off"
                && self.policy.fade_duration_ms > 0
                && context != TaskbarContext::Fullscreen
                && prev.is_some_and(|p| {
                    p.mode == style.mode
                        && Self::effective_tint(p).is_some()
                        && Self::effective_tint(style).is_some()
                        && Self::effective_tint(p) != Self::effective_tint(style)
                });
            if can_fade
                && let (Some(from), Some(to)) = (
                    prev.and_then(Self::effective_tint),
                    Self::effective_tint(style),
                )
            {
                self.fades.insert(
                    window,
                    TintFade {
                        from,
                        to,
                        target: style,
                        started: Instant::now(),
                        duration_ms: self.policy.fade_duration_ms,
                    },
                );
                if !self.fade_timer {
                    self.fade_timer =
                        unsafe { SetTimer(self.host, FADE_TIMER, FADE_TICK_MS, None) } != 0;
                }
                continue;
            }
            self.fades.remove(&window);
            let result = update.then(|| self.backend.apply(window, style));
            if let Some(trace) = &self.trace {
                let _ = trace.try_send(format!(
                    "bar={:?} scene={context:?} target={style:?} swca={result:?}",
                    window.hwnd
                ));
            }
            if let Some(applied) = result {
                if !applied {
                    failed = true;
                    continue;
                }
                if style == Style::NATIVE {
                    self.styles.remove(&window);
                } else {
                    self.styles.insert(window, style);
                }
            }
        }
        // 登录、重启资源管理器时任务栏可能尚未创建。只消耗实际定时重试次数。
        if recovery_needed(&mut self.failures, failed, retry_tap) {
            self.schedule_recovery(true);
        }
        verified && !failed && self.tap.verified(&modes, self.light)
    }
}

fn recovery_needed(failures: &mut u8, failed: bool, timed_retry: bool) -> bool {
    if !failed {
        *failures = 0;
        return false;
    }
    if timed_retry {
        *failures = failures.saturating_add(1);
    }
    *failures < RECOVERY_LIMIT
}

impl Drop for Runtime {
    fn drop(&mut self) {
        let _ = self.stop_startup_check();
        self.stop_timer();
        self.stop_fade_timer();
        let _ = self.stop_recovery_timer();
        self.tap.reset();
        for window in self.styles.keys().copied() {
            let _ = self.backend.apply(window, Style::NATIVE);
        }
    }
}

// 桌面、普通窗口、最大化可能共用同一材质。按实际输出去重，系统恢复时仍可强制重发。
fn needs_update(current: Option<Style>, next: Style, force: bool) -> bool {
    match current {
        None => next != Style::NATIVE,
        Some(current) => force || current != next,
    }
}

// WinEvent callbacks run on the registering thread. Coalesce events before
// posting to the host, then enumerate after the one-shot refresh timer.
thread_local! {
    static NOTIFY: Cell<Option<(HWND, bool)>> = const { Cell::new(None) };
}

struct WindowHooks(Vec<HWINEVENTHOOK>);

impl WindowHooks {
    fn new(host: HWND) -> Self {
        let mut hooks = Vec::new();
        let events = [
            (EVENT_OBJECT_CREATE, EVENT_OBJECT_HIDE),
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
        ];
        NOTIFY.set(Some((host, false)));
        for (first, last) in events {
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(window_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT,
                )
            };
            if hook.is_invalid() {
                eprintln!(
                    "Unable to watch taskbar window events ({first:#x}): {}",
                    windows::core::Error::from_win32()
                );
            } else {
                hooks.push(hook);
            }
        }
        Self(hooks)
    }

    fn acknowledge(&self) {
        NOTIFY.with(|state| {
            if let Some((host, _)) = state.get() {
                state.set(Some((host, false)));
            }
        });
    }
}

impl Drop for WindowHooks {
    fn drop(&mut self) {
        NOTIFY.set(None);
        for hook in self.0.drain(..) {
            let _ = unsafe { UnhookWinEvent(hook) };
        }
    }
}

unsafe extern "system" fn window_event(
    _: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    // 解锁事件可没有句柄。任务栏重建时可能带工具窗口样式，须早于普通窗口过滤。
    // 不监听任务栏自身的位置变化来强制重绘，避免自动隐藏动画引发循环。
    if event == EVENT_SYSTEM_DESKTOPSWITCH
        || (matches!(
            event,
            EVENT_OBJECT_CREATE | EVENT_OBJECT_SHOW | EVENT_OBJECT_UNCLOAKED
        ) && object == OBJID_WINDOW.0
            && child == 0
            && !hwnd.is_invalid()
            && state_machine::is_taskbar_window(hwnd))
    {
        if let Some((host, _)) = NOTIFY.get() {
            // SAFETY: 仅向当前线程登记的宿主投递无指针消息。
            let _ = unsafe { PostMessageW(host, SHELL_REFRESH, WPARAM(0), LPARAM(0)) };
        }
        return;
    }
    if hwnd.is_invalid() || object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    if event != EVENT_OBJECT_DESTROY {
        let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
        if root != hwnd {
            return;
        }
        let style = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32;
        if style & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0 {
            return;
        }
    }
    NOTIFY.with(|state| {
        if let Some((host, false)) = state.get()
            && hwnd != host
            && unsafe { PostMessageW(host, WINDOW_CHANGE, WPARAM(0), LPARAM(0)) }.is_ok()
        {
            state.set(Some((host, true)));
        }
    });
}

#[cfg(test)]
mod windows_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reapply_is_event_driven_and_leaves_untouched_native_windows_alone() {
        let policy = Policy::new(
            &Taskbar {
                enabled: true,
                desktop_mode: "clear".into(),
                maximized_mode: "clear".into(),
                ..Default::default()
            },
            true,
        );
        let style = |context| Style::new(policy.resolve(context), false);
        let desktop = style(TaskbarContext::Desktop);
        let normal = style(TaskbarContext::Normal);
        let search = style(TaskbarContext::StartSearch);
        assert!(!needs_update(
            Some(normal),
            style(TaskbarContext::Maximized),
            false
        ));
        assert!(needs_update(None, desktop, false));
        assert!(!needs_update(Some(desktop), desktop, false));
        assert!(needs_update(Some(desktop), desktop, true));
        assert!(!needs_update(Some(desktop), normal, false));
        assert!(needs_update(Some(desktop), search, false));
        assert!(!needs_update(None, search, true));
    }

    #[test]
    fn recovery_is_bounded_and_resets_after_success() {
        let mut failures = 0;
        for attempt in 1..=RECOVERY_LIMIT {
            assert!(recovery_needed(&mut failures, true, false));
            assert_eq!(
                recovery_needed(&mut failures, true, true),
                attempt < RECOVERY_LIMIT
            );
        }
        assert!(!recovery_needed(&mut failures, true, false));
        assert!(!recovery_needed(&mut failures, false, true));
        assert!(recovery_needed(&mut failures, true, false));
    }

    #[test]
    fn native_only_configuration_skips_hooks_and_tap() {
        let config = Taskbar {
            enabled: true,
            use_win11_tap: true,
            desktop_mode: "normal".into(),
            maximized_mode: "normal".into(),
            ..Default::default()
        };
        let mut controller = TaskbarController::new(HWND::default());
        controller.configure(&config, true, false);
        assert!(controller.runtime.is_none());
    }

    #[test]
    fn disabled_configuration_never_starts_a_runtime() {
        let config = Taskbar {
            enabled: false,
            ..Default::default()
        };
        let mut controller = TaskbarController::new(HWND::default());
        controller.configure(&config, true, false);
        controller.shell_changed();
        controller.window_changed();
        assert!(controller.runtime.is_none());
    }
}
