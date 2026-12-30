use std::{io, path::Path};
use lumi_core::config::{AppConfig, ConfigResult, IslandPanelSlot, QuotaSource, StandbyIcon};
use crate::pages::{AudioDeviceEntry, Control, DOCK_TAB, TABS, reset_tab, reset_taskbar_section};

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
    TaskbarText { tab: usize, row: usize, value: String },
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
    Material(materials::Delta),
    SettingsBackgroundImage(String),
    SettingsAccent(usize),
    Appearance(usize, usize),
    DesktopEdit {
        widgets: Box<lumi_core::config::DesktopWidgets>,
        extras: Option<Box<(crate::widget_edit::WidgetExtras, crate::widget_edit::WidgetExtras)>>,
        theme_delta: Option<materials::Delta>,
    },
    ToggleQuickWidget { kind: usize, on: bool },
    DailyCountdown {
        items: Vec<lumi_core::desktop_layout::CountdownItem>,
        active_index: usize,
    },
    DailyTodos {
        todos: Vec<lumi_core::desktop_layout::Todo>,
        hide_done: bool,
    },
    DailyWidgetToggle { kind: usize, on: bool },
    DailyEnableWidgets,
    DailyClipboard(bool),
    ToggleOsdTakeover(bool),
    SpectrumColor([u8; 3]),
    LyricsOffset(i32),
    LyricsResetLayout,
    AddQuotaSource(QuotaSource),
    RemoveQuotaSource(usize),
    Weather(lumi_core::config::Weather),
    BubbleAi(lumi_core::config::BubbleAi),
    Companion(lumi_core::config::CompanionPreferences),
    Personas(lumi_core::persona::Library),
    SharePersonaBinding(bool),
    ResetSection(usize, usize),
    MailRules(Vec<String>, Vec<String>),
    AiProfile(String, lumi_core::config::BubbleAiProviderProfile),
    SetStorageDir {
        kind: lumi_core::storage_paths::StorageKind,
        path: String,
    },
    SetPluginHotkey {
        key: String,
        value: Option<String>,
    },
    Reset(usize),
    ResetTaskbarSection(usize),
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
        matches!(self.change, Change::ResetSection(..) | Change::Reset(_) | Change::ResetTaskbarSection(_) | Change::ResetAll)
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
            Change::TaskbarText { tab, row, ref value } => {
                if let Control::TaskbarText(binding) = &TABS[tab].rows[row].control {
                    binding.write(config, dock, value.clone());
                }
            }
            Change::Toggle { tab, row, on } => {
                if let Control::Toggle(binding) = &TABS[tab].rows[row].control {
                    binding.write(config, dock, on);
                    // 在 Dock 页单独开启「实时背景毛玻璃」时同步开启全局毛玻璃总开关，避免双开关阻断生效。
                    if tab == DOCK_TAB && on && TABS[tab].rows[row].title == "实时背景毛玻璃" {
                        config.aesthetics.real_backdrop_blur = true;
                    }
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
                    if tab == crate::pages::LYRICS_TAB
                        && TABS[tab].rows[row].title == "挂载层级"
                        && config.lyrics.layer == "background"
                    {
                        config.lyrics.hover_dodge = false;
                    }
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
            Change::Material(ref delta) => delta.apply(config),
            Change::SettingsBackgroundImage(ref path) => {
                config.general.settings_background_image.clone_from(path);
            }
            Change::SettingsAccent(index) => config.general.settings_accent = SETTINGS_ACCENTS[index].into(),
            Change::Appearance(mode, accent) => {
                config.general.settings_theme = THEMES[mode].into();
                config.general.settings_accent = SETTINGS_ACCENTS[accent].into();
            }
            Change::DesktopEdit { ref widgets, ref extras, ref theme_delta } => {
                if let Some(delta) = theme_delta {
                    delta.apply(config);
                }
                config.widgets.clone_from(widgets);
                if let Some(pair) = extras.as_deref() {
                    let _ = crate::widget_edit::merge_extras(&pair.0, &pair.1, config);
                }
            }
            Change::ToggleQuickWidget { kind, on } => {
                if kind == lumi_core::desktop_layout::COUNT {
                    config.widgets.enabled = on;
                } else if kind == lumi_core::desktop_layout::COUNT + 1 {
                    config.widgets.ambient = on;
                } else {
                    config.widgets.toggle(kind, on);
                }
            }
            Change::DailyCountdown { ref items, active_index } => {
                config.widgets.countdown_items = items.clone();
                config.widgets.countdown_active_index = active_index;
                config.widgets.sync_active_countdown_fields();
            }
            Change::DailyTodos { ref todos, hide_done } => {
                config.widgets.todos = todos.clone();
                config.widgets.cards[7].hide_done = hide_done;
            }
            Change::DailyWidgetToggle { kind, on } => {
                config.widgets.toggle(kind, on);
                if on && !config.widgets.enabled {
                    config.widgets.enabled = true;
                }
            }
            Change::DailyEnableWidgets => {
                config.widgets.enabled = true;
            }
            Change::DailyClipboard(on) => {
                config.clipboard.enabled = on;
            }
            Change::ToggleOsdTakeover(on) => {
                config.aesthetics.osd_takeover_volume_brightness = on;
            }
            Change::SpectrumColor(rgb) => {
                config.visualizer.color_rgb = Some(rgb);
                config.visualizer.sync_album_color = false;
            }
            Change::LyricsOffset(delta) => {
                config.lyrics.offset_ms = (config.lyrics.offset_ms + delta).clamp(-10_000, 10_000);
            }
            Change::LyricsResetLayout => {
                config.lyrics.reset_default_layout();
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
            Change::BubbleAi(ref bubble_ai) => {
                // 渠道自动保存和人格编辑可并发，重放旧渠道编辑时保留最新人格。
                let library = std::mem::take(config.personas_mut());
                config.island.bubble_ai = bubble_ai.clone();
                *config.personas_mut() = library;
            }
            Change::Companion(ref prefs) => config.island.companion_preferences = prefs.clone(),
            Change::Personas(ref library) => {
                config.island.companion_preferences.personal_minutes.retain(|id, _| {
                    library.custom.contains_key(id) || lumi_core::persona::presets().contains_key(id)
                });
                config.island.companion_preferences.temperaments.retain(|id, _| {
                    id.is_empty() || library.custom.contains_key(id) || lumi_core::persona::presets().contains_key(id)
                });
                *config.personas_mut() = library.clone();
            }
            Change::SharePersonaBinding(enabled) => {
                config.plugins.share_persona_binding = enabled;
            }
            Change::ResetSection(tab, section) => crate::pages::reset_section(tab, section, config),
            Change::MailRules(ref senders, ref keywords) => {
                config.mail.ignored_senders.clone_from(senders);
                config.mail.custom_otp_keywords.clone_from(keywords);
            }
            Change::AiProfile(ref id, ref profile) => {
                let ai = &mut config.island.bubble_ai;
                ai.ensure_migrated();
                let entry = ai.profiles.entry(id.clone()).or_default();
                if entry.base_url != profile.base_url || entry.api_key != profile.api_key {
                    entry.cached_models.clear();
                }
                entry.model.clone_from(&profile.model);
                entry.api_key.clone_from(&profile.api_key);
                entry.base_url.clone_from(&profile.base_url);
            }
            Change::SetStorageDir { kind, ref path } => {
                use lumi_core::storage_paths::StorageKind;
                let trimmed = path.trim().to_string();
                match kind {
                    StorageKind::Data => {}
                    StorageKind::Download => config.storage.download_dir = trimmed,
                    StorageKind::Cache => config.storage.cache_dir = trimmed,
                    StorageKind::Models => config.storage.models_dir = trimmed,
                }
                lumi_core::storage_paths::invalidate_storage_cache();
            }
            Change::SetPluginHotkey { ref key, ref value } => {
                match value {
                    Some(binding) => {
                        config.general.plugin_hotkeys.insert(key.clone(), binding.clone());
                    }
                    None => {
                        config.general.plugin_hotkeys.remove(key);
                    }
                }
            }
            Change::Reset(tab) => reset_tab(tab, config, dock),
            Change::ResetTaskbarSection(section) => reset_taskbar_section(section, config),
            Change::ResetAll => {
                // 主配置复位仅覆盖界面列出的模块；账号、扩展和 Dock 有独立的管理入口。
                let defaults = AppConfig::default();
                let mut services = std::mem::take(&mut config.island.bubble_ai);
                services.personas.active.clear();
                services.skill_md_path.clear();
                services.l2_enabled = false;
                services.l3_enabled = false;
                services.low_watermark = defaults.island.bubble_ai.low_watermark;
                services.refill_cooldown_hours = defaults.island.bubble_ai.refill_cooldown_hours;
                config.island = defaults.island;
                config.island.bubble_ai = services;
                config.visualizer = defaults.visualizer;
                config.taskbar = defaults.taskbar;
                config.general = defaults.general;
            }
        }
    }
}


#[path = "materials.rs"]
pub mod materials;

pub const THEMES: [&str; 3] = ["system", "light", "dark"];
pub const SETTINGS_ACCENTS: [&str; 4] = ["violet", "blue", "green", "amber"];

/// Keeps unsaved changes replayable when the resident app or another editor saves.
#[derive(Clone)]
pub struct ConfigFile {
    pub config: AppConfig,
    persisted: AppConfig,
    edits: Vec<Edit>,
}

impl ConfigFile {
    pub fn new(config: AppConfig) -> Self {
        Self { persisted: config.clone(), config, edits: Vec::new() }
    }

    pub fn pending_count(&self) -> usize {
        self.edits.len()
    }

    /// 后台提交期间到达的编辑仍按原顺序重放，不覆盖其他模块的后续修改。
    pub fn finish_commit(&mut self, saved: Self, submitted: usize) {
        let pending = self.edits.split_off(submitted.min(self.edits.len()));
        *self = saved;
        for edit in pending {
            self.update(edit);
        }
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
        let _guard = crate::widget_edit::write_guard(path)?;
        let changed = match AppConfig::load(path) {
            Ok(disk) => {
                // 先按字段检查冲突，再重放其他模块编辑，避免整份草稿覆盖并发修改。
                let desktop_edit = self
                    .edits
                    .iter()
                    .find_map(|e| match &e.change {
                        Change::DesktopEdit { widgets, extras, theme_delta } => {
                            Some((widgets, extras, theme_delta))
                        }
                        _ => None,
                    });
                let pending_theme_delta = desktop_edit.and_then(|(_, _, d)| d.clone());
                let merged_widgets = if desktop_edit.is_some() {
                    Some(crate::widget_edit::merge(
                        &self.persisted.widgets,
                        &self.config.widgets,
                        &disk.widgets,
                    )?)
                } else {
                    None
                };
                let pending_extras = desktop_edit.and_then(|(_, ex, _)| ex.as_deref().cloned());
                if self.edits.iter().any(|edit| matches!(edit.change, Change::Material(_)))
                    || pending_theme_delta.is_some()
                {
                    let mut latest = disk.clone();
                    for edit in &self.edits {
                        match &edit.change {
                            Change::Material(delta) if !delta.matches(&latest) => {
                                return Err("主题相关设置已被修改，请刷新后重试".into());
                            }
                            Change::DesktopEdit { theme_delta: Some(delta), .. }
                                if !delta.matches(&latest) =>
                            {
                                return Err("主题相关设置已被修改，请刷新后重试".into());
                            }
                            _ => {}
                        }
                        edit.apply(&mut latest);
                    }
                }
                let changed = self.accept_external(disk);
                if let Some(delta) = pending_theme_delta {
                    delta.apply(&mut self.config);
                }
                if let Some(merged) = merged_widgets {
                    self.config.widgets = merged;
                }
                if let Some((base_ex, draft_ex)) = pending_extras {
                    crate::widget_edit::merge_extras(&base_ex, &draft_ex, &mut self.config)?;
                }
                changed
            }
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
    fn bubble_reset_preserves_other_visible_tabs() {
        let mut config = AppConfig::default();
        config.island.style = "pill".into();
        config.island.expanded_slots.clear();
        config.island.robot_companionship = !config.island.robot_companionship;
        let expected = config.clone();
        config.island.robot_bubbles = !config.island.robot_bubbles;
        Edit::new(&config, 0, Change::ResetSection(1, 4)).apply(&mut config);
        assert_eq!(config, expected);
    }

    #[test]
    fn profile_edit_keeps_other_channels_and_routes() {
        let mut config = AppConfig::default();
        let id = config.island.bubble_ai.preset().id.to_owned();
        let mut profile = config.island.bubble_ai.active_profile();
        profile.model = "updated".into();
        let edit = Edit::new(&config, 0, Change::AiProfile(id, profile));
        config.island.bubble_ai.routes.live = "other".into();
        edit.apply(&mut config);
        assert_eq!(config.island.bubble_ai.active_profile().model, "updated");
        assert_eq!(config.island.bubble_ai.routes.live, "other");
    }

    #[test]
    fn taskbar_reset_hide_section_restores_hide_buttons_and_keeps_material_preferences() {
        let mut config = AppConfig::default();
        let tab = 3;
        Edit::new(&config, 0, Change::Choice { tab, row: 12, choice: 2 }).apply(&mut config);
        for row in [36, 37, 38] {
            Edit::new(&config, 0, Change::Toggle { tab, row, on: true }).apply(&mut config);
        }
        assert_eq!(config.taskbar.hide_mode, "auto");
        assert!(config.taskbar.hide_widgets && config.taskbar.hide_search && config.taskbar.hide_task_view);
        Edit::new(&config, 0, Change::ResetTaskbarSection(1)).apply(&mut config);
        let t = &config.taskbar;
        assert_eq!(t.hide_mode, "system");
        assert!(!t.hide_widgets && !t.hide_search && !t.hide_task_view);
        assert_eq!(t.desktop_mode, "clear");
    }

    #[test]
    fn scoped_theme_apply_and_undo_preserve_layout_and_widget_switches() {
        let mut config = AppConfig::default();
        config.taskbar.desktop_mode = "acrylic".into();
        config.widgets.enabled = false;
        config.widgets.clock_enabled = false;
        let before_theme = config.general.settings_theme.clone();
        let draft = materials::Draft {
            preset: Some("cyber_neon".into()),
            scope: lumi_core::theme_bundle::ThemeApplyScope {
                app: true,
                island: false,
                dock: true,
                widget: false,
                atmosphere: false,
                taskbar_appearance: false,
                apply_layout: false,
                apply_hide_desktop_icons: false,
            },
            ..Default::default()
        };
        let mut delta = materials::Delta::between(&config, &draft.preview(&config), false);
        Edit::new(&config, 0, Change::Material(delta.clone())).apply(&mut config);

        assert_eq!(config.general.settings_theme, "dark");
        assert_eq!(config.island.material_skin, "default");
        assert_eq!(config.taskbar.desktop_mode, "acrylic");
        assert!(!config.widgets.enabled);

        delta.reverse = true;
        Edit::new(&config, 0, Change::Material(delta)).apply(&mut config);
        assert_eq!(config.general.settings_theme, before_theme);

        Edit::new(&config, 0, Change::ToggleQuickWidget { kind: 0, on: true }).apply(&mut config);
        assert!(config.widgets.clock_enabled);
        Edit::new(&config, 0, Change::ToggleQuickWidget { kind: 8, on: true }).apply(&mut config);
        assert!(config.widgets.companion_enabled);
        Edit::new(
            &config,
            0,
            Change::ToggleQuickWidget {
                kind: lumi_core::desktop_layout::COUNT,
                on: true,
            },
        )
        .apply(&mut config);
        assert!(config.widgets.enabled && config.widgets.clock_enabled);
        Edit::new(
            &config,
            0,
            Change::ToggleQuickWidget {
                kind: lumi_core::desktop_layout::COUNT + 1,
                on: true,
            },
        )
        .apply(&mut config);
        assert!(config.widgets.ambient);
        Edit::new(&config, 0, Change::ToggleQuickWidget { kind: 0, on: false }).apply(&mut config);
        assert!(config.widgets.enabled && !config.widgets.clock_enabled);
    }

    #[test]
    fn daily_tools_changes_update_widgets_and_clipboard() {
        let mut config = AppConfig::default();
        assert!(!config.widgets.enabled);
        Edit::new(&config, 0, Change::DailyWidgetToggle { kind: 3, on: true }).apply(&mut config);
        assert!(config.widgets.enabled && config.widgets.countdown_enabled);

        let items = vec![
            lumi_core::desktop_layout::CountdownItem {
                title: "发布日".into(),
                target_date: "2027-06-01".into(),
            },
            lumi_core::desktop_layout::CountdownItem {
                title: "周年".into(),
                target_date: "2027-10-01".into(),
            },
        ];
        Edit::new(&config, 0, Change::DailyCountdown { items, active_index: 1 }).apply(&mut config);
        assert_eq!(config.widgets.countdown_title, "周年");
        assert_eq!(config.widgets.countdown_target_date, "2027-10-01");

        let todos = vec![lumi_core::desktop_layout::Todo {
            text: "测试待办".into(),
            done: true,
            ..Default::default()
        }];
        Edit::new(&config, 0, Change::DailyTodos { todos, hide_done: true }).apply(&mut config);
        assert_eq!(config.widgets.todos.len(), 1);
        assert!(config.widgets.cards[7].hide_done);

        Edit::new(&config, 0, Change::DailyClipboard(false)).apply(&mut config);
        assert!(!config.clipboard.enabled);
    }

    #[test]
    fn taskbar_editor_preserves_scheme_after_disable_reload_and_reset() {
        let folder = std::env::temp_dir().join(format!("lumi-taskbar-settings-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("config.toml");
        let mut file = ConfigFile::new(AppConfig::default());
        let tab = 3;
        assert_eq!(TABS[tab].title, "任务栏");
        for change in [
            Change::Toggle { tab, row: 4, on: false },
            Change::Choice { tab, row: 5, choice: 2 },
            Change::TaskbarText { tab, row: 8, value: "code.exe=blur".into() },
            Change::Toggle { tab, row: 9, on: true },
            Change::TaskbarText { tab, row: 10, value: "#123456".into() },
            Change::Slider { tab, row: 11, value: 55 },
            Change::Toggle { tab, row: 0, on: false },
        ] {
            assert!(file.update(Edit::new(&file.config, 0, change)));
        }
        file.flush(&path).unwrap();
        let mut loaded = AppConfig::load(&path).unwrap();
        assert!(!loaded.taskbar.enabled && !loaded.taskbar.smart_scenes);
        assert_eq!(loaded.taskbar.window_mode, "blur");
        assert_eq!(loaded.taskbar.rules, "code.exe=blur");
        assert_eq!(loaded.taskbar.tint_opacity, 55);
        assert_eq!(loaded.taskbar.tint_hex, "#123456");
        assert_eq!(loaded.taskbar, file.config.taskbar);
        reset_tab(tab, &mut loaded, 0);
        assert_eq!(loaded.taskbar, AppConfig::default().taskbar);
        std::fs::remove_dir_all(folder).unwrap();
    }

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
        config.island.bubble_ai.routes.live = "gemini".into();
        config.island.bubble_ai.l3_enabled = true;
        config.general.settings_theme = "dark".into();
        config.quota.enabled = true;
        config.mail.enabled = true;
        config.dock.bars[0].monitor = "DISPLAY2".into();

        Edit::new(&config, 0, Change::ResetAll).apply(&mut config);
        assert_eq!(config.island.bubble_ai.routes.live, "gemini");
        assert!(!config.island.bubble_ai.l3_enabled);
        assert_eq!(config.general.settings_theme, "system");
        assert!(config.quota.enabled);
        assert!(config.mail.enabled);
        assert_eq!(config.dock.bars[0].monitor, "DISPLAY2");
    }

    #[test]
    fn persona_change_survives_restart() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-persona-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = AppConfig::default();
        let mut ai = cfg.island.bubble_ai.clone();
        ai.personas.active = "custom-test".into();
        ai.personas.custom.insert(
            "custom-test".into(),
            lumi_core::persona::presets()["pudding"].clone(),
        );
        let stale_channel = Edit::new(&cfg, 0, Change::BubbleAi(cfg.island.bubble_ai.clone()));
        Edit::new(&cfg, 0, Change::Personas(ai.personas)).apply(&mut cfg);
        stale_channel.apply(&mut cfg);
        Edit::new(&cfg, 0, Change::SharePersonaBinding(true)).apply(&mut cfg);
        cfg.save(&path).unwrap();
        let restored = AppConfig::load(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert!(restored.plugins.share_persona_binding);
        assert_eq!(
            restored.personas().current().unwrap().name,
            "布丁"
        );
    }

    #[test]
    fn appearance_round_trip_preserves_existing_settings() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-appearance-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut cfg = AppConfig::default();
        cfg.general.settings_animations = false;
        cfg.general.autostart = true;
        Edit::new(&cfg, 0, Change::Appearance(2, 3)).apply(&mut cfg);
        cfg.save(&path).unwrap();
        let restored = AppConfig::load(&path).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(restored.general.settings_theme, "dark");
        assert_eq!(restored.general.settings_accent, "amber");
        assert!(!restored.general.settings_animations);
        assert!(restored.general.autostart);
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
