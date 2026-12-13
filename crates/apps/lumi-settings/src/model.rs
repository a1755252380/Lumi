use std::{io, path::Path};
use lumi_core::config::{AppConfig, ConfigResult, IslandPanelSlot, QuotaSource, StandbyIcon};
use crate::pages::{AudioDeviceEntry, Control, DOCK_TAB, TABS, reset_tab};

/// A replayable update to the host configuration.
#[derive(Clone, Debug)]
pub struct Edit {
    dock: Option<DockTarget>,
    change: Change,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum DockTarget {
    Bar(String),
    Empty,
}

#[derive(Clone, Debug)]
pub enum Change {
    Toggle {
        tab: usize,
        row: usize,
        on: bool,
    },
    Slider {
        tab: usize,
        row: usize,
        value: u32,
    },
    Choice {
        tab: usize,
        row: usize,
        choice: usize,
    },
    Hotkey {
        tab: usize,
        row: usize,
        value: String,
    },
    AudioVisibility {
        device: AudioDeviceEntry,
        hidden: bool,
    },
    StandbyIcon { slot: usize, icon: Option<StandbyIcon> },
    IslandSlots(Vec<IslandPanelSlot>),
    StandbySlots { side: usize, icons: Vec<StandbyIcon> },
    DeviceOrder(Vec<String>),
    DockDisplay(Option<String>),
    DockEdgeHint(bool),
    Theme(usize),
    SettingsAccent(usize),
    SettingsAnimations(bool),
    SpectrumColor([u8; 3]),
    AddQuotaSource(QuotaSource),
    RemoveQuotaSource(usize),
    Weather(lumi_core::config::Weather),
    Reset(usize),
    ResetAll,
}

impl Edit {
    pub fn new(config: &AppConfig, dock: usize, change: Change) -> Self {
        let tab = match &change {
            Change::Toggle { tab, .. } | Change::Slider { tab, .. }
            | Change::Choice { tab, .. } | Change::Hotkey { tab, .. }
            | Change::Reset(tab) => Some(*tab),
            Change::DockDisplay(_) | Change::DockEdgeHint(_) => Some(DOCK_TAB),
            _ => None,
        };
        let dock = (tab == Some(DOCK_TAB)).then(|| {
            config.dock.bars.get(dock).map_or(DockTarget::Empty, |bar| DockTarget::Bar(bar.id.clone()))
        });
        Self { dock, change }
    }

    pub fn is_reset(&self) -> bool {
        matches!(self.change, Change::Reset(_) | Change::ResetAll)
    }

    fn slider_key(&self) -> Option<(usize, usize, &Option<DockTarget>)> {
        if let Change::Slider { tab, row, .. } = self.change {
            Some((tab, row, &self.dock))
        } else {
            None
        }
    }

    pub fn apply(&self, config: &mut AppConfig) {
        let dock = match &self.dock {
            Some(DockTarget::Bar(id)) => {
                let Some(index) = config.dock.bars.iter().position(|bar| &bar.id == id) else {
                    return;
                };
                index
            }
            Some(DockTarget::Empty) if !config.dock.bars.is_empty() => return,
            _ => 0,
        };
        match self.change {
            Change::Toggle { tab, row, on } => {
                if let Control::Toggle(binding) = &TABS[tab].rows[row].control {
                    binding.write(config, dock, on);
                }
            }
            Change::Slider { tab, row, value } => {
                if let Control::Slider(slider) = &TABS[tab].rows[row].control {
                    slider.write(config, dock, value);
                }
            }
            Change::Choice { tab, row, choice } => {
                if let Control::Choices(choices) = &TABS[tab].rows[row].control
                    && (choices.enabled)(config, dock, choice)
                {
                    (choices.write)(config, dock, choice);
                }
            }
            Change::Hotkey {
                tab,
                row,
                ref value,
            } => {
                if let Control::Hotkey(binding) = &TABS[tab].rows[row].control {
                    binding.write(config, dock, value.clone());
                }
            }
            Change::AudioVisibility { ref device, hidden } => device.set_hidden(config, hidden),
            Change::DockDisplay(ref device_id) => {
                if let Some(bar) = config.dock.bars.get_mut(dock) {
                    if device_id.is_none() {
                        bar.monitor = "primary".into();
                    }
                    bar.monitor_device_id.clone_from(device_id);
                }
            }
            Change::DockEdgeHint(enabled) => {
                if let Some(bar) = config.dock.bars.get_mut(dock) {
                    bar.edge_hint = enabled;
                }
            }
            Change::StandbyIcon { slot, ref icon } => {
                let slot_icons = &mut config.island.standby_icons[slot];
                match icon {
                    None => slot_icons.clear(),
                    Some(target) => {
                        if let Some(pos) = slot_icons.iter().position(|item| item.same_target(target)) {
                            slot_icons.remove(pos);
                        } else if slot_icons.len() < 6 {
                            slot_icons.push(target.clone());
                        }
                    }
                }
            }
            Change::IslandSlots(ref slots) => config.island.expanded_slots.clone_from(slots),
            Change::StandbySlots { side, ref icons } => config.island.standby_icons[side].clone_from(icons),
            Change::DeviceOrder(ref order) => config.devices.device_order.clone_from(order),
            Change::Theme(index) => config.general.settings_theme = THEMES[index].into(),
            Change::SettingsAccent(index) => config.general.settings_accent = SETTINGS_ACCENTS[index].into(),
            Change::SettingsAnimations(enabled) => config.general.settings_animations = enabled,
            Change::SpectrumColor(rgb) => {
                config.visualizer.color_rgb = Some(rgb);
                config.visualizer.sync_album_color = false;
            }
            Change::AddQuotaSource(ref source) => {
                config.quota.enabled = true;
                config.quota.providers.push(source.clone());
            }
            Change::RemoveQuotaSource(index) => {
                if index < config.quota.providers.len() {
                    config.quota.providers.remove(index);
                }
            }
            Change::Weather(ref weather) => {
                config.weather = weather.clone();
                if weather.show_in_island {
                    config.island.show_overview_tab = true;
                }
            }
            Change::Reset(tab) => reset_tab(tab, config, dock),
            Change::ResetAll => {
                // 主配置复位仅覆盖界面列出的模块；账号、扩展和 Dock 有独立的管理入口。
                let defaults = AppConfig::default();
                config.island = defaults.island;
                config.visualizer = defaults.visualizer;
                config.taskbar = defaults.taskbar;
                config.general = defaults.general;
            }
        }
    }
}


pub const THEMES: [&str; 3] = ["system", "light", "dark"];
pub const SETTINGS_ACCENTS: [&str; 4] = ["violet", "blue", "green", "amber"];

/// Keeps unsaved changes replayable when the resident app or another editor saves.
pub struct ConfigFile {
    pub config: AppConfig,
    persisted: AppConfig,
    edits: Vec<Edit>,
}

impl ConfigFile {
    pub fn new(config: AppConfig) -> Self {
        Self { persisted: config.clone(), config, edits: Vec::new() }
    }

    pub fn update(&mut self, edit: Edit) -> bool {
        let mut updated = self.config.clone();
        edit.apply(&mut updated);
        if updated == self.config {
            return false;
        }
        // Consecutive events from one drag describe a single field edit.
        if edit.slider_key().is_some() && self.edits.last().and_then(Edit::slider_key) == edit.slider_key() {
            self.edits.pop();
        }
        self.edits.push(edit);
        self.config = updated;
        true
    }

    pub fn accept_external(&mut self, disk: AppConfig) -> bool {
        if disk == self.persisted {
            return false;
        }
        let mut merged = disk.clone();
        for edit in &self.edits {
            edit.apply(&mut merged);
        }
        self.persisted = disk;
        let changed = merged != self.config;
        self.config = merged;
        changed
    }

    pub fn flush(&mut self, path: &Path) -> ConfigResult<bool> {
        if self.edits.is_empty() {
            return Ok(false);
        }
        let changed = match AppConfig::load(path) {
            Ok(disk) => self.accept_external(disk),
            Err(error) if error.downcast_ref::<io::Error>().is_some_and(|e| e.kind() == io::ErrorKind::NotFound) => false,
            Err(error) => return Err(error),
        };
        if self.config != self.persisted || !path.exists() {
            self.config.save(path)?;
            self.persisted.clone_from(&self.config);
        }
        self.edits.clear();
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_and_hint_edits_follow_the_dock_id_after_reordering() {
        let mut config = AppConfig::default();
        config.dock.bars.push(lumi_core::config::DockBarConfig {
            id: "side".into(),
            monitor: "DISPLAY2".into(),
            ..Default::default()
        });
        config.dock.bars[0].edge_hint = false;
        let display = Edit::new(&config, 1, Change::DockDisplay(Some("physical-a".into())));
        let hint = Edit::new(&config, 1, Change::DockEdgeHint(true));
        config.dock.bars.swap(0, 1);
        display.apply(&mut config);
        hint.apply(&mut config);

        assert_eq!(config.dock.bars[0].monitor_device_id.as_deref(), Some("physical-a"));
        assert!(config.dock.bars[0].edge_hint);
        assert_eq!(config.dock.bars[1].monitor_device_id, None);
        assert!(!config.dock.bars[1].edge_hint);

        Edit::new(&config, 0, Change::DockDisplay(None)).apply(&mut config);
        assert_eq!(config.dock.bars[0].monitor, "primary");
        assert_eq!(config.dock.bars[0].monitor_device_id, None);
        assert!(config.dock.bars[0].edge_hint);
    }

    #[test]
    fn reset_main_settings_preserves_configured_services_and_dock() {
        let mut config = AppConfig::default();
        config.general.settings_theme = "dark".into();
        config.quota.enabled = true;
        config.mail.enabled = true;
        config.dock.bars[0].monitor = "DISPLAY2".into();

        Edit::new(&config, 0, Change::ResetAll).apply(&mut config);
        assert_eq!(config.general.settings_theme, "system");
        assert!(config.quota.enabled);
        assert!(config.mail.enabled);
        assert_eq!(config.dock.bars[0].monitor, "DISPLAY2");
    }

    #[test]
    fn pending_edits_replay_over_external_changes() {
        let config = AppConfig::default();
        let mut file = ConfigFile::new(config.clone());
        assert!(file.update(Edit::new(&config, 0, Change::Theme(2))));
        assert!(file.accept_external(AppConfig {
            general: lumi_core::config::General { autostart: true, ..config.general },
            ..config
        }));
        assert!(file.config.general.autostart);
        assert_eq!(file.config.general.settings_theme, "dark");
    }
}
