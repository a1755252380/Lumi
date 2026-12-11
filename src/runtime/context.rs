use std::path::Path;

use lumi_core::{config::AppConfig, event::LumiEvent};
use windows::Win32::Foundation::HWND;

use crate::host::EventSink;

/// Shared host context passed to every `ProviderModule` and `FeatureModule`.
#[allow(dead_code)]
pub struct RuntimeContext<'a> {
    pub host: HWND,
    pub config: &'a AppConfig,
    pub config_path: &'a Path,
    pub events: &'a EventSink,
}

#[allow(dead_code)]
impl<'a> RuntimeContext<'a> {
    pub fn emit(&self, event: LumiEvent) {
        self.events.send(event);
    }

    pub fn ui_thread(&self) -> u32 {
        self.events.thread
    }
}
