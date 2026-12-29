pub mod autostart;
pub mod config_store;
pub mod crash;
pub mod hooks;
pub mod hotkeys;
pub mod instance;
pub(crate) mod mailbox;
pub mod monitor;
#[cfg(debug_assertions)]
pub(crate) mod resources;
pub mod panels;
pub(crate) mod welcome;
pub mod slint_loop;
pub mod tray;
pub mod window;

pub use config_store::{
    ConfigFile, open_config_directory, open_settings, open_update_dialog, open_update_settings,
};
#[cfg(test)]
pub use config_store::SAVE_DELAY;
pub use hooks::{
    HoverRegion, MouseHook, WinEventHook, hover_region, set_hover_region, set_pointer_inside,
};
pub use hotkeys::{AUDIO_FLOWS, Hotkeys};
pub use instance::Instance;
pub use monitor::configured_monitor;
#[allow(unused_imports)]
pub use tray::Tray;
#[allow(unused_imports)]
pub use window::{
    ACTIVATE_EXISTING, ACTIVATE_MESSAGE, BRIDGE_EVENTS, BUBBLE_TIMER, MANAGED_SLOT_TIMER, CHECK_FOREGROUND, COMPANION_EVENTS,
    COMPANION_TIMER, DISPLAY_CHANGED, EventSink, HOVER_CHANGED, HOVER_TIMER, Host,
    INDICATOR_TIMER, LYRIC_TIMER, LYRICS_READY, OLED_TIMER, OPEN_SETTINGS, OUTSIDE_CLICK,
    PACK_RELOAD_TIMER, PACKS_CHANGED, PANEL_TIMER, PLUGIN_TIMER, RECREATE_TRAY,
    RELOAD_TIMER, ROBOT_ACTIVITY_TIMER, ROBOT_BLINK_TIMER, SERVICE_EVENTS, SETTINGS_CHANGED, SETTINGS_SAVE_TIMER, SPECTRUM_EVENT,
    TOAST_TIMER, TRAY_ACTION, set_timer,
};
