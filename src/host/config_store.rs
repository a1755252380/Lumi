use std::{
    path::Path,
    time::{Duration, Instant},
};

use lumi_core::{
    config::{AppConfig, ConfigResult},
    event::LumiEvent,
    settings_ipc::{SETTINGS_TITLE, UPDATE_DIALOG_TITLE},
};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::KillTimer};

use super::window::{SETTINGS_SAVE_TIMER, set_timer};

pub const SAVE_DELAY: Duration = Duration::from_millis(250);

pub struct ConfigFile {
    pub persisted: AppConfig,
    pub pending: Option<Instant>,
}

impl ConfigFile {
    pub fn reload(&mut self, path: &Path) -> Option<LumiEvent> {
        match AppConfig::load(path) {
            Ok(config) => self.accept_external(config),
            Err(error) => {
                eprintln!("Unable to reload Lumi configuration: {error}");
                None
            }
        }
    }

    pub fn accept_external(&mut self, config: AppConfig) -> Option<LumiEvent> {
        if config == self.persisted {
            return None;
        }
        self.persisted = config.clone();
        self.pending = None;
        Some(LumiEvent::ConfigReloaded(Box::new(config)))
    }

    pub fn schedule(&mut self, host: HWND) -> bool {
        self.pending = Some(Instant::now() + SAVE_DELAY);
        if let Err(error) = set_timer(host, SETTINGS_SAVE_TIMER, SAVE_DELAY.as_millis() as u32) {
            eprintln!("Unable to schedule the settings save: {error}");
            return false;
        }
        true
    }

    pub fn flush(
        &mut self,
        host: HWND,
        path: &Path,
        config: &AppConfig,
    ) -> ConfigResult<Option<LumiEvent>> {
        let _ = unsafe { KillTimer(host, SETTINGS_SAVE_TIMER) };
        if self.pending.is_none() {
            return Ok(None);
        }
        config.save(path)?;
        self.persisted.clone_from(config);
        self.pending = None;
        Ok(None)
    }
}

pub fn open_config_directory(path: &Path) {
    if let Some(directory) = path.parent()
        && let Err(error) = std::process::Command::new("explorer.exe")
            .arg(directory)
            .spawn()
    {
        eprintln!("Unable to open the configuration directory: {error}");
    }
}

pub fn open_settings() {
    super::panels::open_panel(SETTINGS_TITLE, "--settings");
}

pub fn open_update_settings() {
    super::panels::open_panel(SETTINGS_TITLE, "--settings-update");
}

pub fn open_update_dialog() {
    super::panels::open_panel(UPDATE_DIALOG_TITLE, "--update-dialog");
}
