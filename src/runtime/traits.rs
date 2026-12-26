use std::time::Instant;

use lumi_core::{config::AppConfig, event::LumiEvent};

use super::context::RuntimeContext;

/// Cross-module command dispatched from tray menus, hotkeys, or UI controls.
#[allow(dead_code)]
#[derive(Debug, Clone)]
pub enum ModuleAction {
    Workspace(lumi_core::event::WorkspaceAction),
    RefreshMailbox(usize),
    LoadMailPreview(String),
    /// Generic command routed to a specific provider/feature by its `id()`.
    Command {
        target: &'static str,
        name: String,
    },
    /// Request to toggle a module's enabled or visible state.
    Toggle {
        target: &'static str,
    },
}

/// Drop-in contract for data providers and background system capabilities
/// (e.g. wallpaper switcher, weather, sysinfo, media bridges).
///
/// New providers live under `src/providers/<name>/` and register in
/// `src/runtime/registry.rs`.
pub trait ProviderModule {
    #[allow(dead_code)]
    fn id(&self) -> &'static str;

    /// Called at startup and whenever `config.toml` is reloaded.
    fn on_config(
        &mut self,
        _config: &AppConfig,
        _previous: Option<&AppConfig>,
        _ctx: &mut RuntimeContext<'_>,
    ) {
    }

    /// Drain pending events from background workers and push them via `ctx.emit(...)`.
    fn poll_events(&mut self, _ctx: &mut RuntimeContext<'_>) {}

    /// Handle an explicit action targeted at this provider. Return `true` if handled.
    fn on_action(&mut self, _action: &ModuleAction, _ctx: &mut RuntimeContext<'_>) -> bool {
        false
    }
}

/// Drop-in contract for desktop UI / overlay feature modules
/// (e.g. pomodoro, quick launcher, desktop notes, custom widgets).
///
/// New feature modules live under `src/modules/<name>/` and register in
/// `src/runtime/registry.rs`.
pub trait FeatureModule {
    #[allow(dead_code)]
    fn id(&self) -> &'static str;

    /// Called at startup and whenever `config.toml` is reloaded.
    fn on_config(
        &mut self,
        _config: &AppConfig,
        _previous: Option<&AppConfig>,
        _ctx: &mut RuntimeContext<'_>,
    ) {
    }

    /// React to an `LumiEvent` broadcast on the runtime bus.
    fn on_event(&mut self, _event: &LumiEvent, _ctx: &mut RuntimeContext<'_>) {}

    /// Handle a timer tick or periodic animation step.
    /// Return `true` if the module needs continuous high-frequency rendering.
    fn tick_and_render(&mut self, _now: Instant, _ctx: &mut RuntimeContext<'_>) -> bool {
        false
    }

    /// Whether the module currently needs periodic idle timer polling.
    /// Sleeping modules return `false` so the host can stop the idle timer completely.
    fn wants_idle_tick(&self) -> bool {
        false
    }

    /// Handle an explicit action targeted at this feature. Return `true` if handled.
    fn on_action(&mut self, _action: &ModuleAction, _ctx: &mut RuntimeContext<'_>) -> bool {
        false
    }

    /// Handle a Win32 host message routed from an interactive overlay window.
    /// Return `true` if this module owns the target window and consumed the message.
    fn on_window_message(
        &mut self,
        _message: u32,
        _wparam: windows::Win32::Foundation::WPARAM,
        _lparam: windows::Win32::Foundation::LPARAM,
        _ctx: &mut RuntimeContext<'_>,
    ) -> bool {
        false
    }
}
