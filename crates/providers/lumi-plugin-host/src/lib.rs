pub mod app_update;
mod bundled;
pub use bundled::install_bundled_plugins;
mod child;
mod dev_config;
mod session;
mod slots;
pub use slots::SlotIcons;
mod slot_icons;
pub mod store;
mod weather_migration;
pub use weather_migration::{migrate_legacy_configs, migrate_weather_config};
mod supervisor;
pub use supervisor::{DevHost, HostPluginEvent};
pub mod pipe_host;
pub mod protocol;
pub mod registry;

pub use pipe_host::{DEFAULT_PIPE_NAME, PipeHost};
