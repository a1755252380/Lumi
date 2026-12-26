mod client;
mod manifest;
#[doc(hidden)]
pub mod pipe;
pub mod desktop_widget;
pub mod native_panel;
pub mod rpc;
pub mod surface;
#[cfg(feature = "panel")]
pub mod panel;
pub mod data_plugin;
pub mod secrets;
pub mod storage;
pub mod slots;

pub use client::Client;
pub use manifest::*;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME: usize = 64 * 1024;
