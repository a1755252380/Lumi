mod client;
mod manifest;
#[doc(hidden)]
pub mod pipe;
pub mod rpc;
pub mod data_plugin;
pub mod secrets;
pub mod storage;
pub mod slots;

pub use client::Client;
pub use manifest::*;

pub const PROTOCOL_VERSION: u32 = 1;
pub const MAX_FRAME: usize = 64 * 1024;
