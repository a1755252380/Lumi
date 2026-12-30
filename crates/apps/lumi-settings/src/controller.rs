use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use lumi_audio::{AudioFlow, list_endpoints};
use lumi_core::{
    config::{AppConfig, DockBarConfig},
    display::{Monitor, topology},
    event::{LumiEvent, BatteryReading, DeviceKind, DeviceTransport, WirelessDevice},
    hot_reload,
    hotkey::parse_hotkey,
    settings_ipc::{PREVIEW_END, PREVIEW_ON, PREVIEW_TOGGLE, PREVIEW_UNAVAILABLE},
    storage_paths::{self, StorageKind},
    theme,
};
use lumi_core::config::{IslandPanelSlot, StandbyIcon};
use lumi_devices::{DeviceMonitor, supported_devices};
use slint::{ComponentHandle, Model, ModelRc, Timer, TimerMode, VecModel};

use crate::model::materials;
use crate::{
    DeviceRow, DockDisplayRow, FacePreview, Field, IslandSlotPosition, OptionItem, PluginHotkeyRow, Settings, SettingsCenter, SupportedDeviceRow, Theme,
    WirelessDeviceIcon, WirelessDeviceRow,
    dock_canvas,
    lyrics_canvas::LyricsCanvas,
    model::{Change, ConfigFile, Edit, SETTINGS_ACCENTS, THEMES},
    native::{self, MessageHost},
    pages::{AudioDeviceEntry, Control, DEVICES_ENABLED_ROW, DEVICES_TAB, DOCK_TAB, ISLAND_LOOK_TAB, LYRICS_TAB, MAIL_TAB, PRESETS, QUOTA_TAB, Row, TABS},
    quota::QuotaPreview,
    spectrum_canvas::SpectrumCanvas,
};

thread_local! {
    static EXPRESSION_PREVIEWS: Vec<(&'static str, ModelRc<FacePreview>)> =
        ["日常", "陪伴", "音乐", "工作", "工资", "天气", "系统", "AI", "避让", "游戏", "彩蛋"].into_iter().map(|group| {
            let faces = lumi_core::expressions::FACES.iter().filter(|face| face.group == group)
                .map(|face| FacePreview {
                    name: face.name.into(),
                    artwork: slint::Image::load_from_svg_data(face.svg("#f5f5f7").as_bytes())
                        .unwrap_or_default(),
                }).collect();
            (group, model(faces))
        }).collect();
}

const SAVE_DELAY: Duration = Duration::from_millis(280);
const STATUS_TOAST_DURATION: Duration = Duration::from_millis(2400);
const SPECTRUM_TAB: usize = 2;

fn parse_spectrum_hex(value: &str) -> Option<[u8; 3]> {
    let hex = value.trim();
    let hex = hex.strip_prefix('#').unwrap_or(hex);
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let [_, red, green, blue] = u32::from_str_radix(hex, 16).ok()?.to_be_bytes();
    Some([red, green, blue])
}

#[cfg(test)]
#[test]
fn spectrum_hex_accepts_rgb_and_rejects_invalid_codes() {
    assert_eq!(parse_spectrum_hex("  #0080fF "), Some([0, 128, 255]));
    assert_eq!(parse_spectrum_hex("ABCDEF"), Some([171, 205, 239]));
    for invalid in ["", "#abc", "#12345678", "#12345G", "色彩"] {
        assert_eq!(parse_spectrum_hex(invalid), None);
    }
}

fn dock_display_rows(bar: &DockBarConfig, displays: &[Monitor]) -> (Vec<DockDisplayRow>, String) {
    let bound = bar.monitor_device_id.as_deref();
    let follows_primary = bound.is_none() && bar.monitor.eq_ignore_ascii_case("primary");
    let physical: Vec<_> = displays.iter().flat_map(|monitor| &monitor.physical_displays).collect();
    let mut rows = vec![DockDisplayRow {
        name: "跟随主屏".into(),
        device_id: Default::default(),
        selected: follows_primary,
    }];
    for (index, display) in physical.iter().enumerate() {
        let duplicate_name = physical.iter().any(|other| {
            display.id != other.id && display.name.eq_ignore_ascii_case(&other.name)
        });
        rows.push(DockDisplayRow {
            name: if duplicate_name {
                format!("{}（{}）", display.name, index + 1).into()
            } else {
                display.name.clone().into()
            },
            device_id: display.id.clone().into(),
            selected: bound.is_some_and(|id| display.id.eq_ignore_ascii_case(id)),
        });
    }
    let status = if bound.is_some() && !rows.iter().any(|row| row.selected) {
        if bar.fallback_primary {
            "已绑定的显示器离线，暂时显示在主屏".into()
        } else {
            "已绑定的显示器离线".into()
        }
    } else if bound.is_none() && !follows_primary {
        format!("当前沿用旧配置（{}）", bar.monitor)
    } else {
        String::new()
    };
    (rows, status)
}

fn sync_dock_display_controls(settings: &Settings<'_>, config: &AppConfig, selected_dock: usize) {
    let displays = topology();
    if let Some(bar) = config.dock.bars.get(selected_dock) {
        let (rows, status) = dock_display_rows(bar, &displays);
        if !settings.get_dock_displays().iter().eq(rows.iter().cloned()) {
            settings.set_dock_display_names(model(rows.iter().map(|row| row.name.clone()).collect()));
            settings.set_dock_display_index(rows.iter().position(|row| row.selected).map_or(-1, |i| i as i32));
            settings.set_dock_displays(model(rows));
        }
        settings.set_dock_display_status(status.into());
        settings.set_dock_edge_hint(bar.edge_hint);
    }

    let layout = dock_canvas::build_layout(&config.dock.bars, selected_dock, &displays);
    sync_vec_model(
        settings.get_dock_canvas_screens(),
        layout.screens,
        |next| settings.set_dock_canvas_screens(next),
    );
    sync_vec_model(
        settings.get_dock_canvas_items(),
        layout.items,
        |next| settings.set_dock_canvas_items(next),
    );
    settings.set_dock_global_enabled(config.dock.enabled);
}

/// 为文本输入框生成简洁的 placeholder，避免长说明被截断（完整说明由标题旁问号 Tooltip 承载）。
fn compact_input_placeholder(title: &str, description: &str) -> &'static str {
    match title {
        "API Key" => "输入 API Key",
        "自定义 Base URL（可选）" => "留空使用预设端点",
        "模型名称（可选）" => "留空使用推荐模型",
        "应用与屏幕规则" => "如 code.exe=blur",
        "背景色" | "渐变结束色" => "#RRGGBB",
        "按应用隐藏列表" => "如 code.exe；chrome.exe",
        _ if description.chars().count() <= 14 => "",
        _ => "请输入内容",
    }
}

/// 长度一致时原地更新 `VecModel`，让 Slint 保留节点身份以平滑过渡动画；长度变化时整体替换。
fn sync_vec_model<T: Clone + PartialEq + 'static>(
    current: ModelRc<T>,
    next: Vec<T>,
    replace: impl FnOnce(ModelRc<T>),
) {
    if current.row_count() == next.len()
        && let Some(vec_model) = current.as_any().downcast_ref::<VecModel<T>>()
    {
        for (index, item) in next.into_iter().enumerate() {
            if vec_model.row_data(index).as_ref() != Some(&item) {
                vec_model.set_row_data(index, item);
            }
        }
        return;
    }
    replace(model(next));
}

struct State {
    file: ConfigFile,
    page: usize,
    dock: Option<String>,
    outputs: Vec<AudioDeviceEntry>,
    inputs: Vec<AudioDeviceEntry>,
    wireless_devices: Vec<WirelessDevice>,
    devices_filter: usize,
}

impl State {
    fn dock_index(&self) -> usize {
        self.dock.as_ref().and_then(|id| {
            self.file.config.dock.bars.iter().position(|bar| &bar.id == id)
        }).unwrap_or(0)
    }

    fn standby_icon_options(&self, slot: usize) -> Vec<(String, Option<StandbyIcon>)> {
        let selected = &self.file.config.island.standby_icons[slot];
        let mut options = vec![
            ("无".into(), None),
            ("自动外设".into(), Some(StandbyIcon::AutoDevice)),
            ("AI 额度".into(), Some(StandbyIcon::Quota)),
        ];
        options.extend(self.wireless_devices.iter().map(|device| {
            let label = if device.online { device.name.clone() } else { format!("{}（离线）", device.name) };
            (label, Some(StandbyIcon::Device { id: device.id.clone(), name: device.name.clone() }))
        }));
        for item in selected {
            if let StandbyIcon::Device { id, name } = item
                && !self.wireless_devices.iter().any(|device| &device.id == id)
            {
                options.push((format!("{name}（未连接）"), Some(item.clone())));
            }
        }
        options
    }

    fn field(&self, row: &Row) -> Field {
        let dock = self.dock_index();
        let config = &self.file.config;
        let mut field = Field {
            heading: row.title.into(), description: row.description.into(), ..Field::default()
        };
        match &row.control {
            Control::Toggle(binding) => field.on = *binding.read(config, dock),
            Control::Slider(slider) => {
                field.kind = 1;
                field.value = slider.read(config, dock) as i32;
                field.minimum = slider.min as i32;
                field.maximum = slider.max as i32;
                field.step = slider.step as i32;
                field.unit = slider.unit.into();
                if row.presets {
                    field.presets = model(PRESETS.iter().map(|(_, ms)| *ms as i32).collect());
                }
            }
            Control::Choices(choice) => {
                field.kind = match (self.page, row.title) {
                    (SPECTRUM_TAB, "波形样式") => 7,
                    (SPECTRUM_TAB, "频谱音源") => 11,
                    _ => 2,
                };
                let selected = (choice.selected)(config, dock);
                field.value = selected.map_or(-1, |i| i as i32);
                field.options = model(choice.labels.iter().enumerate().map(|(i, &label)| OptionItem {
                    label: label.into(),
                    enabled: (choice.enabled)(config, dock, i),
                    selected: if field.kind == 11 {
                        config.visualizer.source.split(',').any(|name| name == lumi_core::config::Visualizer::SOURCES[i])
                    } else { selected == Some(i) },
                }).collect());
            }
            Control::StandbyIcon(slot) => {
                let selected = &config.island.standby_icons[*slot];
                let options = self.standby_icon_options(*slot);
                field.kind = 11;
                field.value = -1;
                field.options = model(options.into_iter().map(|(label, icon)| {
                    let is_selected = match &icon {
                        None => selected.is_empty(),
                        Some(target) => selected.iter().any(|item| item.same_target(target)),
                    };
                    OptionItem {
                        label: label.into(),
                        enabled: true,
                        selected: is_selected,
                    }
                }).collect());
            }
            Control::TaskbarText(binding) => {
                field.kind = 12;
                field.key = binding.read(config, dock).as_str().into();
                field.placeholder = compact_input_placeholder(row.title, row.description).into();
            }
            Control::Hotkey(binding) => {
                field.kind = 3;
                field.key = binding.read(config, dock).as_str().into();
            }
            Control::OpenDiagnostics | Control::OpenDeviceAudit => field.kind = 4,
            Control::OpenDataDirectory => {
                field.kind = 4;
                field.description = AppConfig::data_dir().display().to_string().into();
            }
            Control::StorageDirectory(kind) => {
                let paths = config.resolved_storage_paths();
                let (resolved, is_custom, note) = match kind {
                    StorageKind::Data => (
                        paths.data,
                        false,
                        format!("{}（固定路径，可通过 LUMI_DATA_DIR 覆盖）", row.description),
                    ),
                    StorageKind::Download => {
                        let custom = !config.storage.download_dir.trim().is_empty();
                        let tag = if custom { "自定义路径" } else { "默认路径" };
                        (paths.download, custom, format!("{tag} · {}", row.description))
                    }
                    StorageKind::Cache => {
                        let custom = !config.storage.cache_dir.trim().is_empty();
                        let tag = if custom { "自定义路径" } else { "默认路径" };
                        (paths.cache, custom, format!("{tag} · {}", row.description))
                    }
                    StorageKind::Models => {
                        let custom = !config.storage.models_dir.trim().is_empty();
                        let tag = if custom { "自定义路径" } else { "默认跟随下载目录" };
                        (paths.models, custom, format!("{tag} · {}", row.description))
                    }
                };
                field.kind = 13;
                field.key = resolved.display().to_string().into();
                field.placeholder = storage_id(*kind).into();
                field.description = note.into();
                field.on = *kind != StorageKind::Data;
                field.value = i32::from(is_custom);
            }
            Control::ResetAll => field.kind = 5,
            Control::Info => field.kind = 6,
            Control::Section => field.kind = 8,
            Control::ExpressionPreviews(group) => {
                field.kind = 10;
                field.faces = EXPRESSION_PREVIEWS.with(|previews| previews.iter()
                    .find(|(name, _)| name == group)
                    .map(|(_, model)| model.clone()).unwrap_or_default());
            }
        }
        field
    }
}

const HOTKEY_TAB: usize = 15;

pub struct Controller {
    plugin_hotkeys: Arc<std::sync::Mutex<Vec<lumi_plugin_host::PluginHotkeyDecl>>>,
    scanning_hotkeys: Cell<bool>,
    state: RefCell<State>,
    path: PathBuf,
    pub ipc: MessageHost,
    preview: RefCell<Option<SpectrumCanvas>>,
    lyrics_preview: RefCell<Option<LyricsCanvas>>,
    lyrics_wallpaper: RefCell<String>,
    island_preview: RefCell<Option<crate::island_preview::IslandPreview>>,
    start: Instant,
    desktop: RefCell<Option<widget_editor::Session>>,
    desktop_restore: RefCell<Option<(lumi_core::config::DesktopWidgets, lumi_core::config::DesktopWidgets)>>,
    desktop_start: Timer,
    form_timer: Timer,
    save_timer: Timer,
    reload_timer: Timer,
    audio_timer: Timer,
    display_timer: Timer,
    frame_timer: Timer,
    status_timer: Timer,
    pool_context: RefCell<String>,
    ai_model_latencies: RefCell<std::collections::HashMap<String, String>>,
    audio_generation: Arc<AtomicU64>,
    audio_results: AudioDeviceResults,
    device_monitor: RefCell<Option<DeviceMonitor>>,
    device_results: Arc<std::sync::Mutex<Option<Vec<WirelessDevice>>>>,
    quota: RefCell<QuotaPreview>,
    weather: crate::weather::WeatherSettings,
    material_draft: RefCell<materials::Draft>,
    theme_undo: RefCell<Option<materials::Delta>>,
    material_pending: RefCell<Option<materials::Delta>>,
    bundle_timer: Timer,
    bg_timer: Rc<Timer>,
    bg_loaded_path: Rc<RefCell<String>>,
    bg_generation: Arc<AtomicU64>,
    pending_storage: RefCell<Option<PendingStorageChange>>,
    storage_result: Arc<std::sync::Mutex<Option<StorageWorkerResult>>>,
    closed: Cell<bool>,
}

struct PendingStorageChange {
    kind: StorageKind,
    old_path: PathBuf,
    new_path: PathBuf,
    config_value: String,
}

enum StorageWorkerResult {
    Ready {
        kind: StorageKind,
        old_path: PathBuf,
        new_path: PathBuf,
        config_value: String,
        writable: Result<(), String>,
        stats: storage_paths::DirStats,
    },
    Migrated {
        kind: StorageKind,
        config_value: String,
        result: Result<storage_paths::MigrateReport, String>,
    },
}

fn storage_id(kind: StorageKind) -> &'static str {
    match kind {
        StorageKind::Data => "data",
        StorageKind::Download => "download",
        StorageKind::Cache => "cache",
        StorageKind::Models => "models",
    }
}

fn parse_storage_kind(id: &str) -> Option<StorageKind> {
    match id {
        "data" => Some(StorageKind::Data),
        "download" => Some(StorageKind::Download),
        "cache" => Some(StorageKind::Cache),
        "models" => Some(StorageKind::Models),
        _ => None,
    }
}

fn storage_label(kind: StorageKind) -> &'static str {
    match kind {
        StorageKind::Data => "数据目录",
        StorageKind::Download => "下载目录",
        StorageKind::Cache => "缓存目录",
        StorageKind::Models => "模型目录",
    }
}

fn storage_path_for(config: &AppConfig, kind: StorageKind) -> PathBuf {
    let paths = config.resolved_storage_paths();
    match kind {
        StorageKind::Data => paths.data,
        StorageKind::Download => paths.download,
        StorageKind::Cache => paths.cache,
        StorageKind::Models => paths.models,
    }
}

fn storage_default_path_for(config: &AppConfig, kind: StorageKind) -> PathBuf {
    let data = AppConfig::data_dir();
    let paths = config.resolved_storage_paths();
    match kind {
        StorageKind::Data => data,
        StorageKind::Download => storage_paths::default_download_dir(&data),
        StorageKind::Cache => storage_paths::default_cache_dir(&data),
        StorageKind::Models => storage_paths::default_models_dir(&paths.download),
    }
}

const RULE_MODES: [&str; 7] = lumi_core::config::TASKBAR_MATERIAL_MODES;
type AudioDeviceResults =
    Arc<std::sync::Mutex<Option<(u64, Vec<AudioDeviceEntry>, Vec<AudioDeviceEntry>)>>>;

fn edited_rules(taskbar: &lumi_core::config::Taskbar, target: &str, index: i32) -> Result<String, &'static str> {
    let key = target.trim().to_lowercase();
    if key.is_empty() || key.contains([';', '；', '=']) {
        return Err("请输入一个应用文件名或屏幕编号");
    }
    let mut rules = taskbar.validated_rules()?;
    if index == -1 {
        rules.retain(|(name, _)| name != &key);
    } else {
        let mode = RULE_MODES.get(index as usize).ok_or("未知材质")?;
        if let Some((_, value)) = rules.iter_mut().find(|(name, _)| name == &key) {
            *value = (*mode).into();
        } else {
            rules.push((key, (*mode).into()));
        }
    }
    let mut updated = taskbar.clone();
    updated.rules = rules.into_iter().map(|(key, value)| format!("{key}={value}")).collect::<Vec<_>>().join(";");
    updated.validated_rules()?;
    Ok(updated.rules)
}

impl Controller {
    pub fn new(config: AppConfig, path: PathBuf, ipc: MessageHost) -> Rc<Self> {
        let dock = config.dock.bars.first().map(|bar| bar.id.clone());
        let devices_filter = usize::from(!config.devices.show_offline_devices);
        Rc::new(Self {
            plugin_hotkeys: Default::default(),
            scanning_hotkeys: Cell::new(false),
            state: RefCell::new(State {
                file: ConfigFile::new(config), page: ISLAND_LOOK_TAB, dock,
                outputs: Vec::new(), inputs: Vec::new(),
                wireless_devices: Vec::new(),
                devices_filter,
            }),
            path, ipc, preview: RefCell::default(), start: Instant::now(),
            lyrics_preview: RefCell::default(),
            lyrics_wallpaper: RefCell::new("midnight".into()),
            island_preview: RefCell::default(),
            desktop: RefCell::default(),
            desktop_restore: RefCell::default(),
            desktop_start:Timer::default(),
            form_timer: Timer::default(),
            save_timer: Timer::default(), reload_timer: Timer::default(),
            audio_timer: Timer::default(), frame_timer: Timer::default(),
            display_timer: Timer::default(),
            status_timer: Timer::default(),
            pool_context: RefCell::default(),
            ai_model_latencies: RefCell::default(),
            audio_generation: Arc::new(AtomicU64::new(0)),
            audio_results: Arc::new(std::sync::Mutex::new(None)),
            device_monitor: RefCell::default(),
            device_results: Arc::new(std::sync::Mutex::new(None)),
            quota: RefCell::default(),
            weather: crate::weather::WeatherSettings::default(),
            theme_undo: RefCell::new(None),
            material_draft: RefCell::default(),
            material_pending: RefCell::default(),
            bundle_timer: Timer::default(),
            bg_timer: Rc::new(Timer::default()),
            bg_loaded_path: Rc::new(RefCell::default()),
            bg_generation: Arc::new(AtomicU64::new(0)),
            pending_storage: RefCell::new(None),
            storage_result: Arc::new(std::sync::Mutex::new(None)),
            closed: Cell::new(false),
        })
    }

    fn begin_storage_change(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        kind: StorageKind,
        old_path: PathBuf,
        new_path: PathBuf,
        config_value: String,
    ) {
        let label = storage_label(kind);
        if storage_paths::same_directory(&old_path, &new_path) {
            self.status(ui, &format!("{label}未变更。"));
            return;
        }
        let weak_ui = ui.as_weak();
        let slot = Arc::clone(&self.storage_result);
        std::thread::spawn(move || {
            let writable = storage_paths::probe_writable(&new_path).map_err(|e| e.to_string());
            let stats = storage_paths::dir_stats(&old_path);
            if let Ok(mut guard) = slot.lock() {
                *guard = Some(StorageWorkerResult::Ready {
                    kind,
                    old_path,
                    new_path,
                    config_value,
                    writable,
                    stats,
                });
            }
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = weak_ui.upgrade() {
                    ui.global::<Settings>().invoke_action("storage-worker-done".into());
                }
            });
        });
    }

    pub fn bind(self: &Rc<Self>, ui: &SettingsCenter) {
        crate::mail::bind(ui);
        let settings = ui.global::<Settings>();
        settings.set_navigation(model(TABS.iter().map(|tab| tab.nav.into()).collect()));
        settings.set_supported_devices(model(
            supported_devices()
                .into_iter()
                .map(|item| SupportedDeviceRow {
                    name: item.name.into(),
                    category: item.category.into(),
                    identifier: item.identifier.into(),
                    protocol: item.protocol.into(),
                })
                .collect(),
        ));
        self.render(ui);
        self.refresh_audio(ui);
        self.sync_device_monitor(ui);
        self.sync_frame_timer(ui);

        let ctl = Rc::downgrade(self);
        settings.on_island_preview_input(move |event, x, y| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(preview) = ctl.island_preview.borrow_mut().as_mut()
            {
                preview.input(&ctl.state.borrow().file.config, event.as_str(), x, y);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_navigate(move |page| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(page) = usize::try_from(page)
                && page < TABS.len()
            {
                if page != ctl.state.borrow().page {
                    ctl.material_draft.take();
                    ui.global::<Settings>().set_comparing(false);
                }
                ctl.frame_timer.stop();
                *ctl.island_preview.borrow_mut() = None;
                let settings = ui.global::<Settings>();
                settings.set_island_preview_image(Default::default());
                settings.set_island_preview_error(Default::default());
                if page != SPECTRUM_TAB {
                    *ctl.preview.borrow_mut() = None;
                    ui.global::<Settings>().set_spectrum_image(Default::default());
                }
                if page != LYRICS_TAB {
                    *ctl.lyrics_preview.borrow_mut() = None;
                    ui.global::<Settings>().set_lyrics_image(Default::default());
                }
                ctl.state.borrow_mut().page = page;
                if page == HOTKEY_TAB || page == crate::pages::AUDIO_TAB {
                    ctl.refresh_plugin_hotkeys(&ui);
                }
                let extensions = ui.global::<crate::Extensions>();
                if !extensions.get_feature_id().is_empty() {
                    extensions.invoke_request("close".into(), "".into());
                    extensions.set_active_plugin(Default::default());
                }
                extensions.set_feature_id("".into());
                extensions.set_feature_error("".into());
                ctl.render(&ui);
                if page == MAIL_TAB {
                    ui.global::<Settings>().invoke_refresh_mail();
                } else if page == crate::pages::EXTENSIONS_TAB {
                    extensions.invoke_request("close".into(), "".into());
                    let operation = if extensions.get_active_tab() == 1 { "store_list" } else { "list" };
                    extensions.invoke_request(operation.into(), "".into());
                } else if page == crate::pages::CHAT_TAB {
                    ui.global::<crate::ChatState>().invoke_action("reload".into());
                }
                ctl.sync_frame_timer(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_edit(move |row, value| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(row) = usize::try_from(row)
                && let Ok(value) = usize::try_from(value)
            {
                ctl.edit_control(&ui, row, value);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_edit_island_slot(move |track, index, operation| {
            if let (Some(ctl), Some(ui), Ok(index)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(index)) {
                ctl.edit_island_slot(&ui, track, index, operation);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_move_island_slot(move |track, from, to| {
            if let (Some(ctl), Some(ui), Ok(from), Ok(to)) = (
                ctl.upgrade(),
                weak.upgrade(),
                usize::try_from(from),
                usize::try_from(to),
            ) {
                ctl.move_island_slot(&ui, track, from, to);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_taskbar_status(crate::native::taskbar_status);
        settings.on_taskbar_rule(move |target, mode| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return false };
            let tab = ctl.state.borrow().page;
            if tab != 3 { return false; }
            let result = edited_rules(&ctl.state.borrow().file.config.taskbar, &target, mode);
            match result {
                Ok(value) => {
                    ctl.apply(&ui, Change::TaskbarText { tab, row: 8, value });
                    true
                }
                Err(error) => {
                    ctl.status(&ui, error);
                    false
                }
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_reset_section(move |section| {
            if let (Some(ctl), Some(ui), Ok(section)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(section)) {
                let page = ctl.state.borrow().page;
                ctl.apply(&ui, Change::ResetSection(page, section));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_reset_taskbar_section(move |section| {
            if let (Some(ctl), Some(ui), Ok(section)) =
                (ctl.upgrade(), weak.upgrade(), usize::try_from(section))
            {
                ctl.apply(&ui, Change::ResetTaskbarSection(section));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_taskbar_text(move |row, value| {
            let (Some(ctl), Some(ui), Ok(row)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(row)) else { return };
            let tab = ctl.state.borrow().page;
            let Some(Control::TaskbarText(binding)) = TABS[tab].rows.get(row).map(|r| &r.control) else { return };
            let value = value.trim().to_string();
            let mut candidate = ctl.state.borrow().file.config.clone();
            binding.write(&mut candidate, 0, value.clone());
            if let Err(error) = candidate.taskbar.validated_rules() {
                ctl.status(&ui, error);
                return;
            }
            ctl.apply(&ui, Change::TaskbarText { tab, row, value });
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_record_hotkey(move |row, value| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(row) = usize::try_from(row)
            {
                ctl.record_hotkey(&ui, row, value.as_str());
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_record_plugin_hotkey(move |key, value| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.record_plugin_hotkey(&ui, key.as_str(), value.as_str());
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_reset_plugin_hotkey(move |key| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.reset_plugin_hotkey(&ui, key.as_str());
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_clear_plugin_hotkey(move |key| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.clear_plugin_hotkey(&ui, key.as_str());
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_change_device(move |output, index, shown| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(index) = usize::try_from(index)
            {
                let device = {
                    let state = ctl.state.borrow();
                    let devices = if output { &state.outputs } else { &state.inputs };
                    devices.get(index).cloned()
                };
                if let Some(device) = device {
                    ctl.apply(&ui, Change::AudioVisibility { device, hidden: !shown });
                }
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_set_devices_filter(move |filter| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.state.borrow_mut().devices_filter = usize::from(filter != 0);
                ctl.sync_device_models(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_move_wireless_device(move |from, to| {
            if let (Some(ctl), Some(ui), Ok(from), Ok(to)) = (
                ctl.upgrade(),
                weak.upgrade(),
                usize::try_from(from),
                usize::try_from(to),
            ) {
                ctl.move_wireless_device(&ui, from, to);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_select_dock(move |index| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(index) = usize::try_from(index)
            {
                let mut state = ctl.state.borrow_mut();
                if let Some(bar) = state.file.config.dock.bars.get(index) {
                    state.dock = Some(bar.id.clone());
                }
                drop(state);
                ctl.render(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_select_dock_display(move |id| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let id = (!id.is_empty()).then(|| id.to_string());
                ctl.apply(&ui, Change::DockDisplay(id));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_toggle_dock_edge_hint(move |enabled| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::DockEdgeHint(enabled));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_change_theme(move |index| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(index) = usize::try_from(index)
                && index < THEMES.len()
            {
                if ctl.theme_undo.borrow().as_ref().is_some_and(|d| !d.local)
                    && ui.global::<Settings>().get_theme_mode() != index as i32 {
                    ctl.theme_undo.take();
                }
                ctl.apply(&ui, Change::Theme(index));
                ctl.sync_frame_timer(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_change_accent(move |index| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(index) = usize::try_from(index)
                && index < SETTINGS_ACCENTS.len()
            {
                ctl.apply(&ui, Change::SettingsAccent(index));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_apply_appearance(move |mode, accent| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && (mode as usize) < THEMES.len()
                && (accent as usize) < SETTINGS_ACCENTS.len()
            {
                // 同一份草稿一次提交，避免两次渲染和中间配置落盘。
                ctl.submit_form(&ui, Change::Appearance(mode as usize, accent as usize), forms::Form::Appearance);
            }
        });

        self.bind_materials(ui);

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        self.bind_desktop(ui);
        settings.on_toggle_quick_widget(move |kind, on| {
            if let (Some(ctl), Some(ui), Ok(kind)) =
                (ctl.upgrade(), weak.upgrade(), usize::try_from(kind))
            {
                ctl.submit_form(
                    &ui,
                    Change::ToggleQuickWidget { kind, on },
                    forms::Form::WidgetSwitch,
                );
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_toggle_osd_takeover(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::ToggleOsdTakeover(on));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_refresh_quota(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.sync_quota(&ui, true);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_refresh_quota_account(move |index| {
            if let (Some(ctl), Some(ui), Ok(index)) =
                (ctl.upgrade(), weak.upgrade(), usize::try_from(index))
            {
                ctl.quota.borrow_mut().refresh_account(index);
                ctl.sync_quota(&ui, false);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_connect_quota(move |provider_idx, label, endpoint, secret, verify| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(idx) = usize::try_from(provider_idx)
            {
                let res = ctl.quota.borrow_mut().start_connect(
                    idx,
                    &label,
                    &endpoint,
                    &secret,
                    verify,
                    ctl.ipc.hwnd.0 as usize,
                );
                match res {
                    Ok(Some(source)) => {
                        ctl.submit_form(&ui, Change::AddQuotaSource(source), forms::Form::Quota);
                        ctl.sync_quota(&ui, false);
                    }
                    Ok(None) => {
                        ctl.sync_quota(&ui, false);
                    }
                    Err(error) => {
                        ctl.status(&ui, &error);
                        ctl.sync_quota(&ui, false);
                    }
                }
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_remove_quota_account(move |index| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && let Ok(index) = usize::try_from(index)
            {
                let removed = ctl
                    .state
                    .borrow()
                    .file
                    .config
                    .quota
                    .providers
                    .get(index)
                    .cloned();
                if let Some(source) = removed {
                    ctl.apply(&ui, Change::RemoveQuotaSource(index));
                    if ctl.flush(&ui) {
                        // 配置保存成功后再清理凭据，避免写入失败时破坏原账号。
                        let cleanup_failed = source.credential.is_some()
                            && std::thread::Builder::new()
                                .name("quota-remove".into())
                                .spawn(move || QuotaPreview::delete_credential(&source))
                                .is_err();
                        ctl.status(&ui, if cleanup_failed {
                            "已移除账号，未能启动凭据清理"
                        } else {
                            "已移除额度账号"
                        });
                    }
                    ctl.sync_quota(&ui, false);
                }
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_action(move |action| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.action(&ui, action.as_str());
            }
        });

        self.bind_weather(ui);
        self.bind_daily_tools(ui);
        self.bind_bubble_ai(ui);

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.window().on_close_requested(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let ext = ui.global::<crate::Extensions>();
                let settings = ui.global::<Settings>();
                let mail_dirty = ctl.state.borrow().page == MAIL_TAB
                    && settings.get_mail_rules_dirty();
                if settings.get_persona_open() && !settings.get_form_busy() && !settings.get_unsaved_open() {
                    settings.invoke_persona_action("request-close".into(), 0);
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                if settings.get_form_busy() || settings.get_quota_connecting() || settings.get_mail_busy()
                    || settings.get_appearance_open() || settings.get_persona_open() || settings.get_history_open() {
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                if settings.get_material_dirty() || ext.get_dirty() || mail_dirty || settings.get_channel_dirty() {
                    ui.invoke_request_close_window();
                    return slint::CloseRequestResponse::KeepWindowShown;
                }
                if !ctl.flush(&ui) { return slint::CloseRequestResponse::KeepWindowShown; }
                ctl.shutdown(&ui);
            }
            slint::CloseRequestResponse::HideWindow
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        self.ipc.set_handler(move |message, value| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.handle_native(&ui, message, value.0)
            } else {
                false
            }
        });
    }

    fn handle_native(self: &Rc<Self>, ui: &SettingsCenter, message: u32, value: usize) -> bool {
        use windows::Win32::UI::WindowsAndMessaging::{
            DBT_DEVNODES_CHANGED, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_SETTINGCHANGE,
            WM_THEMECHANGED,
        };
        match message {
            msg if msg != 0 && msg == self.ipc.chat_face => {
                if ui.global::<crate::Settings>().get_page() == crate::pages::CHAT_TAB as i32
                    && let Some(face) = lumi_core::settings_ipc::ChatFaceSync::unpack(value)
                {
                    crate::chat::render_face(ui.global::<crate::ChatState>(), ui.global::<Theme>().get_dark_mode(), face);
                }
            }
            msg if msg != 0 && msg == self.ipc.open_salary => {
                crate::open_salary_page(ui);
            }
            native::CONFIG_CHANGED => {
                let weak = ui.as_weak();
                let ctl = Rc::downgrade(self);
                self.reload_timer.start(TimerMode::SingleShot, hot_reload::DEBOUNCE, move || {
                    if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                        ctl.reload(&ui);
                    }
                });
            }
            native::AUDIO_CHANGED => {
                let weak = ui.as_weak();
                let ctl = Rc::downgrade(self);
                self.audio_timer.start(TimerMode::SingleShot, Duration::from_millis(80), move || {
                    if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                        ctl.refresh_audio(&ui);
                    }
                });
            }
            native::AUDIO_READY => {
                if !self.closed.get()
                    && let Ok(mut slot) = self.audio_results.lock()
                    && let Some((generation, outputs, inputs)) = slot.take()
                    && generation == self.audio_generation.load(Ordering::SeqCst)
                {
                    {
                        let mut state = self.state.borrow_mut();
                        state.outputs = outputs;
                        state.inputs = inputs;
                    }
                    self.sync_audio_models(ui);
                }
            }
            native::QUOTA_READY if !self.closed.get() => {
                let outcome = self.quota.borrow_mut().poll_connect();
                match outcome {
                    Some(crate::quota::ConnectOutcome::Connected(source, items)) => {
                        if !items.is_empty() {
                            self.quota.borrow_mut().verified(source.clone(), items);
                        }
                        self.submit_form(ui, Change::AddQuotaSource(source), forms::Form::Quota);
                        self.sync_quota(ui, false);
                    }
                    Some(crate::quota::ConnectOutcome::Failed(reason)) => {
                        self.status(ui, &format!("验证失败：{reason}"));
                        self.sync_quota(ui, false);
                    }
                    None => self.sync_quota(ui, false),
                }
            }
            native::DEVICES_CHANGED => {
                if !self.closed.get()
                    && let Ok(mut slot) = self.device_results.lock()
                    && let Some(devices) = slot.take()
                {
                    self.state.borrow_mut().wireless_devices = devices;
                    drop(slot);
                    if self.state.borrow().page == ISLAND_LOOK_TAB {
                        self.render(ui);
                    } else {
                        self.sync_device_models(ui);
                    }
                    if ui.global::<Settings>().get_status().as_str() == "正在扫描蓝牙与 2.4G 外设..." {
                        self.flash_status(ui, "外设状态已更新", Duration::from_millis(1600));
                    }
                }
            }
            msg if msg == WM_DISPLAYCHANGE
                || (msg == WM_DEVICECHANGE && value == DBT_DEVNODES_CHANGED as usize) =>
            {
                if self.closed.get() || self.state.borrow().page != DOCK_TAB {
                    return false;
                }
                let weak = ui.as_weak();
                let ctl = Rc::downgrade(self);
                self.display_timer.start(TimerMode::SingleShot, SAVE_DELAY, move || {
                    if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                        let state = ctl.state.borrow();
                        if state.page == DOCK_TAB {
                            sync_dock_display_controls(
                                &ui.global::<Settings>(),
                                &state.file.config,
                                state.dock_index(),
                            );
                        }
                    }
                });
                return false;
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED => {
                self.sync_theme(ui);
                self.sync_frame_timer(ui);
            }
            msg if msg != 0 && msg == self.ipc.preview_state => {
                ui.global::<Settings>().set_preview_on(value == PREVIEW_ON);
                self.status(ui, if value == PREVIEW_UNAVAILABLE { "请先启用并显示灵动岛，再测试动效。" } else { "" });
            }
            _ => return false,
        }
        true
    }

    fn edit_control(self: &Rc<Self>, ui: &SettingsCenter, row: usize, value: usize) {
        let state = self.state.borrow();
        let tab = state.page;
        let Some(row_data) = TABS[tab].rows.get(row) else { return; };
        let change = match &row_data.control {
            Control::Toggle(_) => {
                if value != 0 {
                    if row_data.title == "AI 后台文案池（L2）"
                        && !state
                            .file
                            .config
                            .island
                            .bubble_ai
                            .is_task_configured(lumi_core::config::AiTask::Refill)
                    {
                        drop(state);
                        self.status(ui, "请先在「AI 调度」配置模型与 API Key，再开启 AI 补货");
                        return;
                    }
                    if row_data.title == "稀有节点实时生成（L3）"
                        && !state
                            .file
                            .config
                            .island
                            .bubble_ai
                            .is_task_configured(lumi_core::config::AiTask::Live)
                    {
                        drop(state);
                        self.status(ui, "请先在「AI 调度」配置模型与 API Key，再开启实时生成");
                        return;
                    }
                }
                Change::Toggle { tab, row, on: value != 0 }
            }
            Control::Slider(_) => Change::Slider { tab, row, value: value as u32 },
            Control::Choices(choices) if value < choices.labels.len() => {
                if tab == SPECTRUM_TAB && matches!(row_data.title, "恢复默认布局" | "对齐位置") {
                    let settings = ui.global::<Settings>();
                    settings.set_spectrum_position_revision(settings.get_spectrum_position_revision() + 1);
                }
                Change::Choice { tab, row, choice: value }
            }
            &Control::StandbyIcon(slot) => {
                let Some((_, icon)) = state.standby_icon_options(slot).into_iter().nth(value) else { return };
                Change::StandbyIcon { slot, icon }
            }
            Control::OpenDiagnostics => {
                drop(state);
                self.action(ui, "diagnostics");
                return;
            }
            Control::OpenDeviceAudit => {
                drop(state);
                self.action(ui, "device-audit");
                return;
            }
            Control::OpenDataDirectory => {
                drop(state);
                self.action(ui, "directory");
                return;
            }
            Control::ResetAll => Change::ResetAll,
            _ => return,
        };
        drop(state);
        self.apply(ui, change);
    }

    fn refresh_plugin_hotkeys(&self, ui: &SettingsCenter) {
        if self.scanning_hotkeys.replace(true) {
            return;
        }
        let cache = Arc::clone(&self.plugin_hotkeys);
        let weak = ui.as_weak();
        // 插件宿主的 data_root 与主程序配置目录独立。清单校验及文件查询放到后台。
        std::thread::spawn(move || {
            let decls = std::env::var_os("APPDATA")
                .map(|base| lumi_plugin_host::discover_declared_hotkeys(&PathBuf::from(base).join("Lumi")))
                .unwrap_or_default();
            *cache.lock().unwrap() = decls;
            let _ = weak.upgrade_in_event_loop(|ui| {
                ui.global::<Settings>().invoke_action("hotkeys-loaded".into());
            });
        });
    }

    fn plugin_hotkey_decls(&self) -> Vec<lumi_plugin_host::PluginHotkeyDecl> {
        self.plugin_hotkeys.lock().unwrap().clone()
    }

    fn hotkey_conflict(
        &self,
        modifiers: windows::Win32::UI::Input::KeyboardAndMouse::HOT_KEY_MODIFIERS,
        key: u32,
        exclude_builtin: Option<&crate::pages::Binding<String>>,
        exclude_plugin_key: Option<&str>,
    ) -> bool {
        let state = self.state.borrow();
        let cfg = &state.file.config;
        // 音频页和快捷键页共用字段，以当前配置里的字段身份排除自身，避免依赖显示文案。
        let current = exclude_builtin.map(|binding| binding.read(cfg, state.dock_index()));
        for row in TABS[HOTKEY_TAB].rows {
            if let Control::Hotkey(binding) = &row.control {
                let other = binding.read(cfg, state.dock_index());
                if !current.is_some_and(|field| std::ptr::eq(field, other))
                    && parse_hotkey(other) == Some((modifiers, key))
                {
                    return true;
                }
            }
        }
        let decls = self.plugin_hotkey_decls();
        decls.iter().any(|decl| {
            let full_key = lumi_core::config::General::plugin_hotkey_key(&decl.plugin_id, &decl.hotkey_id);
            if exclude_plugin_key == Some(full_key.as_str()) {
                return false;
            }
            let effective = cfg.general.resolve_plugin_hotkey(&decl.plugin_id, &decl.hotkey_id, &decl.default);
            parse_hotkey(effective) == Some((modifiers, key))
        })
    }

    fn sync_plugin_hotkeys_with_config(&self, ui: &SettingsCenter, cfg: &AppConfig) {
        let settings = ui.global::<Settings>();
        let feature = ui.global::<crate::Extensions>().get_feature_id();
        // 只过滤当前页面的展示行，冲突检测始终使用所有插件声明。
        let decls = self.plugin_hotkey_decls();
        let rows: Vec<PluginHotkeyRow> = decls
            .into_iter()
            .filter(|decl| settings.get_page() as usize != crate::pages::PLUGIN_SETTINGS_TAB
                || decl.plugin_id == feature.as_str())
            .map(|decl| {
                let full_key = lumi_core::config::General::plugin_hotkey_key(&decl.plugin_id, &decl.hotkey_id);
                let is_custom = cfg.general.plugin_hotkeys.contains_key(&full_key);
                let value = cfg
                    .general
                    .resolve_plugin_hotkey(&decl.plugin_id, &decl.hotkey_id, &decl.default)
                    .to_string();
                PluginHotkeyRow {
                    key: full_key.into(),
                    plugin_name: decl.plugin_name.into(),
                    label: decl.label.into(),
                    description: decl.description.into(),
                    value: value.into(),
                    default_value: decl.default.into(),
                    is_custom,
                }
            })
            .collect();
        settings.set_plugin_hotkeys(model(rows));
    }

    fn sync_plugin_hotkeys(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        self.sync_plugin_hotkeys_with_config(ui, &state.file.config);
    }

    fn record_hotkey(self: &Rc<Self>, ui: &SettingsCenter, row: usize, value: &str) {
        let tab = self.state.borrow().page;
        let Some(Control::Hotkey(binding)) = TABS[tab].rows.get(row).map(|row| &row.control) else {
            return;
        };
        let Some((modifiers, key)) = parse_hotkey(value) else {
            self.status(ui, "请选择带 Alt、Ctrl、Shift 或 Win 的字母、数字或 F1–F12 组合键。");
            return;
        };
        if self.scanning_hotkeys.get() {
            self.status(ui, "正在读取插件快捷键，请稍后重试。");
            return;
        }
        if self.hotkey_conflict(modifiers, key, Some(binding), None) {
            self.status(ui, "该组合键已被其他功能或插件占用，请换一个快捷键。");
            return;
        }
        let (prefix, key) = value.rsplit_once('+').expect("validated shortcut");
        let value = format!("{prefix}+{}", key.to_ascii_uppercase());
        self.apply(ui, Change::Hotkey { tab, row, value });
    }

    fn record_plugin_hotkey(self: &Rc<Self>, ui: &SettingsCenter, full_key: &str, value: &str) {
        let Some((modifiers, key)) = parse_hotkey(value) else {
            self.status(ui, "请选择带 Alt、Ctrl、Shift 或 Win 的字母、数字或 F1–F12 组合键。");
            return;
        };
        if self.scanning_hotkeys.get() {
            self.status(ui, "正在读取插件快捷键，请稍后重试。");
            return;
        }
        if self.hotkey_conflict(modifiers, key, None, Some(full_key)) {
            self.status(ui, "该组合键已被其他功能或插件占用，请换一个快捷键。");
            return;
        }
        let (prefix, key) = value.rsplit_once('+').expect("validated shortcut");
        let normalized = format!("{prefix}+{}", key.to_ascii_uppercase());
        self.apply(
            ui,
            Change::SetPluginHotkey {
                key: full_key.to_string(),
                value: Some(normalized),
            },
        );
        self.sync_plugin_hotkeys(ui);
    }

    fn reset_plugin_hotkey(self: &Rc<Self>, ui: &SettingsCenter, full_key: &str) {
        let Some(decl) = self.plugin_hotkey_decls().into_iter().find(|decl| {
            lumi_core::config::General::plugin_hotkey_key(&decl.plugin_id, &decl.hotkey_id) == full_key
        }) else {
            return;
        };
        if let Some((modifiers, key)) = parse_hotkey(&decl.default)
            && self.hotkey_conflict(modifiers, key, None, Some(full_key))
        {
            self.status(ui, "默认快捷键已被占用，请先修改冲突项。");
            return;
        }
        self.apply(
            ui,
            Change::SetPluginHotkey {
                key: full_key.to_string(),
                value: None,
            },
        );
        self.sync_plugin_hotkeys(ui);
        self.status(ui, "已恢复插件快捷键默认设置。");
    }

    fn clear_plugin_hotkey(self: &Rc<Self>, ui: &SettingsCenter, full_key: &str) {
        self.apply(
            ui,
            Change::SetPluginHotkey {
                key: full_key.to_string(),
                value: Some(String::new()),
            },
        );
        self.sync_plugin_hotkeys(ui);
        self.status(ui, "已解绑该插件快捷键。");
    }

    fn apply(self: &Rc<Self>, ui: &SettingsCenter, change: Change) {
        let mut state = self.state.borrow_mut();
        let slider = match &change {
            Change::Slider { tab, row, .. } if *tab != ISLAND_LOOK_TAB => Some(*row),
            _ => None,
        };
        let edit = Edit::new(&state.file.config, state.dock_index(), change);
        let immediate = edit.is_reset();
        let changed = state.file.update(edit);
        drop(state);
        if !changed { return; }

        if self.theme_undo.borrow().as_ref().is_some_and(|undo| !undo.local && !undo.matches(&self.state.borrow().file.config)) {
            self.theme_undo.take();
        }
        self.status(ui, "");
        if let Some(row) = slider {
            let state = self.state.borrow();
            let settings = ui.global::<Settings>();
            let fields = settings.get_fields();
            let updated = state.field(&TABS[state.page].rows[row]);
            if let Some(mut field) = fields.row_data(row) {
                field.value = updated.value;
                fields.set_row_data(row, field);
            }
            self.sync_previews(ui, &state.file.config);
            settings.set_active_theme_modified(
                lumi_core::theme_bundle::is_active_preset_modified(&state.file.config),
            );
            drop(state);
            self.sync_quota(ui, false);
        } else {
            self.render(ui);
        }

        if immediate {
            self.flush(ui);
        } else {
            let ctl = Rc::downgrade(self);
            let weak = ui.as_weak();
            self.save_timer.start(TimerMode::SingleShot, SAVE_DELAY, move || {
                if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                    ctl.flush(&ui);
                }
            });
        }
        if self.state.borrow().page == SPECTRUM_TAB && !self.frame_timer.running() {
            self.draw_spectrum(ui);
        }
        if self.state.borrow().page == LYRICS_TAB && !self.frame_timer.running() {
            self.draw_lyrics(ui);
        }
        self.sync_device_monitor(ui);
    }

    fn edit_island_slot(self: &Rc<Self>, ui: &SettingsCenter, track: i32, index: usize, operation: i32) {
        let state = self.state.borrow();
        if state.page != ISLAND_LOOK_TAB { return; }
        let island = &state.file.config.island;
        let change = match track {
            0 => {
                let mut slots = island.expanded_slot_order();
                let can_add = slots.iter().filter(|&&slot| slot == IslandPanelSlot::Empty).count() < IslandPanelSlot::MAX_EMPTY;
                edit_slot_order(&mut slots, index, operation, IslandPanelSlot::Empty, can_add);
                Change::IslandSlots(slots)
            }
            1 | 2 => {
                let side = (track - 1) as usize;
                let mut icons = island.standby_icons[side].clone();
                let can_add = icons.len() < 6;
                edit_slot_order(&mut icons, index, operation, StandbyIcon::Empty, can_add);
                Change::StandbySlots { side, icons }
            }
            _ => return,
        };
        drop(state);
        self.apply(ui, change);
    }

    fn move_island_slot(self: &Rc<Self>, ui: &SettingsCenter, track: i32, from: usize, to: usize) {
        if from == to {
            return;
        }
        let state = self.state.borrow();
        if state.page != ISLAND_LOOK_TAB {
            return;
        }
        let island = &state.file.config.island;
        let change = match track {
            0 => {
                let mut slots = island.expanded_slot_order();
                if !move_slot_order(&mut slots, from, to) {
                    return;
                }
                Change::IslandSlots(slots)
            }
            1 | 2 => {
                let side = (track - 1) as usize;
                let mut icons = island.standby_icons[side].clone();
                if !move_slot_order(&mut icons, from, to) {
                    return;
                }
                Change::StandbySlots { side, icons }
            }
            _ => return,
        };
        drop(state);
        self.apply(ui, change);
    }

    fn move_wireless_device(self: &Rc<Self>, ui: &SettingsCenter, from: usize, to: usize) {
        if from == to {
            return;
        }
        let next_order = {
            let state = self.state.borrow();
            let mut sorted = state.wireless_devices.clone();
            state.file.config.devices.sort_devices(&mut sorted);
            let visible_ids: Vec<String> = sorted
                .iter()
                .filter(|d| d.online || state.devices_filter == 0)
                .map(|d| d.id.clone())
                .collect();
            let Some(from_id) = visible_ids.get(from) else {
                return;
            };
            let Some(to_id) = visible_ids.get(to) else {
                return;
            };
            reorder_device_ids(
                &state.file.config.devices.device_order,
                &sorted,
                from_id,
                to_id,
            )
        };
        if let Some(order) = next_order {
            self.apply(ui, Change::DeviceOrder(order));
        }
    }

    fn flush(&self, ui: &SettingsCenter) -> bool {
        if ui.global::<Settings>().get_form_busy() { return false; }
        self.save_timer.stop();
        let result = self.state.borrow_mut().file.flush(&self.path);
        ui.global::<Settings>().set_save_failed(result.is_err());
        match result {
            Ok(changed) => {
                if changed { self.render(ui); }
                true
            }
            Err(error) => {
                eprintln!("Unable to save Lumi settings: {error}");
                lumi_core::diag_log::log_event("settings", &format!("save_failed: {error}"));
                self.status(ui, "无法保存设置，请检查配置文件。");
                false
            }
        }
    }

    fn reload(self: &Rc<Self>, ui: &SettingsCenter) {
        if ui.global::<Settings>().get_form_busy() { return; }
        match AppConfig::load(&self.path) {
            Ok(config) => {
                let changed = self.state.borrow_mut().file.accept_external(config);
                if changed {
                    self.render(ui);
                    self.sync_frame_timer(ui);
                    self.sync_device_monitor(ui);
                }
            }
            Err(error) => {
                eprintln!("Unable to reload Lumi settings: {error}");
                self.status(ui, "无法读取外部配置修改。");
            }
        }
    }

    fn update_docks(&self, ui: &SettingsCenter, add: bool) {
        if !self.flush(ui) { return; }
        let result = AppConfig::load(&self.path).and_then(|mut config| {
            let selected = if add {
                Some(config.add_dock_bar(&self.path)?)
            } else {
                let state = self.state.borrow();
                if let Some(id) = state.dock.as_ref() {
                    config.delete_dock_bar(&self.path, id)?;
                }
                config.dock.bars.first().map(|bar| bar.id.clone())
            };
            Ok((config, selected))
        });
        match result {
            Ok((config, dock)) => {
                let mut state = self.state.borrow_mut();
                state.file = ConfigFile::new(config);
                state.dock = dock;
                drop(state);
                self.render(ui);
                self.status(ui, "");
            }
            Err(error) => {
                eprintln!("Unable to update Dock bars: {error}");
                self.status(ui, "无法更新 Dock 栏，请检查配置文件。");
            }
        }
    }

    fn add_desktop_sync_dock(&self, ui: &SettingsCenter) {
        if !self.flush(ui) { return; }
        let result = AppConfig::load(&self.path).and_then(|mut config| {
            let selected = Some(config.add_desktop_sync_dock_bar(&self.path)?);
            Ok((config, selected))
        });
        match result {
            Ok((config, dock)) => {
                let mut state = self.state.borrow_mut();
                state.file = ConfigFile::new(config);
                state.dock = dock;
                drop(state);
                self.render(ui);
                self.flash_status(
                    ui,
                    "已新建右侧自动隐藏的桌面联动 Dock。",
                    Duration::from_millis(2400),
                );
            }
            Err(error) => {
                eprintln!("Unable to create desktop sync Dock bar: {error}");
                self.status(ui, "无法创建桌面联动 Dock 栏，请检查配置文件。");
            }
        }
    }

    fn update_desktop_sync_state(&self, ui: &SettingsCenter, reset_baseline: bool) {
        if !self.flush(ui) { return; }
        let selected = {
            let state = self.state.borrow();
            let bars = &state.file.config.dock.bars;
            state
                .dock
                .as_deref()
                .and_then(|id| bars.iter().find(|bar| bar.id == id))
                .or_else(|| bars.first())
                .cloned()
        };
        let Some(bar) = selected else {
            return;
        };
        let state_path = AppConfig::desktop_sync_state_path(&self.path, &bar.id);
        let result: std::io::Result<()> = (|| {
            if reset_baseline {
                if state_path.exists() {
                    std::fs::remove_file(&state_path)?;
                }
                Ok(())
            } else if let Ok(contents) = std::fs::read_to_string(&state_path)
                && let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&contents)
            {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("ignored".into(), serde_json::Value::Array(Vec::new()));
                }
                let bytes = serde_json::to_vec_pretty(&value)
                    .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
                AppConfig::atomic_write(&state_path, &bytes)
            } else {
                Ok(())
            }
        })();
        match result {
            Ok(()) => {
                // 触碰当前栏配置以触发宿主热重载并立即重新应用桌面状态。
                let _ = AppConfig::save_dock_bar(&self.path, &bar);
                let msg = if reset_baseline {
                    "已重置桌面基线，仅捕获之后新增的桌面项。"
                } else {
                    "已恢复当前桌面联动栏的所有隐藏项。"
                };
                self.flash_status(ui, msg, Duration::from_millis(2400));
            }
            Err(error) => {
                eprintln!("Unable to update desktop sync state: {error}");
                self.status(ui, "无法更新桌面联动状态文件。");
            }
        }
    }

    fn reset_docks(&self, ui: &SettingsCenter) {
        if !self.flush(ui) { return; }
        let result = AppConfig::load(&self.path).and_then(|mut config| {
            config.reset_all_docks(&self.path)?;
            let selected = config.dock.bars.first().map(|bar| bar.id.clone());
            Ok((config, selected))
        });
        match result {
            Ok((config, dock)) => {
                let mut state = self.state.borrow_mut();
                state.file = ConfigFile::new(config);
                state.dock = dock;
                drop(state);
                self.render(ui);
                self.status(ui, "已完全重置所有 Dock 容器。");
            }
            Err(error) => {
                eprintln!("Unable to reset Dock bars: {error}");
                self.status(ui, "无法重置 Dock 栏，请检查配置文件。");
            }
        }
    }

    fn pin_dock_shortcut(&self, ui: &SettingsCenter, target: &str, label: &str) {
        if !self.flush(ui) { return; }
        let selected_id = self.state.borrow().dock.clone();
        let result = AppConfig::load(&self.path).and_then(|mut config| {
            let index = selected_id
                .as_deref()
                .and_then(|id| config.dock.bars.iter().position(|bar| bar.id == id))
                .unwrap_or(0);
            let Some(bar) = config.dock.bars.get_mut(index) else {
                return Ok((config, None));
            };
            if bar.containers.is_empty() {
                bar.containers
                    .push(lumi_core::config::DockContainerConfig::default());
            }
            let added = bar.containers[0].pin_with_label(target.to_owned(), label.to_owned());
            if added {
                AppConfig::save_dock_bar(&self.path, bar)?;
            }
            Ok((config, Some(added)))
        });
        match result {
            Ok((config, Some(true))) => {
                let mut state = self.state.borrow_mut();
                state.file = ConfigFile::new(config);
                drop(state);
                self.render(ui);
                self.status(ui, &format!("已添加「{label}」到当前 Dock。"));
            }
            Ok((_, Some(false))) => {
                self.status(ui, &format!("当前 Dock 已有「{label}」图标。"));
            }
            Ok((_, None)) => {
                self.status(ui, "请先新增或重置一个 Dock 容器。");
            }
            Err(error) => {
                eprintln!("Unable to pin dock shortcut: {error}");
                self.status(ui, "无法保存 Dock 快捷图标。");
            }
        }
    }

    fn action(self: &Rc<Self>, ui: &SettingsCenter, action: &str) {
        if action == "open-chat" {
            let weak = ui.as_weak();
            std::thread::spawn(move || {
                if native::open_chat().is_err() {
                    let _ = weak.upgrade_in_event_loop(|ui| {
                        ui.global::<Settings>().invoke_notify_status("无法打开陪伴聊天，请重试".into());
                    });
                }
            });
            return;
        }
        match action {
            "drag" => {
                if native::drag_window(ui.window()) {
                    let weak = ui.as_weak();
                    // Windows consumes the mouse release during the native move.
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.window().dispatch_event(slint::platform::WindowEvent::PointerExited);
                        }
                    });
                }
            }
            "minimize" => ui.window().set_minimized(true),
            "maximize" => ui.window().set_maximized(!ui.window().is_maximized()),
            "retry-save" => {
                if self.flush(ui) {
                    self.status(ui, "已保存");
                }
            }
            "close" => {
                if !self.flush(ui) { return; }
                self.shutdown(ui);
                let _ = slint::quit_event_loop();
            }
            url if url.starts_with("open-url:") => {
                let target = &url["open-url:".len()..];
                if !native::open_url(target) {
                    self.status(ui, "无法打开链接，请手动在浏览器访问。");
                }
            }
            "directory" => {
                if !self.path.parent().is_some_and(native::open_path) {
                    self.status(ui, "无法打开配置目录。");
                }
            }
            action if action.starts_with("storage-open:") => {
                if let Some(kind) = parse_storage_kind(&action["storage-open:".len()..]) {
                    let target = storage_path_for(&self.state.borrow().file.config, kind);
                    if std::fs::create_dir_all(&target).is_ok() && native::open_path(&target) {
                        self.status(ui, &format!("已打开{}。", storage_label(kind)));
                    } else {
                        self.status(ui, &format!("无法打开{}：{}", storage_label(kind), target.display()));
                    }
                }
            }
            action if action.starts_with("storage-pick:") => {
                if let Some(kind) = parse_storage_kind(&action["storage-pick:".len()..])
                    && kind != StorageKind::Data
                {
                    let current = storage_path_for(&self.state.borrow().file.config, kind);
                    let title = format!("选择{}", storage_label(kind));
                    if let Some(selected) = native::choose_directory(ui.window(), &title, Some(&current)) {
                        let config_value = selected.to_string_lossy().into_owned();
                        self.begin_storage_change(ui, kind, current, selected, config_value);
                    }
                }
            }
            action if action.starts_with("storage-reset:") => {
                if let Some(kind) = parse_storage_kind(&action["storage-reset:".len()..])
                    && kind != StorageKind::Data
                {
                    let cfg = &self.state.borrow().file.config;
                    let current = storage_path_for(cfg, kind);
                    let default_path = storage_default_path_for(cfg, kind);
                    self.begin_storage_change(ui, kind, current, default_path, String::new());
                }
            }
            "storage-apply-no-migrate" => {
                if let Some(pending) = self.pending_storage.borrow_mut().take() {
                    self.apply(
                        ui,
                        Change::SetStorageDir {
                            kind: pending.kind,
                            path: pending.config_value,
                        },
                    );
                    self.status(
                        ui,
                        &format!("已切换{}至 {}", storage_label(pending.kind), pending.new_path.display()),
                    );
                }
            }
            "storage-migrate" => {
                if let Some(pending) = self.pending_storage.borrow_mut().take() {
                    let weak_ui = ui.as_weak();
                    let slot = Arc::clone(&self.storage_result);
                    let label = storage_label(pending.kind);
                    let old_path = pending.old_path;
                    let new_path = pending.new_path;
                    let config_value = pending.config_value;
                    let kind = pending.kind;
                    self.status(ui, &format!("正在迁移{label}…"));
                    std::thread::spawn(move || {
                        let result = storage_paths::migrate_directory(&old_path, &new_path)
                            .map_err(|e| e.to_string());
                        if let Ok(mut guard) = slot.lock() {
                            *guard = Some(StorageWorkerResult::Migrated {
                                kind,
                                config_value,
                                result,
                            });
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(ui) = weak_ui.upgrade() {
                                ui.global::<Settings>().invoke_action("storage-worker-done".into());
                            }
                        });
                    });
                }
            }
            "plugin-hotkeys-open" => {
                self.sync_plugin_hotkeys(ui);
                self.refresh_plugin_hotkeys(ui);
            }
            "hotkeys-loaded" => {
                self.scanning_hotkeys.set(false);
                if matches!(self.state.borrow().page, HOTKEY_TAB | crate::pages::PLUGIN_SETTINGS_TAB) {
                    self.sync_plugin_hotkeys(ui);
                }
            }
            "storage-worker-done" => {
                let done = self.storage_result.lock().ok().and_then(|mut g| g.take());
                let Some(done) = done else {
                    return;
                };
                match done {
                    StorageWorkerResult::Ready {
                        kind,
                        old_path,
                        new_path,
                        config_value,
                        writable,
                        stats,
                    } => {
                        let label = storage_label(kind);
                        if let Err(err) = writable {
                            self.status(ui, &format!("目标{label}不可写入：{err}"));
                            return;
                        }
                        if stats.files == 0 {
                            self.apply(ui, Change::SetStorageDir { kind, path: config_value });
                            self.status(ui, &format!("已切换{label}至 {}", new_path.display()));
                        } else {
                            let message = format!(
                                "原目录中共有 {} 个文件（{}）。\n是否将其迁移至新目录？\n\n原：{}\n新：{}",
                                stats.files,
                                storage_paths::format_bytes(stats.bytes),
                                old_path.display(),
                                new_path.display()
                            );
                            *self.pending_storage.borrow_mut() = Some(PendingStorageChange {
                                kind,
                                old_path,
                                new_path,
                                config_value,
                            });
                            let settings = ui.global::<Settings>();
                            settings.set_confirm_title(format!("迁移{label}").into());
                            settings.set_confirm_message(message.into());
                            settings.set_confirm_command("storage-migrate".into());
                        }
                    }
                    StorageWorkerResult::Migrated {
                        kind,
                        config_value,
                        result,
                    } => {
                        let label = storage_label(kind);
                        match result {
                            Ok(report) => {
                                self.apply(ui, Change::SetStorageDir { kind, path: config_value });
                                let msg = if report.failed_files > 0 {
                                    format!(
                                        "{label}已切换：迁移 {} 个文件（{}），{} 个文件失败或被占用。",
                                        report.copied_files,
                                        storage_paths::format_bytes(report.copied_bytes),
                                        report.failed_files
                                    )
                                } else {
                                    format!(
                                        "{label}已迁移：{} 个文件（{}）。",
                                        report.copied_files,
                                        storage_paths::format_bytes(report.copied_bytes)
                                    )
                                };
                                self.status(ui, &msg);
                            }
                            Err(err) => {
                                self.status(ui, &format!("{label}迁移失败：{err}"));
                            }
                        }
                    }
                }
            }
            "diagnostics" => crate::diagnostics::open(ui),
            "diagnostics-refresh" => crate::diagnostics::refresh(ui),
            action if action.starts_with("diagnostics-tab:") => {
                crate::diagnostics::select(ui, &action["diagnostics-tab:".len()..]);
            }
            "diagnostics-copy" => {
                if crate::diagnostics::copy(ui) {
                    self.status(ui, "已复制当前日志内容。");
                } else {
                    self.status(ui, "无法复制到剪贴板。");
                }
            }
            "diagnostics-open-dir" => {
                if crate::diagnostics::open_dir(ui) {
                    self.status(ui, "已打开诊断日志目录。");
                } else {
                    self.status(ui, "无法打开诊断日志目录。");
                }
            }
            "device-audit" => crate::device_audit::open(ui),
            "device-audit-refresh" => crate::device_audit::refresh(ui),
            action if action.starts_with("device-audit-tab:") => {
                crate::device_audit::select(ui, &action["device-audit-tab:".len()..]);
            }
            "device-audit-copy" => {
                if crate::device_audit::copy(ui) {
                    self.status(ui, "已复制当前设备占用结果。");
                } else {
                    self.status(ui, "当前没有可复制的设备占用记录。");
                }
            }
            "ext-open-dir" => {
                let directory = AppConfig::data_dir().join("plugins");
                if std::fs::create_dir_all(&directory).is_ok() && native::open_path(&directory) {
                    self.status(ui, "已打开插件目录。");
                } else {
                    self.status(ui, "无法打开插件目录。");
                }
            }
            "ext-local-zip" => {
                let ext = ui.global::<crate::Extensions>();
                if !ext.get_busy()
                    && let Some(path) = native::choose_plugin_package(ui.window())
                {
                    ext.invoke_request(
                        "store_install_local".into(),
                        path.to_string_lossy().as_ref().into(),
                    );
                }
            }
            "ext-pick-dir" => {
                let ext = ui.global::<crate::Extensions>();
                if !ext.get_busy()
                    && let Some(path) = native::choose_plugin_directory(ui.window())
                {
                    ext.invoke_apply_source(3, path.to_string_lossy().as_ref().into());
                }
            }
            "open-inbox" => {
                if let Err(error) = native::open_inbox() {
                    eprintln!("Unable to launch inbox: {error}");
                    self.status(ui, "无法打开收件箱。");
                }
            }
            value if value.starts_with("spectrum-color:") => {
                if let Some(rgb) = parse_spectrum_hex(&value["spectrum-color:".len()..]) {
                    self.apply(ui, Change::SpectrumColor(rgb));
                } else {
                    self.status(ui, "请输入六位 HEX 颜色，例如 #0080FF。");
                }
            }
            value if value.starts_with("lyrics-offset:") => {
                if let Ok(delta) = value["lyrics-offset:".len()..].parse::<i32>() {
                    self.apply(ui, Change::LyricsOffset(delta));
                    let ms = self.state.borrow().file.config.lyrics.offset_ms;
                    let sign = if ms > 0 { "+" } else { "" };
                    self.status(ui, &format!("偏移已调至 {sign}{:.1}s", ms as f32 / 1000.0));
                }
            }
            "lyrics-reset-layout" => {
                self.apply(ui, Change::LyricsResetLayout);
                self.status(ui, "已恢复默认布局（保留样式、字号与译文）");
            }
            value if value.starts_with("lyrics-wallpaper:") => {
                let wp = &value["lyrics-wallpaper:".len()..];
                if matches!(wp, "midnight" | "daylight" | "twilight" | "mist") {
                    *self.lyrics_wallpaper.borrow_mut() = wp.into();
                    ui.global::<Settings>().set_lyrics_wallpaper(wp.into());
                    self.draw_lyrics(ui);
                }
            }
            "reset-page" => {
                let page = self.state.borrow().page;
                self.apply(ui, Change::Reset(page));
            }
            "add-dock" => self.update_docks(ui, true),
            "add-desktop-sync-dock" => self.add_desktop_sync_dock(ui),
            "delete-dock" => self.update_docks(ui, false),
            "reset-docks" => self.reset_docks(ui),
            "dock-restore-desktop-hidden" => self.update_desktop_sync_state(ui, false),
            "dock-reset-desktop-baseline" => self.update_desktop_sync_state(ui, true),
            "dock-add-computer" => {
                self.pin_dock_shortcut(ui, "shell:MyComputerFolder", "我的电脑");
            }
            "dock-add-recycle-bin" => {
                self.pin_dock_shortcut(ui, "shell:RecycleBinFolder", "回收站");
            }
            "preview" => {
                if !self.ipc.preview(PREVIEW_TOGGLE) {
                    self.status(ui, "未检测到正在运行的 Lumi 主程序。");
                }
            }
            "toggle-devices" => {
                let enabled = self.state.borrow().file.config.devices.enabled;
                self.apply(ui, Change::Toggle {
                    tab: DEVICES_TAB,
                    row: DEVICES_ENABLED_ROW,
                    on: !enabled,
                });
            }
            "scan-devices" => {
                if let Some(monitor) = self.device_monitor.borrow().as_ref() {
                    monitor.refresh();
                    self.flash_status(ui, "正在扫描蓝牙与 2.4G 外设...", Duration::from_millis(2500));
                } else {
                    self.flash_status(ui, "请先开启无线外设监控。", Duration::from_millis(2000));
                }
            }
            _ => {}
        }
    }

    pub fn shutdown(&self, ui: &SettingsCenter) {
        if self.closed.replace(true) { return; }
        self.frame_timer.stop();
        self.reload_timer.stop();
        self.bundle_timer.stop();
        self.bg_timer.stop();
        self.audio_timer.stop();
        self.display_timer.stop();
        self.status_timer.stop();
        self.device_monitor.borrow_mut().take();
        crate::extensions::detach_embedded_panel();
        self.flush(ui);
        self.ipc.preview(PREVIEW_END);
    }

    fn render(&self, ui: &SettingsCenter) {
        let mut state = self.state.borrow_mut();
        let settings = ui.global::<Settings>();
        let dock = state.dock_index();
        state.dock = state.file.config.dock.bars.get(dock).map(|bar| bar.id.clone());
        let config = &state.file.config;
        lumi_core::proxy::set_follow_system(config.general.follow_system_proxy);
        settings.set_follow_system_proxy(config.general.follow_system_proxy);
        let tab = &TABS[state.page];
        let fields = settings.get_fields();
        let same_page = settings.get_page() == state.page as i32
            && fields.row_count() == tab.rows.len();
        settings.set_page(state.page as i32);
        settings.set_heading(tab.title.into());
        settings.set_description(tab.description.into());
        if state.page == 3 {
            let [tr, tg, tb] = parse_spectrum_hex(&state.file.config.taskbar.tint_hex).unwrap_or([0x18, 0x18, 0x18]);
            settings.set_taskbar_tint_color(slint::Color::from_rgb_u8(tr, tg, tb));
            let [gr, gg, gb] = parse_spectrum_hex(&state.file.config.taskbar.gradient_end_hex).unwrap_or([0x2B, 0x4C, 0x7E]);
            settings.set_taskbar_gradient_end_color(slint::Color::from_rgb_u8(gr, gg, gb));
            let rules = state.file.config.taskbar.validated_rules().unwrap_or_default();
            settings.set_taskbar_rules(model(rules.into_iter().filter_map(|(key, value)| {
                Some(crate::TaskbarRule {
                    target: if key.starts_with("display") && !key.ends_with(".exe") { key.to_ascii_uppercase() } else { key }.into(),
                    mode: RULE_MODES.iter().position(|s| *s == value)? as i32,
                })
            }).collect()));
        }
        if same_page {
            for (index, row) in tab.rows.iter().enumerate() {
                let Some(current) = fields.row_data(index) else { continue };
                let mut updated = state.field(row);
                if updated.options.iter().eq(current.options.iter()) {
                    updated.options = current.options.clone();
                }
                if updated.presets.iter().eq(current.presets.iter()) {
                    updated.presets = current.presets.clone();
                }
                if updated != current {
                    fields.set_row_data(index, updated);
                }
            }
        } else {
            let section_offsets = tab.rows.iter().enumerate().filter_map(|(index, row)| {
                matches!(&row.control, Control::Section).then_some(index as i32)
            });
            settings.set_section_offsets(model(section_offsets.collect()));
            settings.set_fields(model(tab.rows.iter().map(|row| state.field(row)).collect()));
        }
        if matches!(state.page, HOTKEY_TAB | crate::pages::PLUGIN_SETTINGS_TAB) {
            self.sync_plugin_hotkeys_with_config(ui, config);
        }
        settings.set_dock(dock as i32);
        if state.page == DOCK_TAB {
            sync_dock_display_controls(&settings, config, dock);
        }
        let dock_labels: Vec<slint::SharedString> = config
            .dock
            .bars
            .iter()
            .enumerate()
            .map(|(i, bar)| {
                if bar.desktop_sync.as_ref().is_some_and(|sync| sync.enabled) {
                    format!("Dock {}（桌面联动）", i + 1).into()
                } else {
                    format!("Dock {}", i + 1).into()
                }
            })
            .collect();
        let current_docks = settings.get_docks();
        let docks_changed = current_docks.row_count() != dock_labels.len()
            || dock_labels
                .iter()
                .enumerate()
                .any(|(i, label)| current_docks.row_data(i).as_ref() != Some(label));
        if docks_changed {
            settings.set_docks(model(dock_labels));
        }
        self.sync_previews(ui, config);
        drop(state);
        self.sync_theme(ui);
        self.sync_audio_models(ui);
        self.sync_device_models(ui);
        self.sync_quota(ui, false);
        self.sync_weather(ui);
        self.sync_daily_tools(ui);
        self.sync_bubble_ai(ui);
    }

    // 编辑、拉取和测试使用临时渠道副本，只有卡片点击才写入默认渠道。
    fn editor_ai(&self, ui: &SettingsCenter) -> lumi_core::config::BubbleAi {
        let mut ai = self.state.borrow().file.config.island.bubble_ai.clone();
        ai.ensure_migrated();
        let id = ui.global::<Settings>().get_channel_id();
        if lumi_core::config::BUBBLE_AI_PRESETS.iter().any(|p| p.id == id.as_str()) {
            ai.provider = id.to_string();
        }
        ai
    }

    fn sync_bubble_ai(&self, ui: &SettingsCenter) {
        let editor = self.editor_ai(ui);
        let state = self.state.borrow();
        let bubble_ai = &state.file.config.island.bubble_ai;
        persona::sync(ui, state.file.config.personas());
        services::sync(ui, &state.file.config.island);
        ui.global::<Settings>().set_share_persona(state.file.config.plugins.share_persona_binding);
        let profile = editor.active_profile();
        let preset = editor.preset();
        let settings = ui.global::<Settings>();

        sync_vec_model(
            settings.get_bubble_ai_providers(),
            crate::bubble_ai_tools::provider_rows(&editor),
            |next| settings.set_bubble_ai_providers(next),
        );
        sync_vec_model(
            settings.get_configured_models(),
            crate::bubble_ai_tools::configured_model_rows(
                bubble_ai,
                &self.ai_model_latencies.borrow(),
            ),
            |next| settings.set_configured_models(next),
        );

        if !settings.get_channel_dirty() {
            settings.set_channel_id(preset.id.into());
            settings.set_saved_api_key(profile.api_key.as_str().into());
            settings.set_saved_url(profile.base_url.as_str().into());
            settings.set_saved_model(profile.model.as_str().into());
            if settings.get_bubble_ai_api_key().as_str() != profile.api_key {
                settings.set_bubble_ai_api_key(profile.api_key.as_str().into());
            }
            if settings.get_bubble_ai_base_url().as_str() != profile.base_url {
                settings.set_bubble_ai_base_url(profile.base_url.as_str().into());
            }
            settings.set_bubble_ai_default_base_url(preset.base_url.into());
            if settings.get_bubble_ai_model_input().as_str() != profile.model {
                settings.set_bubble_ai_model_input(profile.model.as_str().into());
            }

            let (items, selected, custom_open) = crate::bubble_ai_tools::model_dropdown_items(&editor);
            let slint_items: Vec<slint::SharedString> = items.into_iter().map(Into::into).collect();
            sync_vec_model(settings.get_bubble_ai_models(), slint_items, |next| {
                settings.set_bubble_ai_models(next);
            });
            settings.set_bubble_ai_model_index(selected);
            settings.set_bubble_ai_custom_model_open(custom_open);
        }

        // UI 只收取当前人格的结果，其他页面刷新不再同步读取缓存。
        if state.page == ISLAND_LOOK_TAB {
            let style = state.file.config.island.companion_style();
            let context = format!(
                "{style:?}{}",
                bubble_ai.pool_identity("")
            );
            if *self.pool_context.borrow() != context {
                self.pool_context.replace(context.clone());
                settings.set_pool_context(context.clone().into());
                settings.set_bubble_ai_pool_summary("".into());
                settings.set_bubble_ai_pool_rows(model(vec![]));
                let ai = bubble_ai.clone();
                let weak = ui.as_weak();
                std::thread::spawn(move || {
                    let rows = crate::bubble_ai_tools::load_pool_rows(&ai, style);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            let s = ui.global::<Settings>();
                            if s.get_pool_context().as_str() == context {
                                s.set_bubble_ai_pool_summary(
                                    crate::bubble_ai_tools::pool_summary(rows.len()).into(),
                                );
                                s.set_bubble_ai_pool_rows(model(rows));
                            }
                        }
                    });
                });
            }
        }
    }

    fn bind_bubble_ai(self: &Rc<Self>, ui: &SettingsCenter) {
        self.bind_forms(ui);
        self.bind_persona(ui);
        self.bind_services(ui);
        let settings = ui.global::<Settings>();

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_select_provider(move |provider_id| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let settings = ui.global::<Settings>();
            settings.set_channel_id(provider_id);
            settings.set_bubble_ai_status("".into());
            settings.set_bubble_ai_custom_model_open(false);
            ctl.sync_bubble_ai(&ui);
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_toggle_default_model(move |provider_id| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let mut next = ctl.state.borrow().file.config.island.bubble_ai.clone();
            next.ensure_migrated();
            let id = provider_id.as_str();
            if !next.profiles.contains_key(id) {
                return;
            }
            if next.provider.eq_ignore_ascii_case(id) {
                next.provider.clear();
            } else {
                next.provider = id.to_owned();
            }
            ctl.apply(&ui, Change::BubbleAi(next));
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_select_model(move |index| {
            let (Some(ctl), Some(ui), Ok(index)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(index)) else {
                return;
            };
            let next = ctl.editor_ai(&ui);
            let settings = ui.global::<Settings>();
            match crate::bubble_ai_tools::model_selection_for_index(&next, index) {
                crate::bubble_ai_tools::ModelSelection::Value(value) => {
                    settings.set_bubble_ai_custom_model_open(false);
                    settings.set_bubble_ai_model_index(index as i32);
                    settings.set_bubble_ai_model_input(value.into());
                    settings.set_form_error(Default::default());
                }
                crate::bubble_ai_tools::ModelSelection::Custom => {
                    settings.set_bubble_ai_custom_model_open(true);
                    settings.set_bubble_ai_model_index(index as i32);
                }
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_cache_models(move |provider_id, joined| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let models: Vec<String> = joined
                .lines()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .collect();
            let mut next = ctl.state.borrow().file.config.island.bubble_ai.clone();
            next.ensure_migrated();
            next.profiles.entry(provider_id.to_string()).or_default().cached_models = models;
            ctl.apply(&ui, Change::BubbleAi(next));
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_fetch_models(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let settings = ui.global::<Settings>();
            if settings.get_bubble_ai_fetching_models()
                || settings.get_bubble_ai_testing()
                || settings.get_bubble_ai_refilling()
            {
                return;
            }
            let bubble_ai = ctl.editor_ai(&ui);
            let provider_id = bubble_ai.preset().id.to_owned();
            settings.set_bubble_ai_fetching_models(true);
            settings.set_bubble_ai_status("正在拉取当前渠道可用模型列表…".into());
            let weak_cb = weak.clone();
            std::thread::spawn(move || {
                let result = crate::bubble_ai_tools::fetch_models(&bubble_ai);
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_cb.upgrade() {
                        let settings = ui.global::<Settings>();
                        settings.set_bubble_ai_fetching_models(false);
                        match result {
                            Ok(models) => {
                                let count = models.len();
                                let joined = models.join("\n");
                                settings.invoke_bubble_ai_cache_models(provider_id.as_str().into(), joined.as_str().into());
                                let msg = format!("已拉取并缓存 {count} 个模型，可在下拉框中选择");
                                settings.set_bubble_ai_status(msg.as_str().into());
                                settings.invoke_notify_status(msg.as_str().into());
                            }
                            Err(err) => {
                                let msg = format!("拉取模型失败：{err}");
                                settings.set_bubble_ai_status(msg.as_str().into());
                                settings.invoke_notify_status(msg.as_str().into());
                            }
                        }
                    }
                });
            });
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_open_models_doc(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let url = ctl.editor_ai(&ui).preset().models_doc_url;
            if !native::open_url(url) {
                ctl.status(&ui, "未能打开浏览器，请检查系统默认浏览器设置");
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_test(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let settings = ui.global::<Settings>();
            if settings.get_bubble_ai_testing()
                || settings.get_bubble_ai_refilling()
                || settings.get_bubble_ai_fetching_models()
                || settings.get_channel_dirty()
            {
                return;
            }
            let bubble_ai = ctl.editor_ai(&ui);
            let active_id = bubble_ai.preset().id.to_owned();
            settings.set_bubble_ai_testing(true);
            settings.set_bubble_ai_status("正在检查渠道配置…".into());
            let weak_cb = weak.clone();
            // 切换渠道会清空状态，过期的进度和结果均不能覆盖新渠道。
            let task = std::thread::Builder::new().spawn(move || {
                let progress = weak_cb.clone();
                let result = crate::bubble_ai_tools::test_connection(&bubble_ai, move || {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = progress.upgrade() {
                            let settings = ui.global::<Settings>();
                            if !settings.get_bubble_ai_status().is_empty() {
                                settings.set_bubble_ai_status("配置完整，正在请求模型…".into());
                            }
                        }
                    });
                });
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_cb.upgrade() {
                        let settings = ui.global::<Settings>();
                        settings.set_bubble_ai_testing(false);
                        if let Ok(ok_msg) = &result {
                            if let Some(ms) = ok_msg.rsplit('·').next() {
                                let ms = ms.trim();
                                if ms.ends_with("ms") {
                                    settings.invoke_ai_model_latency(
                                        active_id.as_str().into(),
                                        ms.into(),
                                    );
                                }
                            }
                        }
                        if !settings.get_bubble_ai_status().is_empty() {
                            settings.set_bubble_ai_status(result.unwrap_or_else(|err| err).into());
                        }
                    }
                });
            });
            if task.is_err() {
                settings.set_bubble_ai_testing(false);
                settings.set_bubble_ai_status("无法启动测试，请稍后重试".into());
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_ai_model_latency(move |provider_id, latency| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            ctl.ai_model_latencies
                .borrow_mut()
                .insert(provider_id.to_string(), latency.to_string());
            ctl.sync_bubble_ai(&ui);
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_ai_model_test(move |provider_id| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let id = provider_id.as_str().trim().to_owned();
            if id.is_empty() {
                return;
            }
            let mut bubble_ai = ctl.state.borrow().file.config.island.bubble_ai.clone();
            bubble_ai.ensure_migrated();
            bubble_ai.provider = id.clone();
            ctl.status(&ui, "正在测试模型连接…");
            let weak_cb = weak.clone();
            let _ = std::thread::Builder::new().spawn(move || {
                let result = crate::bubble_ai_tools::test_connection(&bubble_ai, || {});
                let _ = slint::invoke_from_event_loop(move || {
                    let Some(ui) = weak_cb.upgrade() else {
                        return;
                    };
                    let settings = ui.global::<Settings>();
                    match result {
                        Ok(ok_msg) => {
                            let ms = ok_msg.rsplit('·').next().unwrap_or("已连通").trim();
                            settings.invoke_ai_model_latency(id.as_str().into(), ms.into());
                            settings.invoke_notify_status(format!("连接正常 · {ms}").into());
                        }
                        Err(err) => {
                            settings.invoke_notify_status(format!("测试失败：{err}").into());
                        }
                    }
                });
            });
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_ai_model_remove(move |provider_id| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let id = provider_id.as_str().trim().to_owned();
            if id.is_empty() {
                return;
            }
            let mut next = ctl.state.borrow().file.config.island.bubble_ai.clone();
            next.ensure_migrated();
            next.profiles.remove(&id);
            ctl.ai_model_latencies.borrow_mut().remove(&id);
            if next.provider.eq_ignore_ascii_case(&id) {
                next.provider.clear();
            }
            ctl.apply(&ui, Change::BubbleAi(next));
            ctl.status(&ui, "已移除渠道配置");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_manual_refill(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let settings = ui.global::<Settings>();
            if settings.get_bubble_ai_testing() || settings.get_bubble_ai_refilling() {
                return;
            }
            let (bubble_ai, style) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.island.bubble_ai.clone(),
                    state.file.config.island.companion_style(),
                )
            };
            if !bubble_ai.is_task_configured(lumi_core::config::AiTask::Refill) {
                let msg = "未配置 AI 模型或 API Key，请先在「AI 调度」完成配置后再补货";
                settings.set_bubble_ai_status(msg.into());
                settings.invoke_notify_status(msg.into());
                return;
            }
            settings.set_bubble_ai_refilling(true);
            settings.set_bubble_ai_status("正在向模型渠道请求 L2 批量补货…".into());
            let weak_cb = weak.clone();
            std::thread::spawn(move || {
                let result = crate::bubble_ai_tools::manual_refill(&bubble_ai, style);
                let rows = crate::bubble_ai_tools::load_pool_rows(&bubble_ai, style);
                let summary = crate::bubble_ai_tools::pool_summary(rows.len());
                let context = format!(
                    "{style:?}{}",
                    bubble_ai.pool_identity("")
                );
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(ui) = weak_cb.upgrade() {
                        let settings = ui.global::<Settings>();
                        settings.set_bubble_ai_refilling(false);
                        if settings.get_pool_context().as_str() != context {
                            settings.set_bubble_ai_status("".into());
                            return;
                        }
                        settings.set_bubble_ai_pool_summary(summary.into());
                        sync_vec_model(settings.get_bubble_ai_pool_rows(), rows, |next| {
                            settings.set_bubble_ai_pool_rows(next);
                        });
                        let msg = match result {
                            Ok(ok) => ok,
                            Err(err) => format!("补货失败：{err}"),
                        };
                        settings.set_bubble_ai_status(msg.as_str().into());
                        settings.invoke_notify_status(msg.as_str().into());
                    }
                });
            });
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_bubble_ai_refresh_pool(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.pool_context.borrow_mut().clear();
                ctl.sync_bubble_ai(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        settings.on_bubble_ai_preview_text(move |text| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(preview) = ctl.island_preview.borrow_mut().as_mut()
            {
                preview.show_bubble_text(text.as_str());
            }
        });
    }

    fn sync_weather(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        self.weather.sync(ui, &state.file.config.weather);
    }

    fn sync_daily_tools(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        crate::daily_tools::sync(ui, &state.file.config);
    }

    fn bind_daily_tools(self: &Rc<Self>, ui: &SettingsCenter) {
        let settings = ui.global::<Settings>();

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_enable_widgets(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::DailyEnableWidgets);
                ctl.status(&ui, "已开启桌面组件");
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_countdown_toggle(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::DailyWidgetToggle { kind: 3, on });
                ctl.status(&ui, if on { "已在桌面显示倒数日" } else { "已隐藏桌面倒数日" });
            }
        });

        settings.on_daily_countdown_quick_date(|key| {
            let (year, month, day, text) = crate::daily_tools::quick_date_parts(key.as_str());
            crate::DailyDate {
                year,
                month,
                day,
                text: text.into(),
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_countdown_add(move |title, target_date| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return; };
            let settings = ui.global::<Settings>();
            let title = title.trim().to_string();
            let target_date = target_date.trim().to_string();
            if title.is_empty() || title.chars().count() > crate::daily_tools::MAX_COUNTDOWN_TITLE_CHARS {
                settings.set_daily_countdown_error(
                    format!("事件名称限 1–{} 字。", crate::daily_tools::MAX_COUNTDOWN_TITLE_CHARS).into(),
                );
                return;
            }
            if !crate::daily_tools::validate_date(&target_date) {
                settings.set_daily_countdown_error("请输入有效日期（YYYY-MM-DD）。".into());
                return;
            }
            let (mut items, mut active_index) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.normalized_countdown_items(),
                    state.file.config.widgets.countdown_active_index,
                )
            };
            let is_first = items.is_empty();
            items.push(lumi_core::desktop_layout::CountdownItem { title, target_date });
            if is_first {
                active_index = 0;
            }
            settings.set_daily_countdown_error(Default::default());
            ctl.apply(&ui, Change::DailyCountdown { items, active_index });
            ctl.status(&ui, "已添加倒数日");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_countdown_activate(move |idx| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let items = ctl.state.borrow().file.config.widgets.normalized_countdown_items();
            if idx >= items.len() {
                return;
            }
            ctl.apply(&ui, Change::DailyCountdown { items, active_index: idx });
            ctl.status(&ui, "已同步到桌面倒数日");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_countdown_edit(move |idx, title, target_date| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let settings = ui.global::<Settings>();
            let title = title.trim().to_string();
            let target_date = target_date.trim().to_string();
            if title.is_empty() || title.chars().count() > crate::daily_tools::MAX_COUNTDOWN_TITLE_CHARS {
                settings.set_daily_countdown_error(
                    format!("事件名称限 1–{} 字。", crate::daily_tools::MAX_COUNTDOWN_TITLE_CHARS).into(),
                );
                return;
            }
            if !crate::daily_tools::validate_date(&target_date) {
                settings.set_daily_countdown_error("请输入有效日期（YYYY-MM-DD）。".into());
                return;
            }
            let (mut items, active_index) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.normalized_countdown_items(),
                    state.file.config.widgets.countdown_active_index,
                )
            };
            if idx >= items.len() {
                return;
            }
            items[idx].title = title;
            items[idx].target_date = target_date;
            settings.set_daily_countdown_error(Default::default());
            ctl.apply(&ui, Change::DailyCountdown { items, active_index });
            ctl.status(&ui, "已更新倒数日");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_countdown_delete(move |idx| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let (mut items, mut active_index) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.normalized_countdown_items(),
                    state.file.config.widgets.countdown_active_index,
                )
            };
            if idx >= items.len() {
                return;
            }
            items.remove(idx);
            if items.is_empty() {
                active_index = 0;
            } else if active_index >= items.len() {
                active_index = items.len() - 1;
            } else if idx < active_index {
                active_index -= 1;
            }
            ui.global::<Settings>().set_daily_countdown_error(Default::default());
            ctl.apply(&ui, Change::DailyCountdown { items, active_index });
            ctl.status(&ui, "已删除倒数日");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_toggle_widget(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::DailyWidgetToggle { kind: 7, on });
                ctl.status(&ui, if on { "已在桌面显示待办" } else { "已隐藏桌面待办" });
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_hide_done_changed(move |hide_done| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let todos = ctl.state.borrow().file.config.widgets.todos.clone();
                ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_filter_changed(move |filter| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ui.global::<Settings>().set_daily_todo_filter(filter);
                ctl.sync_daily_tools(&ui);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_add(move |text| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return; };
            let settings = ui.global::<Settings>();
            let text = text.trim().to_string();
            let (mut todos, hide_done) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.todos.clone(),
                    state.file.config.widgets.cards[7].hide_done,
                )
            };
            if text.is_empty()
                || text.chars().count() > crate::daily_tools::MAX_TODO_CHARS
                || todos.len() >= crate::daily_tools::MAX_TODOS
            {
                settings.set_daily_todo_error("待办限 1–100 字，最多 100 项。".into());
                return;
            }
            todos.push(lumi_core::desktop_layout::Todo { text, done: false, ..Default::default() });
            settings.set_daily_todo_error(Default::default());
            ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
            ctl.status(&ui, "已添加待办");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_toggle(move |idx| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let (mut todos, hide_done) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.todos.clone(),
                    state.file.config.widgets.cards[7].hide_done,
                )
            };
            if idx >= todos.len() {
                return;
            }
            todos[idx].done = !todos[idx].done;
            ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_edit(move |idx, text| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let settings = ui.global::<Settings>();
            let text = text.trim().to_string();
            if text.is_empty() || text.chars().count() > crate::daily_tools::MAX_TODO_CHARS {
                settings.set_daily_todo_error("待办限 1–100 字。".into());
                return;
            }
            let (mut todos, hide_done) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.todos.clone(),
                    state.file.config.widgets.cards[7].hide_done,
                )
            };
            if idx >= todos.len() {
                return;
            }
            todos[idx].text = text;
            settings.set_daily_todo_error(Default::default());
            ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
            ctl.status(&ui, "已更新待办");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_delete(move |idx| {
            let (Some(ctl), Some(ui), Ok(idx)) = (ctl.upgrade(), weak.upgrade(), usize::try_from(idx)) else {
                return;
            };
            let (mut todos, hide_done) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.todos.clone(),
                    state.file.config.widgets.cards[7].hide_done,
                )
            };
            if idx >= todos.len() {
                return;
            }
            todos.remove(idx);
            ui.global::<Settings>().set_daily_todo_error(Default::default());
            ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
            ctl.status(&ui, "已删除待办");
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_todo_clear_done(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return; };
            let (mut todos, hide_done) = {
                let state = ctl.state.borrow();
                (
                    state.file.config.widgets.todos.clone(),
                    state.file.config.widgets.cards[7].hide_done,
                )
            };
            let before = todos.len();
            todos.retain(|t| !t.done);
            let removed = before - todos.len();
            if removed > 0 {
                ctl.apply(&ui, Change::DailyTodos { todos, hide_done });
                ctl.status(&ui, &format!("已清理 {removed} 项"));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_daily_clipboard_toggle(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.apply(&ui, Change::DailyClipboard(on));
            }
        });
    }

    fn bind_weather(self: &Rc<Self>, ui: &SettingsCenter) {
        let settings = ui.global::<Settings>();

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_enabled(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.enabled = on;
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_show_island(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.show_in_island = on;
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_location_mode(move |mode| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.location_mode = if mode == 1 { "auto_ip" } else { "manual" }.into();
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_search_city(move |query| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let weather = ctl.state.borrow().file.config.weather.clone();
                ctl.weather.search_cities(&ui, query.as_str(), &weather);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_select_city(move |name, admin1, country, lat, lon, tz| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.city = name.to_string();
                next.city_admin1 = admin1.to_string();
                next.city_country = country.to_string();
                next.latitude = Some((lat as f64 * 10000.0).round() / 10000.0);
                next.longitude = Some((lon as f64 * 10000.0).round() / 10000.0);
                next.timezone = if tz.is_empty() { "auto".into() } else { tz.to_string() };
                ctl.apply(&ui, Change::Weather(next.clone()));
                ctl.trigger_weather_refresh(&ui, next);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_refresh_now(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let weather = ctl.state.borrow().file.config.weather.clone();
                ctl.trigger_weather_refresh(&ui, weather);
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_relocate_ip(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let ctl_done = Rc::downgrade(&ctl);
                ctl.weather.relocate_ip(&ui, move |ui, res| {
                    let Some(ctl) = ctl_done.upgrade() else { return; };
                    match res {
                        Ok(item) => {
                            ctl.weather.record_auto_ip(&item);
                            let mut next = ctl.state.borrow().file.config.weather.clone();
                            next.city = item.name.clone();
                            next.city_admin1 = item.admin1.clone().unwrap_or_default();
                            next.city_country = item.country.clone().unwrap_or_default();
                            next.latitude = Some((item.latitude * 10000.0).round() / 10000.0);
                            next.longitude = Some((item.longitude * 10000.0).round() / 10000.0);
                            if let Some(tz) = item.timezone {
                                next.timezone = tz;
                            }
                            ctl.apply(ui, Change::Weather(next.clone()));
                            ctl.status(ui, &format!("IP 定位完成：{}", item.name));
                            ctl.trigger_weather_refresh(ui, next);
                        }
                        Err(err) => ctl.status(ui, &format!("IP 定位失败：{err}")),
                    }
                });
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_refresh_mins(move |mins| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.refresh_interval_mins = mins.clamp(15, 120) as u32;
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_enable_aqi(move |on| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.enable_aqi = on;
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_temp_unit(move |idx| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.temp_unit = if idx == 1 { "fahrenheit" } else { "celsius" }.into();
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_set_wind_unit(move |idx| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let mut next = ctl.state.borrow().file.config.weather.clone();
                next.wind_unit = if idx == 1 { "kmh" } else { "beaufort" }.into();
                ctl.apply(&ui, Change::Weather(next));
            }
        });

        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        settings.on_weather_copy_json(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let json = crate::weather::build_config_json(&ctl.state.borrow().file.config.weather);
                if crate::weather::copy_text_to_clipboard(&json) {
                    ctl.status(&ui, "已复制天气配置 JSON 到剪贴板");
                } else {
                    ctl.status(&ui, "复制剪贴板失败");
                }
            }
        });
    }

    fn trigger_weather_refresh(self: &Rc<Self>, ui: &SettingsCenter, weather: lumi_core::config::Weather) {
        let ctl_done = Rc::downgrade(self);
        self.weather.refresh_now(ui, weather, move |ui, res| {
            let Some(ctl) = ctl_done.upgrade() else { return; };
            match res {
                Ok((temp_c, condition, updated, city)) => {
                    ctl.weather.record_snapshot(temp_c, condition, updated);
                    ctl.sync_weather(ui);
                    ctl.status(ui, &format!("已同步 {city} 实时天气"));
                }
                Err(err) => {
                    ctl.status(ui, &format!("天气刷新失败：{err}"));
                }
            }
        });
    }

    fn sync_quota(&self, ui: &SettingsCenter, refresh: bool) {
        let state = self.state.borrow();
        self.quota.borrow_mut().sync(
            &ui.global::<Settings>(),
            &state.file.config.quota,
            state.page == QUOTA_TAB,
            refresh,
            self.ipc.hwnd.0 as usize,
        );
    }

    fn sync_theme(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        let mode = THEMES.iter().position(|mode| *mode == state.file.config.general.settings_theme)
            .unwrap_or(0);
        let settings = ui.global::<Settings>();
        settings.set_theme_mode(mode as i32);
        let active_preset = if state.file.config.aesthetics.active_theme_preset.is_empty() {
            lumi_core::theme_bundle::CUSTOM_THEME_ID
        } else {
            state.file.config.aesthetics.active_theme_preset.as_str()
        };
        settings.set_active_theme_preset(active_preset.into());
        settings.set_active_theme_modified(
            lumi_core::theme_bundle::is_active_preset_modified(&state.file.config),
        );
        self.sync_material(ui, &state.file.config);
        self.sync_custom_background(ui, &state.file.config.general.settings_background_image);
        let w = &state.file.config.widgets;
        settings.set_widgets_enabled(w.enabled);
        settings.set_widgets_ambient(w.ambient);
        settings.set_widget_switches(slint::ModelRc::from(w.switches().as_slice()));
        let names = lumi_core::desktop_layout::NAMES.map(slint::SharedString::from);
        settings.set_widget_names(slint::ModelRc::from(names.as_slice()));
        settings.set_osd_takeover_enabled(state.file.config.aesthetics.osd_takeover_volume_brightness);
        let slint_theme = ui.global::<Theme>();

        let general = &state.file.config.general;
        let accent = SETTINGS_ACCENTS.iter().position(|value| *value == general.settings_accent)
            .unwrap_or(0);
        ui.global::<Settings>().set_saved_accent(accent as i32);
        if !ui.global::<Settings>().get_appearance_open() {
            slint_theme.set_accent_index(accent as i32);
        }
        slint_theme.set_anim_duration(if general.settings_animations && native::animations_enabled() { 260 } else { 0 });
    }

    fn sync_previews(&self, ui: &SettingsCenter, config: &AppConfig) {
        let settings = ui.global::<Settings>();
        let island = &config.island;
        settings.set_expand_ms(island.expand_duration_ms as i32);
        settings.set_hover_ms(island.hover_dwell_ms as i32);
        settings.set_leave_ms(island.leave_grace_ms as i32);
        settings.set_toast_ms(island.toast_duration_ms as i32);
        settings.set_island_edge(island.edge.as_str().into());
        settings.set_island_enabled(island.enabled);
        settings.set_island_notch(island.style == "notch");
        settings.set_island_lyrics(island.show_lyrics);
        settings.set_island_indicators(island.show_system_indicators);
        if settings.get_page() == ISLAND_LOOK_TAB as i32 {
            let expanded = island.expanded_slot_order();
            settings.set_can_add_expanded_slot(expanded.iter().filter(|&&slot| slot == IslandPanelSlot::Empty).count() < IslandPanelSlot::MAX_EMPTY);
            settings.set_expanded_slots(model(expanded.into_iter().map(|slot| IslandSlotPosition {
                label: slot.label().into(), empty: slot == IslandPanelSlot::Empty,
            }).collect()));
            let idle = island.standby_icons.each_ref().map(|icons| model(icons.iter().map(|icon| {
                let label = match icon {
                    StandbyIcon::AutoDevice => "自动外设",
                    StandbyIcon::Quota => "AI 额度",
                    StandbyIcon::Device { name, .. } => name,
                    StandbyIcon::Empty | StandbyIcon::Hidden => "空插槽",
                };
                IslandSlotPosition { label: label.into(), empty: *icon == StandbyIcon::Empty }
            }).collect()));
            let [left, right] = idle;
            settings.set_left_slots(left);
            settings.set_right_slots(right);
            settings.set_standby_field_start(crate::pages::section_range(ISLAND_LOOK_TAB, 1).map_or(0, |r| r.start as i32));
        }
        settings.set_spectrum_mount(if config.visualizer.mount == "embedded_only" { 2 } else { 0 });
        settings.set_spectrum_unlocked(config.visualizer.can_edit_layout());
        settings.set_spectrum_alignment(match config.visualizer.anchor.as_str() {
            "above_taskbar" => 1,
            "screen_bottom" => 2,
            _ => 0,
        });
        use lumi_core::config::SpectrumSizeMode;
        settings.set_spectrum_coverage(match config.visualizer.size_mode {
            SpectrumSizeMode::Standard => 0,
            SpectrumSizeMode::HalfWidth => 1,
            SpectrumSizeMode::FullWidth => 2,
        });
        let rows = TABS[SPECTRUM_TAB].rows;
        settings.set_spectrum_position_section(rows.iter().position(|row| row.title == "位置").unwrap() as i32);
        settings.set_spectrum_color_section(rows.iter().position(|row| row.title == "颜色").unwrap() as i32);
        let rgb = config.visualizer.color_rgb;
        let [r, g, b] = rgb.unwrap_or([111, 224, 198]);
        settings.set_spectrum_color(slint::Color::from_rgb_u8(r, g, b));
        settings.set_spectrum_color_label(match rgb {
            Some(_) => format!("#{r:02X}{g:02X}{b:02X}").into(),
            None => "".into(),
        });
        settings.set_spectrum_has_color(rgb.is_some());
        let lyr = &config.lyrics;
        settings.set_lyrics_enabled(lyr.enabled);
        settings.set_lyrics_floating(lyr.is_floating_layer());
        settings.set_lyrics_unlocked(lyr.can_edit_layout());
        settings.set_lyrics_style(lyr.style.as_str().into());
        settings.set_lyrics_anchor(lyr.anchor.as_str().into());
        settings.set_lyrics_width_mode(lyr.width_mode.as_str().into());
        let sign = if lyr.offset_ms > 0 { "+" } else { "" };
        settings.set_lyrics_offset_label(format!("{sign}{:.1}s", lyr.offset_ms as f32 / 1000.0).into());
        settings.set_lyrics_wallpaper(self.lyrics_wallpaper.borrow().as_str().into());
        let style_label = match lyr.style.as_str() {
            "dual" => "经典双行交错",
            "focus" => "极简聚焦",
            "fluid" => "流体滚动",
            "kinetic" => "动感逐词弹跳",
            "editorial" => "杂志竖排诗笺",
            "vinyl_ribbon" => "黑胶音轨胶囊",
            "cinema" => "电影字幕遮幅",
            _ => "流体滚动",
        };
        let layer_label = if lyr.is_floating_layer() { "悬浮置顶" } else { "桌面背景层" };
        settings.set_lyrics_status(format!("{style_label} · {layer_label}").into());
    }

    fn sync_frame_timer(self: &Rc<Self>, ui: &SettingsCenter) {
        self.frame_timer.stop();
        let page = self.state.borrow().page;
        if matches!(page, 0 | ISLAND_LOOK_TAB) {
            self.draw_island_preview(ui);
            let ctl = Rc::downgrade(self);
            let weak = ui.as_weak();
            self.frame_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
                if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                    && !ui.window().is_minimized()
                {
                    ctl.draw_island_preview(&ui);
                }
            });
            return;
        }
        if page == LYRICS_TAB {
            self.draw_lyrics(ui);
            let ctl = Rc::downgrade(self);
            let weak = ui.as_weak();
            self.frame_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
                if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                    && !ui.window().is_minimized()
                {
                    ctl.draw_lyrics(&ui);
                }
            });
            return;
        }
        if self.state.borrow().page != SPECTRUM_TAB { return; }
        // 频谱是音频数据刷新，关闭界面过渡动画也要继续读取实时帧。
        self.draw_spectrum(ui);
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        self.frame_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && !ui.window().is_minimized()
            {
                ctl.draw_spectrum(&ui);
            }
        });
    }

    fn draw_island_preview(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        let config = &state.file.config;
        let settings = ui.global::<Settings>();
        let mut preview = self.island_preview.borrow_mut();
        let preview = preview.get_or_insert_with(|| crate::island_preview::IslandPreview::new(
            config, state.page == ISLAND_LOOK_TAB,
        ));
        if state.page == ISLAND_LOOK_TAB {
            let mut ordered = state.wireless_devices.clone();
            config.devices.sort_devices(&mut ordered);
            preview.update_devices(&ordered);
        }
        if preview.draw(&settings, config).is_err() {
            settings.set_island_preview_image(Default::default());
            settings.set_island_preview_error("无法启动灵动岛预览".into());
        } else if !settings.get_island_preview_error().is_empty() {
            settings.set_island_preview_error(Default::default());
        }
    }

    fn draw_spectrum(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        if state.page != SPECTRUM_TAB { return; }
        let style = &state.file.config.visualizer;
        let dark = ui.global::<Theme>().get_dark_mode();
        let mut canvas = self.preview.borrow_mut();
        let canvas = canvas.get_or_insert_with(SpectrumCanvas::new);
        if let Some(images) = canvas.thumbnails(style, dark) {
            ui.global::<Settings>().set_spectrum_thumbnails(model(images));
        }
        let status = canvas.update_input(style);
        let (frame, status) = match canvas.draw(style, self.start.elapsed().as_secs_f32(), dark) {
            Ok(frame) => (frame, status),
            Err(_) => (slint::Image::default(), "预览渲染失败 · 重试中"),
        };
        ui.global::<Settings>().set_spectrum_status(status.into());
        ui.global::<Settings>().set_spectrum_image(frame);
    }

    fn draw_lyrics(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        if state.page != LYRICS_TAB { return; }
        let lyr = &state.file.config.lyrics;
        let wp = self.lyrics_wallpaper.borrow();
        let wallpaper_light = matches!(wp.as_str(), "daylight" | "mist");
        let mut canvas = self.lyrics_preview.borrow_mut();
        let canvas = canvas.get_or_insert_with(LyricsCanvas::new);
        let frame = match canvas.draw(lyr, self.start.elapsed().as_secs_f32(), wallpaper_light) {
            Ok(frame) => frame,
            Err(_) => slint::Image::default(),
        };
        ui.global::<Settings>().set_lyrics_image(frame);
    }

    fn refresh_audio(&self, _ui: &SettingsCenter) {
        let mut config = self.state.borrow().file.config.audio.clone();
        config.hidden_devices.clear();
        let generation = self.audio_generation.fetch_add(1, Ordering::SeqCst) + 1;
        let current_gen = Arc::clone(&self.audio_generation);
        let results = Arc::clone(&self.audio_results);
        let recipient = self.ipc.hwnd.0 as usize;
        std::thread::spawn(move || {
            use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
            let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
            let enumerate = |flow: AudioFlow| -> Vec<AudioDeviceEntry> {
                match list_endpoints(flow, &config) {
                    Ok(endpoints) => endpoints
                        .into_iter()
                        .map(|device| AudioDeviceEntry {
                            id: device.id,
                            name: device.raw_name,
                            is_default: device.is_default,
                        })
                        .collect(),
                    Err(error) => {
                        eprintln!("Unable to enumerate {flow:?} audio devices: {error}");
                        Vec::new()
                    }
                }
            };
            let outputs = enumerate(AudioFlow::Render);
            let inputs = enumerate(AudioFlow::Capture);
            if com {
                unsafe { CoUninitialize() };
            }
            if current_gen.load(Ordering::SeqCst) != generation {
                return;
            }
            if let Ok(mut slot) = results.lock() {
                *slot = Some((generation, outputs, inputs));
            }
            native::post(recipient, native::AUDIO_READY);
        });
    }

    fn sync_audio_models(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        let rows = |devices: &[AudioDeviceEntry]| model(devices.iter().map(|device| DeviceRow {
            name: device.name.as_str().into(),
            subtitle: if device.is_default { "系统默认".into() } else { "".into() },
            shown: !device.is_hidden(&state.file.config),
        }).collect());
        let settings = ui.global::<Settings>();
        settings.set_outputs(rows(&state.outputs));
        settings.set_inputs(rows(&state.inputs));
    }

    fn sync_device_monitor(&self, ui: &SettingsCenter) {
        let config = self.state.borrow().file.config.devices.clone();
        if !config.enabled {
            self.device_monitor.borrow_mut().take();
            self.state.borrow_mut().wireless_devices.clear();
            self.sync_device_models(ui);
            return;
        }
        if self.device_monitor.borrow().is_some() {
            self.sync_device_models(ui);
            return;
        }
        let protocol_path = self
            .path
            .parent()
            .map(|dir| dir.join("protocols/hid_devices.toml"))
            .unwrap_or_else(|| PathBuf::from("protocols/hid_devices.toml"));
        let results = Arc::clone(&self.device_results);
        let recipient = self.ipc.hwnd.0 as usize;
        match DeviceMonitor::start(&config, protocol_path, move |event| {
            if let LumiEvent::DeviceUpdated(devices) = event {
                if let Ok(mut slot) = results.lock() {
                    *slot = Some(devices);
                }
                native::post(recipient, native::DEVICES_CHANGED);
            }
        }) {
            Ok(monitor) => *self.device_monitor.borrow_mut() = monitor,
            Err(error) => eprintln!("Unable to monitor wireless devices in settings: {error}"),
        }
        self.sync_device_models(ui);
    }

    fn sync_device_models(&self, ui: &SettingsCenter) {
        let state = self.state.borrow();
        let enabled = state.file.config.devices.enabled;
        let show_earbuds = state.file.config.devices.show_earbuds_detail;
        let filter = state.devices_filter;
        let mut ordered_devices = state.wireless_devices.clone();
        state.file.config.devices.sort_devices(&mut ordered_devices);
        let online_count = ordered_devices.iter().filter(|d| d.online).count();
        let total_count = ordered_devices.len();
        let summary = if enabled {
            format!("● 在线 {online_count} / 共 {total_count}")
        } else {
            "○ 监控已关闭".into()
        };
        let rows: Vec<WirelessDeviceRow> = ordered_devices
            .iter()
            .filter(|d| d.online || filter == 0)
            .map(|device| {
                let battery = device.lowest_battery().filter(|_| device.online);
                let status = if device.online {
                    battery.map_or_else(|| "已连接".into(), format_battery)
                } else {
                    "离线".into()
                };
                let (kind, icon) = match device.kind {
                    DeviceKind::Mouse => ("鼠标", WirelessDeviceIcon::Mouse),
                    DeviceKind::Keyboard => ("键盘", WirelessDeviceIcon::Keyboard),
                    DeviceKind::Headset => ("耳机", WirelessDeviceIcon::Headset),
                    DeviceKind::Controller => ("手柄", WirelessDeviceIcon::Controller),
                    DeviceKind::Earbuds => ("真无线耳机", WirelessDeviceIcon::Earbuds),
                    DeviceKind::Unknown => ("外设", WirelessDeviceIcon::Generic),
                };
                let subtitle = if show_earbuds
                    && (device.left.is_some() || device.right.is_some() || device.case.is_some())
                {
                    [("L", device.left), ("R", device.right), ("盒", device.case)]
                        .into_iter()
                        .filter_map(|(label, reading)| {
                            reading.map(|item| format!("{label} {}", format_battery(item)))
                        })
                        .collect::<Vec<_>>()
                        .join(" · ")
                } else {
                    let transport = match device.transport {
                        DeviceTransport::Bluetooth => "经典蓝牙",
                        DeviceTransport::BluetoothLe => "BLE 蓝牙",
                        DeviceTransport::UsbReceiver => "2.4G 接收器",
                    };
                    format!("{kind} · {transport}")
                };
                WirelessDeviceRow {
                    name: device.name.as_str().into(),
                    subtitle: subtitle.into(),
                    status: status.into(),
                    online: device.online,
                    icon,
                    battery_percent: battery.map_or(-1, |reading| i32::from(reading.percent)),
                }
            })
            .collect();
        let settings = ui.global::<Settings>();
        settings.set_devices_enabled(enabled);
        settings.set_devices_filter(filter as i32);
        settings.set_devices_summary(summary.into());
        settings.set_wireless_devices(model(rows));
    }

    pub(super) fn status(&self, ui: &SettingsCenter, status: &str) {
        self.flash_status(ui, status, STATUS_TOAST_DURATION);
    }

    fn flash_status(&self, ui: &SettingsCenter, status: &str, duration: Duration) {
        self.status_timer.stop();
        ui.global::<Settings>().set_status(status.into());
        if status.is_empty() || self.closed.get() {
            return;
        }
        let weak = ui.as_weak();
        self.status_timer.start(TimerMode::SingleShot, duration, move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Settings>().set_status("".into());
            }
        });
    }
}

fn format_battery(reading: BatteryReading) -> String {
    let charging = if reading.charging == Some(true) { "⚡ " } else { "" };
    format!("{charging}{}%", reading.percent)
}

fn edit_slot_order<T: PartialEq>(slots: &mut Vec<T>, index: usize, operation: i32, empty: T, can_add: bool) {
    match operation {
        2 if can_add => slots.push(empty),
        0 if slots.get(index) == Some(&empty) => { slots.remove(index); }
        -1 if index > 0 && index < slots.len() => slots.swap(index, index - 1),
        1 if index < slots.len().saturating_sub(1) => slots.swap(index, index + 1),
        _ => {}
    }
}

fn move_slot_order<T>(slots: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= slots.len() || to >= slots.len() || from == to {
        return false;
    }
    let item = slots.remove(from);
    slots.insert(to, item);
    true
}

fn reorder_device_ids(
    saved_order: &[String],
    current_devices: &[WirelessDevice],
    from_id: &str,
    to_id: &str,
) -> Option<Vec<String>> {
    if from_id == to_id {
        return None;
    }
    let mut order: Vec<String> = Vec::with_capacity(saved_order.len() + current_devices.len());
    for id in saved_order {
        if !order.iter().any(|existing| existing == id) {
            order.push(id.clone());
        }
    }
    for device in current_devices {
        if !order.iter().any(|existing| existing == &device.id) {
            order.push(device.id.clone());
        }
    }
    let from = order.iter().position(|id| id == from_id)?;
    let to = order.iter().position(|id| id == to_id)?;
    if !move_slot_order(&mut order, from, to) {
        return None;
    }
    Some(order)
}

pub(crate) fn model<T: Clone + 'static>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}

#[cfg(test)]
mod focus_tests;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use lumi_core::display::PhysicalDisplay;

    pub(crate) fn test_settings_window() -> Rc<slint::platform::software_renderer::MinimalSoftwareWindow> {
        use slint::platform::{
            Platform, WindowAdapter,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        };
        struct TestPlatform(Rc<MinimalSoftwareWindow>);
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(self.0.clone())
            }
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
        window
    }

    // 可选输出软件渲染帧，方便检查弹窗在不同窗口尺寸下的滚动区与底部操作。
    pub(crate) fn capture_persona_frame(label: &str, width: u32, height: u32, pixels: &[slint::Rgb8Pixel]) {
        let Some(dir) = std::env::var_os("LUMI_PERSONA_TEST_FRAMES") else { return };
        let mut bytes = format!("P6\n{width} {height}\n255\n").into_bytes();
        for pixel in pixels {
            bytes.extend_from_slice(&[pixel.r, pixel.g, pixel.b]);
        }
        std::fs::write(std::path::PathBuf::from(dir).join(format!("{label}-{width}.ppm")), bytes).unwrap();
    }

    #[test]
    fn materials_render() {
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let s = ui.global::<Settings>();
        let theme = ui.global::<Theme>();
        theme.set_anim_duration(0);
        ui.show().unwrap();
        s.set_active_theme_preset("liquid_glass_light".into());
        for (page, w, h) in [(10, 1420, 860), (17, 860, 700), (10, 860, 700), (17, 1420, 1160)] {
            s.set_page(page);
            window.set_size(slint::PhysicalSize::new(w, h));
            for surface in 0..8 {
                for dark in [false, true] {
                    theme.set_surface(surface);
                    theme.set_tone(surface);
                    theme.set_dark_mode(dark || surface == 5);
                    s.set_source_index(surface);
                    s.set_material_dirty(surface != 0);
                    s.set_material_follow(surface == 0);
                    s.set_preview_id(match surface {
                        2 => "forest_cream",
                        3 => "anodized_studio",
                        4 => "warm_paper",
                        5 => "obsidian_midnight",
                        6 => "editorial_borderless",
                        _ => "liquid_glass_light",
                    }.into());
                    let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
                    ui.window().request_redraw();
                    window.draw_if_needed(|r| { r.render(&mut pixels, w as usize); });
                    assert!(pixels.windows(2).any(|p| p[0] != p[1]));
                    capture_persona_frame(&format!("material-{page}-{surface}-{dark}"), w, h, &pixels);
                }
            }
        }
        // 同时验证自定义背景照片在液态玻璃/亚克力/无界悬浮下的渲染
        let dir = std::env::temp_dir().join(format!("lumi-custom-bg-render-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let photo = dir.join("sunset_demo.png");
        let img = image::ImageBuffer::from_fn(480, 300, |x, y| {
            let fx = x as f32 / 480.0;
            let fy = y as f32 / 300.0;
            let r = (240.0 * (1.0 - fy * 0.45) + 15.0 * fx) as u8;
            let g = (130.0 * (1.0 - fy * 0.3) + 85.0 * (1.0 - fx)) as u8;
            let b = (110.0 + 130.0 * fy) as u8;
            image::Rgba([r, g, b, 255])
        });
        img.save(&photo).unwrap();
        let loaded = crate::bg_image::load_background_image(&photo).unwrap();
        s.set_custom_bg_image(loaded.raw.to_slint_image());
        s.set_custom_bg_soft(loaded.soft_blur.to_slint_image());
        s.set_custom_bg_frosted(loaded.frosted_blur.to_slint_image());
        s.set_custom_bg_name("sunset_demo.png".into());
        s.set_custom_bg_has(true);
        s.set_page(10);
        window.set_size(slint::PhysicalSize::new(1420, 860));
        for surface in [0, 1, 6] {
            for dark in [false, true] {
                theme.set_surface(surface);
                theme.set_tone(surface);
                theme.set_dark_mode(dark);
                s.set_source_index(surface);
                let mut pixels = vec![slint::Rgb8Pixel::default(); (1420 * 860) as usize];
                ui.window().request_redraw();
                window.draw_if_needed(|r| { r.render(&mut pixels, 1420); });
                assert!(pixels.windows(2).any(|p| p[0] != p[1]));
                capture_persona_frame(&format!("custombg-{surface}-{dark}"), 1420, 860, &pixels);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn persona_history_preview_render() {
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let s = ui.global::<Settings>();
        s.set_page(14);
        s.set_history_open(true);
        s.set_history_template(include_str!("../../../../docs/persona-chat-template.txt").into());
        s.set_history_info("已读取 3 条".into());
        s.set_history_people(model(vec!["我".into(), "小 林".into()]));
        s.set_history_index(1);
        ui.show().unwrap();
        for (w, h, summary) in [(1050, 820, ""), (900, 720, "目标共 2 条")] {
            s.set_history_summary(summary.into());
            s.set_history_sample("目标：你好".into());
            window.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            capture_persona_frame("history", w, h, &pixels);
            assert!(pixels.windows(2).any(|p| p[0] != p[1]));
            assert_eq!(s.get_history_sample(), "目标：你好");
        }
    }

    #[test]
    fn persona_editor_round_trip() {
        let _window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        persona::test_editor(&ui);
        let settings = ui.global::<Settings>();
        settings.set_page(14);
        ui.show().unwrap();
        for (w, h) in [(1050, 820), (900, 720)] {
            _window.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            _window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            capture_persona_frame("editor", w, h, &pixels);
            assert!(pixels.windows(2).any(|p| p[0] != p[1]));
        }
    }

    #[test]
    fn services_and_local_preferences_render() {
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let s = ui.global::<Settings>();
        let mut cfg = AppConfig::default().island;
        cfg.bubble_ai.personas.active = "lumi".into();
        cfg.companion_preferences.enabled = true;
        cfg.companion_preferences.personal_minutes.insert("lumi".into(), 15);
        cfg.bubble_ai.routes.live = lumi_core::config::BUBBLE_AI_PRESETS[1].id.into();
        persona::sync(&ui, &cfg.bubble_ai.personas);
        services::sync(&ui, &cfg);
        s.set_bubble_ai_providers(model(crate::bubble_ai_tools::provider_rows(&cfg.bubble_ai)));
        assert!(s.get_service_warning());
        assert_eq!(s.get_live_route(), 2);
        assert_eq!(s.get_personal_interval(), 6);
        ui.show().unwrap();
        for (page, section) in [(13, 0), (14, 0), (1, 4)] {
            s.set_page(page);
            s.set_jump_section(section);
            for (w, h) in [(1050, 820), (900, 720)] {
                window.set_size(slint::PhysicalSize::new(w, h));
                let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
                ui.window().request_redraw();
                window.draw_if_needed(|r| { r.render(&mut pixels, w as usize); });
                assert!(pixels.windows(2).any(|p| p[0] != p[1]));
            }
        }
    }

    #[test]
    fn quota_page_keeps_verified_accounts_separate() {
        use slint::{PhysicalSize, Rgb8Pixel};
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        ui.global::<Theme>().set_anim_duration(0);
        let settings = ui.global::<Settings>();

        use lumi_core::{
            config::QuotaSource,
            event::{QuotaSnapshot, QuotaStatus},
        };
        use slint::Model;
        let mut state = State {
            file: ConfigFile::new(AppConfig::default()),
            page: QUOTA_TAB,
            dock: None,
            outputs: vec![],
            inputs: vec![],
            wireless_devices: vec![],
            devices_filter: 0,
        };
        let mut preview = QuotaPreview::default();
        let config = &mut state.file.config.quota;
        config.enabled = true;
        config.providers.clear();
        for (provider, used) in [("codex_cli", 12.0), ("codex_subscription", 57.0)] {
            let source = QuotaSource {
                provider: provider.into(),
                account_label: "Codex".into(),
                endpoint: None,
                credential: None,
                accent_rgb: None,
            };
            config.providers.push(source.clone());
            preview.verified(
                source,
                vec![QuotaSnapshot {
                    provider: provider.into(),
                    source_account: "Codex".into(),
                    account_label: "Codex · 本周".into(),
                    used,
                    limit: 100.0,
                    unit: "%".into(),
                    reset_at: None,
                    window_seconds: None,
                    balance_details: None,
                    status: QuotaStatus::Ok,
                    accent_rgb: None,
                }],
            );
        }
        settings.set_page(QUOTA_TAB as i32);
        settings.set_fields(model(
            TABS[QUOTA_TAB]
                .rows
                .iter()
                .map(|row| state.field(row))
                .collect(),
        ));
        preview.sync(&settings, &state.file.config.quota, true, false, 0);
        assert!(!settings.get_quota_busy());
        assert_eq!(settings.get_quota_groups().row_count(), 2);
        assert_eq!(settings.get_quota_accounts().row_count(), 2);
        for i in 0..2 {
            let group = settings.get_quota_groups().row_data(i).unwrap();
            let account = settings.get_quota_accounts().row_data(i).unwrap();
            assert_eq!(group.account, account.label);
            assert_eq!(group.account.as_str(), format!("Codex #{}", i + 1));
        }
        ui.show().unwrap();
        window.set_size(PhysicalSize::new(1050, 820));
        let mut buffer = vec![Rgb8Pixel::default(); 1050 * 820];
        ui.window().request_redraw();
        window.draw_if_needed(|renderer| {
            renderer.render(&mut buffer, 1050);
        });
        assert!(buffer.windows(2).any(|pair| pair[0] != pair[1]));
        if let Some(dir) = std::env::var_os("LUMI_TEST_SCREENSHOTS") {
            let mut ppm = b"P6\n1050 820\n255\n".to_vec();
            for pixel in &buffer {
                ppm.extend([pixel.r, pixel.g, pixel.b]);
            }
            std::fs::write(PathBuf::from(dir).join("quota.ppm"), ppm).unwrap();
        }
        ui.hide().unwrap();
    }

    #[test]
    fn taskbar_page_renders_fixed_and_smart_settings() {
        use slint::{PhysicalSize, Rgb8Pixel};
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        ui.global::<Theme>().set_anim_duration(0);
        let settings = ui.global::<Settings>();
        let mut state = State {
            file: ConfigFile::new(AppConfig::default()), page: 3, dock: None,
            outputs: vec![], inputs: vec![], wireless_devices: vec![], devices_filter: 0,
        };
        settings.set_page(3);
        settings.set_taskbar_rules(model(vec![crate::TaskbarRule { target: "code.exe".into(), mode: 1 }]));
        let mut previous = None;
        for (tab, smart) in [(0,true),(0,false),(1,true),(2,true)] {
            settings.set_taskbar_tab(tab);
            state.file.config.taskbar.hide_mode = "auto".into();
            state.file.config.taskbar.smart_scenes = smart;
            state.file.config.taskbar.custom_tint = true;
            settings.set_fields(model(TABS[3].rows.iter().map(|row| state.field(row)).collect()));
            ui.show().unwrap();
            window.set_size(PhysicalSize::new(1050, 820));
            let mut buffer = vec![Rgb8Pixel::default(); 1050 * 820];
            ui.window().request_redraw();
            window.draw_if_needed(|renderer| { renderer.render(&mut buffer, 1050); });
            assert!(buffer.windows(2).any(|pair| pair[0] != pair[1]));
            if let Some(first) = previous { assert!(first != buffer); }
            if let Some(dir) = std::env::var_os("LUMI_TEST_SCREENSHOTS") {
                let mut ppm = b"P6\n1050 820\n255\n".to_vec();
                for pixel in &buffer { ppm.extend([pixel.r, pixel.g, pixel.b]); }
                std::fs::write(PathBuf::from(dir).join(format!("taskbar-{tab}-{smart}.ppm")), ppm).unwrap();
            }
            previous = Some(buffer);
        }
        ui.hide().unwrap();
    }

    #[test]
    fn taskbar_rules_add_update_remove_and_reject_invalid_targets() {
        let mut cfg = lumi_core::config::Taskbar::default();
        cfg.rules = edited_rules(&cfg, " Code.exe ", 1).unwrap();
        cfg.rules = edited_rules(&cfg, "DISPLAY2", 2).unwrap();
        cfg.rules = edited_rules(&cfg, "CODE.EXE", 3).unwrap();
        assert_eq!(cfg.rules, "code.exe=normal;display2=acrylic");
        cfg.rules = edited_rules(&cfg, "edge.exe", 4).unwrap();
        cfg.rules = edited_rules(&cfg, "DISPLAY3", 6).unwrap();
        assert_eq!(cfg.rules, "code.exe=normal;display2=acrylic;edge.exe=mica;display3=gradient");
        assert_eq!(edited_rules(&cfg, "display2", -1).unwrap(), "code.exe=normal;edge.exe=mica;display3=gradient");
        for target in ["", "bad", "app.exe;other.exe", "display0", "c:/app.exe"] {
            assert!(edited_rules(&cfg, target, 0).is_err());
        }
    }

    #[test]
    fn display_choices_show_physical_names_and_keep_missing_bindings_offline() {
        let monitor = Monitor {
            handle: Default::default(),
            area: Default::default(),
            work: Default::default(),
            dpi: 96,
            primary: true,
            name: "DISPLAY1".into(),
            physical_displays: vec![PhysicalDisplay { id: "online-id".into(), name: "Studio Display".into() }],
            shared_seams: Vec::new(),
        };
        let mut bar = DockBarConfig::default();
        let displays = [monitor];
        let (rows, status) = dock_display_rows(&bar, &displays);
        assert!(status.is_empty());
        assert!(rows[0].selected);
        assert_eq!(rows[1].name.as_str(), "Studio Display");
        assert_eq!(rows[1].device_id.as_str(), "online-id");

        bar.monitor_device_id = Some("ONLINE-ID".into());
        let (rows, status) = dock_display_rows(&bar, &displays);
        assert!(status.is_empty() && rows[1].selected && !rows[0].selected);
        let (rows, status) = dock_display_rows(&bar, &[]);
        assert!(!status.is_empty() && !rows[0].selected);
        assert_eq!(bar.monitor_device_id.as_deref(), Some("ONLINE-ID"));
    }

    #[test]
    fn move_slot_order_moves_item_to_target_index() {
        let mut slots = vec!["a", "b", "c", "d"];
        assert!(move_slot_order(&mut slots, 0, 2));
        assert_eq!(slots, vec!["b", "c", "a", "d"]);
        assert!(move_slot_order(&mut slots, 3, 1));
        assert_eq!(slots, vec!["b", "d", "c", "a"]);
        assert!(!move_slot_order(&mut slots, 2, 2));
        assert!(!move_slot_order(&mut slots, 10, 1));
    }

    #[test]
    fn reorder_device_ids_preserves_unlisted_and_moves_target() {
        let make = |id: &str, online: bool| WirelessDevice {
            id: id.into(),
            name: id.into(),
            kind: DeviceKind::Mouse,
            transport: DeviceTransport::Bluetooth,
            online,
            battery: None,
            left: None,
            right: None,
            case: None,
        };
        let devices = vec![make("m1", true), make("k1", false), make("h1", true)];
        let order = reorder_device_ids(&[], &devices, "h1", "m1").unwrap();
        assert_eq!(order, vec!["h1", "m1", "k1"]);

        let next = reorder_device_ids(&order, &devices, "h1", "k1").unwrap();
        assert_eq!(next, vec!["m1", "k1", "h1"]);
    }

    #[test]
    fn desktop_widgets_and_aesthetics_tabs_keep_nav_and_header_tabs_visible() {
        let _window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let settings = ui.global::<Settings>();

        for page in [0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 13, 14, 15, 17] {
            settings.set_page(page);
            assert!(ui.get_default_nav_active(), "page {page} should highlight its sidebar group");
            assert!(ui.get_nav_tabs_visible(), "page {page} should keep the header tab bar visible");
        }
        for page in [11, 12] {
            settings.set_page(page);
            assert!(!ui.get_default_nav_active(), "extension page {page} should not highlight default sidebar groups");
            assert!(!ui.get_nav_tabs_visible(), "extension page {page} should use its own header tabs");
        }
    }
}

#[path = "persona.rs"]
mod persona;
pub(crate) use persona::recall;
#[path = "services.rs"]
mod services;

#[path = "material_controller.rs"]
mod material_controller;

#[path = "forms.rs"]
mod forms;

#[path = "widget_editor.rs"]
mod widget_editor;
