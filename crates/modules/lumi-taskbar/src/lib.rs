//! Per-monitor Explorer taskbar appearance on the host UI thread.

#[path = "../../../apps/lumi-taskbar-tap/src/protocol.rs"]
mod protocol;
mod state_machine;
mod swca;
mod tap_bridge;
#[path = "../../../apps/lumi-taskbar-tap/src/ipc.rs"]
mod tap_ipc;

use std::{cell::Cell, collections::HashMap};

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
const REFRESH_TIMER: usize = 42;
const REFRESH_DELAY_MS: u32 = 80;
const RECOVERY_TIMER: usize = 43;
const RECOVERY_DELAY_MS: u32 = 750;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Style {
    mode: TaskbarMode,
    light: bool,
}

impl Style {
    const NATIVE: Self = Self {
        mode: TaskbarMode::Normal,
        light: false,
    };

    fn new(mode: TaskbarMode, light: bool) -> Self {
        Self {
            mode,
            light: mode == TaskbarMode::Acrylic && light,
        }
    }
}

pub(crate) trait Backend {
    /// Returns whether this window accepted the appearance change.
    fn apply(&mut self, window: TaskbarWindow, style: Style) -> bool;
}

/// Owns taskbar hooks and previously modified windows on the host's UI thread.
pub struct TaskbarController {
    host: HWND,
    runtime: Option<Runtime>,
}

impl TaskbarController {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            runtime: None,
        }
    }

    pub fn configure(&mut self, config: &Taskbar, game_mode_suspend: bool, light: bool) {
        if !config.enabled {
            self.runtime = None;
            return;
        }
        let policy = Policy::new(config, game_mode_suspend);
        if let Some(runtime) = &mut self.runtime {
            let tap_changed = runtime.tap.enabled() != config.use_win11_tap;
            runtime.tap.set_enabled(config.use_win11_tap);
            if runtime.policy != policy || runtime.light != light || tap_changed {
                runtime.policy = policy;
                runtime.light = light;
                runtime.refresh(false, false);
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
        let mut runtime = Runtime {
            host: self.host,
            backend: Box::new(backend),
            tap: tap_bridge::TapBridge::default(),
            hooks: WindowHooks::new(self.host),
            policy,
            light,
            styles: HashMap::new(),
            timer: false,
            recovery_timer: false,
            force: false,
        };
        runtime.tap.set_enabled(config.use_win11_tap);
        runtime.refresh(false, false);
        // Explorer can restore its own appearance shortly after the first application.
        runtime.schedule_recovery();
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
            runtime.schedule(true);
        }
    }

    pub fn explorer_restarted(&mut self) {
        if let Some(runtime) = &mut self.runtime {
            runtime.tap.reset();
            runtime.schedule(true);
        }
    }

    pub fn handle_message(&mut self, message: &MSG) -> bool {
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
            tap_bridge::TAP_RESULT => runtime.schedule(true),
            WM_TIMER if message.wParam.0 == REFRESH_TIMER => {
                if runtime.timer {
                    runtime.stop_timer();
                    let force = std::mem::take(&mut runtime.force);
                    runtime.refresh(force, false);
                }
            }
            WM_TIMER if message.wParam.0 == RECOVERY_TIMER => {
                if runtime.stop_recovery_timer() {
                    runtime.refresh(true, true);
                }
            }
            _ => return false,
        }
        true
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Applied {
    context: TaskbarContext,
    style: Style,
}

struct Runtime {
    host: HWND,
    backend: Box<dyn Backend>,
    tap: tap_bridge::TapBridge,
    hooks: WindowHooks,
    policy: Policy,
    light: bool,
    styles: HashMap<TaskbarWindow, Applied>,
    timer: bool,
    recovery_timer: bool,
    force: bool,
}

impl Runtime {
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

    fn schedule_recovery(&mut self) {
        if !self.recovery_timer {
            self.recovery_timer =
                unsafe { SetTimer(self.host, RECOVERY_TIMER, RECOVERY_DELAY_MS, None) } != 0;
        }
    }

    fn stop_recovery_timer(&mut self) -> bool {
        let active = std::mem::take(&mut self.recovery_timer);
        if active {
            let _ = unsafe { KillTimer(self.host, RECOVERY_TIMER) };
        }
        active
    }

    fn refresh(&mut self, force: bool, retry_tap: bool) {
        let windows = state_machine::snapshot();
        if self.tap.update(
            self.host,
            &windows,
            self.policy,
            self.light,
            force,
            retry_tap,
        ) {
            self.schedule_recovery();
        }
        self.styles.retain(|window, _| {
            if windows.iter().any(|(candidate, _)| candidate == window) {
                return true;
            }
            window.is_current() && !self.backend.apply(*window, Style::NATIVE)
        });
        for (window, context) in windows {
            let style = Style::new(self.policy.resolve(context), self.light);
            let next = Applied { context, style };
            if needs_update(self.styles.get(&window).copied(), next, force)
                && self.backend.apply(window, style)
            {
                if style == Style::NATIVE {
                    self.styles.remove(&window);
                } else {
                    self.styles.insert(window, next);
                }
            }
        }
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.stop_timer();
        self.stop_recovery_timer();
        self.tap.reset();
        for window in self.styles.keys().copied() {
            let _ = self.backend.apply(window, Style::NATIVE);
        }
    }
}

fn needs_update(current: Option<Applied>, next: Applied, force: bool) -> bool {
    match current {
        None => next.style != Style::NATIVE,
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
mod tests {
    use super::*;

    #[test]
    fn reapply_is_event_driven_and_leaves_untouched_native_windows_alone() {
        let desktop = Applied {
            context: TaskbarContext::Desktop,
            style: Style::new(TaskbarMode::Clear, false),
        };
        let normal = Applied {
            context: TaskbarContext::Normal,
            ..desktop
        };
        let search = Applied {
            context: TaskbarContext::StartSearch,
            style: Style::NATIVE,
        };
        assert!(needs_update(None, desktop, false));
        assert!(!needs_update(Some(desktop), desktop, false));
        assert!(needs_update(Some(desktop), desktop, true));
        assert!(needs_update(Some(desktop), normal, false));
        assert!(needs_update(Some(desktop), search, false));
        assert!(!needs_update(None, search, true));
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
