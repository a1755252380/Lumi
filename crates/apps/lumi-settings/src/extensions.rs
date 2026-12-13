use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use lumi_sdk::{
    PluginConfig, SettingField, SettingKind,
    pipe::{Pipe, management_name},
    rpc::Message,
};
use serde::Deserialize;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    ExtensionEntry, ExtensionField, Extensions, Settings, SettingsCenter, StorePluginEntry,
    pages::EXTENSIONS_TAB,
};

fn builtin_id(_id: &str) -> bool {
    false
}

#[derive(Deserialize)]
struct List {
    entries: Vec<Entry>,
    diagnostic: String,
    #[serde(default)]
    installed_id: String,
    #[serde(default)]
    reloaded: usize,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    name: String,
    version: String,
    state: String,
    detail: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    slots: Vec<lumi_sdk::SlotSpec>,
}

#[derive(Deserialize)]
struct StoreList {
    plugins: Vec<StorePlugin>,
    #[serde(default)]
    installed: BTreeMap<String, InstalledMeta>,
}

#[derive(Deserialize)]
struct StorePlugin {
    id: String,
    name: String,
    version: String,
    kind: String,
    #[serde(default)]
    description: String,
}

#[derive(Deserialize)]
struct InstalledMeta {
    version: String,
    #[serde(default)]
    source: String,
}

#[derive(Deserialize)]
struct ConfigForm {
    config: PluginConfig,
    schema: Vec<SettingField>,
}

struct Draft {
    plugin_id: String,
    form: ConfigForm,
    edits: BTreeMap<String, String>,
}

// Project the saved start and duration into a pair of clock controls.
const SHIFT_START: &str = "start_minute";
const SHIFT_END: &str = "work_minutes";
const SHIFT_HOURS: &str = "salary_hours";

fn clock_text(minutes: u64) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn parse_clock(text: &str) -> Option<u64> {
    let (hours, minutes) = text.trim().split_once(':')?;
    if hours.len() != 2 || minutes.len() != 2
        || !hours.bytes().chain(minutes.bytes()).all(|digit| digit.is_ascii_digit())
    {
        return None;
    }
    let hour = hours.parse::<u64>().ok().filter(|&hour| hour < 24)?;
    let minute = minutes.parse::<u64>().ok().filter(|&minute| minute < 60)?;
    Some(hour * 60 + minute)
}

fn set_clock_field(field: &mut ExtensionField, value: &str) {
    let (hour, minute) = value.split_once(':').unwrap_or_default();
    field.value = value.into();
    field.clock_hour = hour.into();
    field.clock_minute = minute.into();
}

fn shift_minutes(start: u64, end: u64) -> u64 {
    (end + 1440 - start - 1) % 1440 + 1
}

fn shift_hours_text(start: &str, end: &str) -> String {
    let Some((start, end)) = parse_clock(start).zip(parse_clock(end)) else {
        return "—".into();
    };
    let duration = shift_minutes(start, end);
    let mut label = format!("{} 小时", duration / 60);
    if duration % 60 != 0 {
        label.push_str(&format!(" {} 分钟", duration % 60));
    }
    if end <= start {
        label.push_str("（次日结束）");
    }
    label
}

impl Draft {
    fn salary_shift(&self) -> Option<(String, String)> {
        if self.plugin_id != "salary" {
            return None;
        }
        let saved = |key: &str| {
            let field = self.form.schema.iter().find(|field| field.key == key)?;
            self.form.config.values.get(key).or(field.default.as_ref())?.as_u64()
        };
        let start = saved(SHIFT_START)?.min(1439);
        let duration = saved(SHIFT_END)?.clamp(1, 1440);
        Some((
            self.edits.get(SHIFT_START).cloned().unwrap_or_else(|| clock_text(start)),
            self.edits.get(SHIFT_END).cloned().unwrap_or_else(|| clock_text((start + duration) % 1440)),
        ))
    }

    fn rows(&self) -> Vec<ExtensionField> {
        let mut fields: Vec<ExtensionField> = self.form
            .schema
            .iter()
            .map(|field| {
                let value = self
                    .form
                    .config
                    .values
                    .get(&field.key)
                    .or(field.default.as_ref());
                let (kind, initial) = match field.kind {
                    SettingKind::Boolean => (
                        0,
                        value.and_then(Value::as_bool).unwrap_or(false).to_string(),
                    ),
                    SettingKind::Enum => (1, value.and_then(Value::as_str).unwrap_or("").into()),
                    SettingKind::Text => (2, value.and_then(Value::as_str).unwrap_or("").into()),
                    SettingKind::Integer | SettingKind::Number => {
                        (3, value.map_or_else(String::new, Value::to_string))
                    }
                    SettingKind::Slider => (6, value.map_or_else(String::new, Value::to_string)),
                    SettingKind::SecretRef => {
                        (4, value.and_then(Value::as_str).unwrap_or("").into())
                    }
                    SettingKind::Rgb | SettingKind::Group => {
                        (5, value.map_or_else(String::new, Value::to_string))
                    }
                };
                let (min, step, steps) = field.slider().unwrap_or((0.0, 1.0, 1));
                let slide_index = ((initial.parse::<f64>().unwrap_or(min) - min) / step)
                    .round()
                    .clamp(0.0, f64::from(steps)) as f32;
                ExtensionField {
                    key: field.key.as_str().into(),
                    label: field.label.as_str().into(),
                    kind,
                    slide_min: min as f32,
                    slide_step: step as f32,
                    slide_max: steps as f32,
                    slide_index,
                    value: self
                        .edits
                        .get(&field.key)
                        .map_or(initial.as_str(), String::as_str)
                        .into(),
                    options: model(
                        field
                            .options
                            .iter()
                            .map(|item| item.as_str().into())
                            .collect::<Vec<SharedString>>(),
                    ),
                    ..Default::default()
                }
            })
            .collect();
        if let Some((start, end)) = self.salary_shift() {
            let index = fields.iter().position(|field| field.key == SHIFT_START || field.key == SHIFT_END).unwrap_or(0);
            fields.retain(|field| field.key != SHIFT_START && field.key != SHIFT_END);
            let clock = |key: &str, label: &str, value: &str| {
                let mut field = ExtensionField { key: key.into(), label: label.into(), kind: 7, ..Default::default() };
                set_clock_field(&mut field, value);
                field
            };
            fields.splice(index.min(fields.len())..index.min(fields.len()), [
                clock(SHIFT_START, "上班时间", &start),
                clock(SHIFT_END, "下班时间", &end),
                ExtensionField { key: SHIFT_HOURS.into(), label: "每日工时".into(), value: shift_hours_text(&start, &end).into(), kind: 8, ..Default::default() },
            ]);
        }
        fields
    }

    fn config(&self) -> io::Result<PluginConfig> {
        let mut config = self.form.config.clone();
        let shift = self.salary_shift();
        if let Some((start, end)) = &shift
            && (self.edits.contains_key(SHIFT_START) || self.edits.contains_key(SHIFT_END))
        {
            let (start, end) = parse_clock(start).zip(parse_clock(end))
                .ok_or_else(|| io::Error::other("请选择有效的上班和下班时间"))?;
            config.values.insert(SHIFT_START.into(), json!(start));
            config.values.insert(SHIFT_END.into(), json!(shift_minutes(start, end)));
        }
        for field in &self.form.schema {
            if shift.is_some() && matches!(field.key.as_str(), SHIFT_START | SHIFT_END) {
                continue;
            }
            let Some(edit) = self.edits.get(&field.key) else {
                continue;
            };
            if edit.is_empty() && !matches!(field.kind, SettingKind::Text) {
                config.values.remove(&field.key);
                continue;
            }
            let value = match field.kind {
                SettingKind::Text | SettingKind::SecretRef | SettingKind::Enum => json!(edit),
                _ => serde_json::from_str(edit)
                    .map_err(|_| io::Error::other(format!("{} 的值无效", field.label)))?,
            };
            config.values.insert(field.key.clone(), value);
        }
        Ok(config)
    }
}

fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches('v')
        .split('.')
        .map(|part| part.split('-').next().unwrap_or("0").parse().unwrap_or(0))
        .collect()
}

fn is_newer_version(remote: &str, local: &str) -> bool {
    parse_version(remote) > parse_version(local)
}

fn model<T: Clone + 'static>(values: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(values))
}

#[derive(Deserialize)]
struct InstallProgressFile {
    id: String,
    stage: String,
    percent: f32,
    downloaded: u64,
    total: u64,
}

fn format_bytes_mb(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB", (bytes as f64 / 1024.0).max(1.0))
    }
}

fn format_install_progress(p: &InstallProgressFile) -> (f32, String) {
    let pct = p.percent.clamp(0.0, 1.0);
    let label = match p.stage.as_str() {
        "preparing" => "正在获取插件信息…".to_owned(),
        "downloading" => {
            if p.total > 0 {
                format!("正在下载 {} / {}", format_bytes_mb(p.downloaded), format_bytes_mb(p.total))
            } else if p.downloaded > 0 {
                format!("正在下载 {}", format_bytes_mb(p.downloaded))
            } else {
                "正在连接下载服务器…".to_owned()
            }
        }
        "installing" => "正在校验并解压插件…".to_owned(),
        "reloading" => "正在重启插件服务…".to_owned(),
        _ => "正在更新插件…".to_owned(),
    };
    (pct, label)
}

pub(super) fn bind(ui: &SettingsCenter, status: impl Fn(&SettingsCenter, &str) + 'static) -> Timer {
    let draft = Rc::new(RefCell::new(None::<Draft>));
    let status = Rc::new(status);
    let progress_timer = Rc::new(Timer::default());
    let global = ui.global::<Extensions>();
    global.set_clock_hours(model((0..24).map(|hour| format!("{hour:02}").into()).collect()));
    global.set_clock_minutes(model((0..60).map(|minute| format!("{minute:02}").into()).collect()));
    let weak = ui.as_weak();
    let edit_draft = Rc::clone(&draft);
    global.on_edit(move |key, value| {
        let Some(ui) = weak.upgrade() else { return };
        let mut draft = edit_draft.borrow_mut();
        let Some(draft) = draft.as_mut() else { return };
        if draft
            .edits
            .get(key.as_str())
            .is_some_and(|current| current == value.as_str())
        {
            return;
        }
        draft.edits.insert(key.to_string(), value.to_string());
        let fields = ui.global::<Extensions>().get_fields();
        if let Some(index) = fields.iter().position(|field| field.kind == 7 && field.key == key)
            && let Some(mut field) = fields.row_data(index)
        {
            set_clock_field(&mut field, value.as_str());
            fields.set_row_data(index, field);
        }
        let update = if matches!(key.as_str(), SHIFT_START | SHIFT_END) {
            draft.salary_shift().map(|(start, end)| (SHIFT_HOURS, shift_hours_text(&start, &end).into()))
        } else {
            Some((key.as_str(), value))
        };
        if let Some((row_key, text)) = update
            && let Some(index) = fields.iter().position(|field| {
                field.key == row_key && matches!(field.kind, 0 | 8)
            })
        {
            if let Some(mut field) = fields.row_data(index) {
                field.value = text;
                fields.set_row_data(index, field);
            }
        }
    });
    let slide_draft = Rc::clone(&draft);
    global.on_slide(move |key, position| {
        let mut draft = slide_draft.borrow_mut();
        let Some(draft) = draft.as_mut() else { return };
        let Some((min, step, max)) = draft
            .form
            .schema
            .iter()
            .find(|field| field.key == key.as_str() && matches!(field.kind, SettingKind::Slider))
            .and_then(SettingField::slider)
        else {
            return;
        };
        let index = f64::from(position).round().clamp(0.0, f64::from(max));
        let value = (min + step * index).to_string();
        draft.edits.insert(key.to_string(), value);
    });
    let weak = ui.as_weak();
    let request_draft = Rc::clone(&draft);
    let request_status = Rc::clone(&status);
    let req_progress_timer = Rc::clone(&progress_timer);
    global.on_request(move |operation, id| {
        let Some(ui) = weak.upgrade() else { return };
        let global = ui.global::<Extensions>();
        if global.get_busy() {
            if operation == "open" {
                global.set_pending_plugin(id);
            }
            return;
        }
        let operation = if operation == "open" { "read".into() } else { operation };
        if operation == "read" && id == global.get_feature_id() {
            global.set_feature_error("".into());
        }
        if operation == "discard" {
            if let Some(draft) = request_draft.borrow_mut().as_mut() {
                draft.edits.clear();
                global.set_fields(model(draft.rows()));
            }
            global.set_request_revision(global.get_request_revision().wrapping_add(1));
            return;
        }
        if operation == "close" {
            *request_draft.borrow_mut() = None;
            global.set_selected("".into());
            global.set_selected_title("".into());
            global.set_schema("".into());
            global.set_fields(model(Vec::new()));
            global.set_request_revision(global.get_request_revision().wrapping_add(1));
            return;
        }
        let registry_url = global.get_registry_url().to_string();
        let params = match operation.as_str() {
            "save" => {
                if id != global.get_selected() { return; }
                let draft = request_draft.borrow();
                let Some(draft) = draft.as_ref() else { return };
                match draft.config() {
                    Ok(config) => json!({"id": id.as_str(), "config": config}),
                    Err(error) => {
                        request_status(&ui, &error.to_string());
                        return;
                    }
                }
            }
            "reset_settings" => {
                if id != global.get_selected() { return; }
                let draft = request_draft.borrow();
                let Some(draft) = draft.as_ref() else { return };
                let mut config = draft.form.config.clone();
                config.values.clear();
                json!({"id": id.as_str(), "config": config})
            }
            "store_list" => {
                if registry_url.trim().is_empty() {
                    json!({})
                } else {
                    json!({"url": registry_url.trim()})
                }
            }
            "store_install" => {
                if registry_url.trim().is_empty() {
                    json!({"id": id.as_str()})
                } else {
                    json!({"id": id.as_str(), "url": registry_url.trim()})
                }
            }
            "store_install_local" => json!({"path": id.as_str()}),
            _ => json!({"id": id.as_str()}),
        };
        global.set_busy(true);
        global.set_busy_operation(operation.clone());
        if operation == "store_install" {
            global.set_updating_plugin(id.clone());
            global.set_update_progress(0.04);
            global.set_update_status("正在连接插件源…".into());
            let poll_ui = ui.as_weak();
            let target_id = id.to_string();
            let progress_path = std::env::var_os("APPDATA")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(lumi_core::config::AppConfig::data_dir)
                .join("Lumi")
                .join("temp")
                .join("install-progress.json");
            req_progress_timer.start(TimerMode::Repeated, Duration::from_millis(120), move || {
                let Some(ui) = poll_ui.upgrade() else { return };
                let ext = ui.global::<Extensions>();
                if ext.get_updating_plugin() != target_id.as_str() {
                    return;
                }
                if let Ok(bytes) = std::fs::read(&progress_path)
                    && let Ok(progress) = serde_json::from_slice::<InstallProgressFile>(&bytes)
                    && progress.id == target_id
                {
                    let (pct, label) = format_install_progress(&progress);
                    ext.set_update_progress(pct);
                    ext.set_update_status(label.into());
                }
            });
        }
        let weak = ui.as_weak();
        thread::spawn(move || {
            let result = request(operation.as_str(), params).map(|result| result.to_string());
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let global = ui.global::<Extensions>();
                match result {
                    Ok(result) => global.invoke_completed(operation, id, result.into()),
                    Err(error) => global.invoke_completed(
                        operation,
                        id,
                        json!({"error": error.to_string()}).to_string().into(),
                    ),
                }
            });
        });
    });
    let weak = ui.as_weak();
    let done_progress_timer = Rc::clone(&progress_timer);
    global.on_completed(move |operation, id, payload| {
        let Some(ui) = weak.upgrade() else { return };
        let global = ui.global::<Extensions>();
        done_progress_timer.stop();
        global.set_busy(false);
        global.set_busy_operation("".into());
        global.set_updating_plugin("".into());
        global.set_update_progress(0.0);
        global.set_update_status("".into());
        global.set_request_revision(global.get_request_revision().wrapping_add(1));
        let result = serde_json::from_str::<Value>(payload.as_str()).and_then(|result| {
            if let Some(error) = result["error"].as_str() {
                if operation == "read" && !id.is_empty() && id == global.get_feature_id() {
                    global.set_feature_error(error.into());
                } else if operation == "list" {
                    global.set_entries(model(Vec::new()));
                    global.set_diagnostic(format!("扩展宿主不可用 · {error}").into());
                } else if operation == "store_list" {
                    global.set_store_entries(model(Vec::new()));
                    global.set_store_diagnostic(format!("无法获取插件市场索引 · {error}").into());
                } else {
                    status(&ui, error);
                }
                return Ok(());
            }
            match operation.as_str() {
                "read" => {
                    if builtin_id(id.as_str()) && id != global.get_feature_id() { return Ok(()); }
                    global.set_schema(result["schema"].to_string().into());
                    let form = serde_json::from_value(result)?;
                    let next = Draft {
                        plugin_id: id.to_string(),
                        form,
                        edits: BTreeMap::new(),
                    };
                    let rows = next.rows();
                    *draft.borrow_mut() = Some(next);
                    let title = global.get_entries().iter()
                        .find(|entry| entry.id == id)
                        .map(|entry| entry.title)
                        .or_else(|| global.get_store_entries().iter()
                            .find(|entry| entry.id == id)
                            .map(|entry| entry.title))
                        .unwrap_or_else(|| id.clone());
                    global.set_selected_title(title);
                    global.set_selected(id.clone());
                    global.set_fields(model(rows));
                }
                "save" | "reset_settings" => {
                    let config = serde_json::from_value(result["config"].clone())?;
                    if let Some(draft) = draft.borrow_mut().as_mut() {
                        draft.form.config = config;
                        draft.edits.clear();
                        global.set_fields(model(draft.rows()));
                    }
                    status(
                        &ui,
                        if result["queued"] == true {
                            "已保存，等待插件应用"
                        } else {
                            "已保存，下次启动时读取"
                        },
                    );
                }
                "store_list" => {
                    let store: StoreList = serde_json::from_value(result)?;
                    let empty = store.plugins.iter().all(|plugin| builtin_id(&plugin.id));
                    let entries: Vec<StorePluginEntry> = store
                        .plugins
                        .into_iter()
                        .filter(|item| !builtin_id(&item.id))
                        .map(|item| {
                            let installed_meta = store.installed.get(&item.id);
                            let installed = installed_meta.is_some();
                            let is_dev = installed_meta
                                .is_some_and(|meta| meta.source == "dev");
                            let updatable = installed_meta
                                .is_some_and(|meta| is_newer_version(&item.version, &meta.version));
                            let status_label = match installed_meta {
                                Some(meta) if is_dev => format!("开发版覆盖（v{}）", meta.version),
                                Some(meta) if updatable => {
                                    format!("有更新（v{} → v{}）", meta.version, item.version)
                                }
                                Some(meta) => format!("已安装（v{}）", meta.version),
                                None => "可安装".into(),
                            };
                            let action_label = if !installed {
                                "安装"
                            } else if updatable {
                                "更新"
                            } else {
                                "已安装"
                            };
                            let kind_label = if item.kind == "sidecar" {
                                "独立窗口"
                            } else {
                                "轻量数据"
                            };
                            let detail = if item.description.is_empty() {
                                format!("v{} · {kind_label}", item.version)
                            } else {
                                format!("v{} · {kind_label} · {}", item.version, item.description)
                            };
                            StorePluginEntry {
                                id: item.id.into(),
                                title: item.name.into(),
                                detail: detail.into(),
                                description: item.description.into(),
                                version: item.version.into(),
                                kind: item.kind.into(),
                                status_label: status_label.into(),
                                action_label: action_label.into(),
                                installed,
                                updatable,
                                is_dev,
                            }
                        })
                        .collect();
                    let detected_count = entries.len();
                    let updatable_count = entries.iter().filter(|entry| entry.updatable).count();
                    global.set_store_entries(model(entries));
                    global.set_store_diagnostic(
                        if empty {
                            "当前索引源或目录中暂无可用插件。".into()
                        } else {
                            "".into()
                        },
                    );
                    if detected_count > 0 && !global.get_registry_url().trim().is_empty() {
                        status(
                            &ui,
                            &if updatable_count > 0 {
                                format!("已检测到 {detected_count} 个插件（{updatable_count} 个可更新）")
                            } else {
                                format!("已检测到 {detected_count} 个插件，当前均为最新版本")
                            },
                        );
                    }
                }
                "open_panel" => {
                    let ok = result["ok"].as_bool().unwrap_or(false);
                    status(&ui, if ok { "已打开壁纸管理面板" } else { "插件未就绪，请确认已启用并运行" });
                }
                _ => {
                    let list: List = serde_json::from_value(result)?;
                    let installed_id = list.installed_id;
                    let reloaded = list.reloaded;
                    let selected_id = global.get_selected();
                    let selected_still_exists = !selected_id.is_empty()
                        && list
                            .entries
                            .iter()
                            .any(|entry| entry.id == selected_id.as_str());
                    if !selected_id.is_empty()
                        && (!selected_still_exists
                            || (operation == "reload" && id == selected_id))
                    {
                        *draft.borrow_mut() = None;
                        global.set_selected("".into());
                        global.set_selected_title("".into());
                        global.set_schema("".into());
                        global.set_fields(model(Vec::new()));
                    }
                    let empty = list.entries.iter().all(|entry| builtin_id(&entry.id));
                    global.set_entries(model(
                        list.entries
                            .into_iter()
                            .filter(|entry| !builtin_id(&entry.id))
                            .map(|entry| {
                                let (label, running) = match entry.state.as_str() {
                                    "running" => ("运行中", true),
                                    "starting" => ("启动中", true),
                                    "retrying" => ("等待重试", true),
                                    "failed" => ("启动失败", false),
                                    _ => ("已停止", false),
                                };
                                let is_dev = entry.source == "dev";
                                let origin = if is_dev { "开发版" } else { "已安装" };
                                ExtensionEntry {
                                    id: entry.id.into(),
                                    title: entry.name.into(),
                                    detail: format!("{origin} · v{}", entry.version).into(),
                                    version: entry.version.into(),
                                    kind: entry.kind.into(),
                                    state: entry.state.into(),
                                    slots: serde_json::to_string(&entry.slots).unwrap_or_default().into(),
                                    status_label: label.into(),
                                    diagnostic: entry.detail.into(),
                                    running,
                                    is_dev,
                                }
                            })
                            .collect(),
                    ));
                    let diagnostic = if empty && list.diagnostic.is_empty() {
                        "暂无已安装插件。可前往插件市场安装。".into()
                    } else {
                        list.diagnostic
                    };
                    global.set_diagnostic(diagnostic.into());
                    match operation.as_str() {
                        "scan" => {
                            if reloaded > 0 {
                                status(&ui, &format!("已重载 {reloaded} 个变更插件"));
                                // 若当前正打开某插件的配置抽屉且没有未保存编辑，自动刷新其 Schema 与版本。
                                if selected_still_exists
                                    && draft
                                        .borrow()
                                        .as_ref()
                                        .is_some_and(|current| current.edits.is_empty())
                                {
                                    global.invoke_request("read".into(), selected_id);
                                }
                            } else {
                                status(&ui, "已重新扫描插件，暂无变更");
                            }
                        }
                        "reload" => status(&ui, "已请求启动插件"),
                        "store_install" | "store_install_local" => {
                            status(&ui, "插件安装/更新完成");
                            global.set_active_tab(0);
                            global.invoke_request("read".into(), if installed_id.is_empty() { id.clone() } else { installed_id.into() });
                        }
                        "store_uninstall" => {
                            status(&ui, "插件已卸载");
                            if global.get_active_tab() == 1 {
                                global.invoke_request("store_list".into(), "".into());
                            }
                        }
                        _ => {}
                    }
                }
            }
            Ok(())
        });
        if let Err(error) = result {
            status(&ui, &format!("扩展宿主返回无效结果：{error}"));
        }
        let pending = global.get_pending_plugin();
        if !pending.is_empty() {
            global.set_pending_plugin("".into());
            if ui.global::<Settings>().get_page() == EXTENSIONS_TAB as i32 {
                global.invoke_request("open".into(), pending);
                return;
            }
        }
        let feature = global.get_feature_id();
        if !feature.is_empty() && global.get_selected() != feature
            && !(operation == "read" && id == feature)
        {
            global.invoke_request("read".into(), feature);
        } else if feature.is_empty() && ui.global::<Settings>().get_page() == EXTENSIONS_TAB as i32
            && builtin_id(global.get_selected().as_str())
        {
            global.invoke_request("close".into(), "".into());
            global.invoke_request("list".into(), "".into());
        }
    });

    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        if let Some(ui) = weak.upgrade()
            && ui.global::<Settings>().get_page() == EXTENSIONS_TAB as i32
            && ui.global::<Extensions>().get_selected().is_empty()
            && ui.global::<Extensions>().get_active_tab() == 0
            && !ui.global::<Extensions>().get_web_active()
        {
            ui.global::<Extensions>()
                .invoke_request("list".into(), "".into());
        }
    });
    timer
}

pub(crate) fn request(operation: &str, params: Value) -> io::Result<Value> {
    let (method, timeout) = match operation {
        "list" => ("extensions.list", Duration::from_secs(6)),
        "scan" => ("extensions.scan", Duration::from_secs(6)),
        "reload" => ("extensions.reload", Duration::from_secs(10)),
        "stop" => ("extensions.stop", Duration::from_secs(6)),
        "open_panel" => ("extensions.open_panel", Duration::from_secs(6)),
        "read" => ("config.read", Duration::from_secs(6)),
        "save" | "reset_settings" => ("config.write", Duration::from_secs(6)),
        "store_list" => ("store.list", Duration::from_secs(20)),
        "store_install" => ("store.install", Duration::from_secs(150)),
        "store_install_local" => ("store.install_local", Duration::from_secs(20)),
        "slots_inspect" => ("slots.inspect", Duration::from_secs(2)),
        "store_uninstall" => ("store.uninstall", Duration::from_secs(10)),
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unknown extension operation",
            ));
        }
    };
    let endpoint = management_name()?;
    let deadline = Instant::now() + Duration::from_millis(600);
    let mut pipe = loop {
        match Pipe::open(&endpoint, None) {
            Ok(pipe) => break pipe,
            Err(error)
                if error.kind() == io::ErrorKind::PermissionDenied
                    || Instant::now() >= deadline =>
            {
                return Err(error);
            }
            Err(_) => thread::sleep(Duration::from_millis(40)),
        }
    };
    pipe.send(
        &Message::call(Some(1), method, params),
        Duration::from_millis(500),
    )?;
    pipe.receive(timeout)?.result(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salary_shift_projects_old_minutes_and_saves_an_overnight_range() {
        let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../plugins/plugin-salary/manifest.json"
        )).unwrap();
        let mut draft = Draft {
            plugin_id: manifest.id,
            form: ConfigForm {
                config: serde_json::from_value(json!({
                    "schema_version": 1, "revision": 3,
                    "values": {"start_minute": 540, "work_minutes": 510, "monthly_pay": 12000}
                })).unwrap(),
                schema: manifest.settings_schema,
            },
            edits: BTreeMap::new(),
        };
        let rows = draft.rows();
        let value = |key: &str| rows.iter().find(|field| field.key == key).unwrap().value.as_str();
        assert_eq!(value(SHIFT_START), "09:00");
        assert_eq!(value(SHIFT_END), "17:30");
        assert_eq!(value(SHIFT_HOURS), "8 小时 30 分钟");
        assert_eq!(draft.config().unwrap().values, draft.form.config.values);

        draft.edits.insert(SHIFT_START.into(), "22:30".into());
        draft.edits.insert(SHIFT_END.into(), "07:15".into());
        let saved = draft.config().unwrap();
        assert_eq!(saved.values[SHIFT_START], 1350);
        assert_eq!(saved.values[SHIFT_END], 525);
        assert_eq!(saved.values["monthly_pay"], 12000);
        assert_eq!(shift_hours_text("22:30", "07:15"), "8 小时 45 分钟（次日结束）");
        assert_eq!(shift_hours_text("09:00", "09:00"), "24 小时（次日结束）");

        draft.edits.insert(SHIFT_END.into(), "24:00".into());
        assert!(draft.config().is_err());
    }
}
