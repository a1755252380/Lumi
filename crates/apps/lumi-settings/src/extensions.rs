use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    rc::Rc,
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use lumi_sdk::{
    PluginConfig, PluginIconSpec, SettingField, SettingKind,
    pipe::{Pipe, management_name},
    resolve_local_icon_path,
    rpc::{Message, PanelEmbed},
};
use serde::Deserialize;
use serde_json::{Value, json};
use slint::{Color, ComponentHandle, Image, Model, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    ExtensionEntry, ExtensionField, ExtensionRow, Extensions, Settings, SettingsCenter,
    StorePluginEntry, StorePluginRow, SidebarPlugin, Theme,
    pages::{EXTENSIONS_TAB, PLUGIN_SETTINGS_TAB},
};

static EMBEDDED_PLUGIN: Mutex<Option<String>> = Mutex::new(None);

pub(super) struct ExtensionTimers {
    _poll: Timer,
    _embed: Timer,
    _overlay: Timer,
    _native_panel: Timer,
}

pub(super) fn detach_embedded_panel() {
    crate::native_panel::unmount_active_panel();
    let id = EMBEDDED_PLUGIN.lock().ok().and_then(|mut slot| slot.take());
    if let Some(id) = id {
        let embed = PanelEmbed {
            parent_hwnd: 0,
            x: 0,
            y: 0,
            width: 0,
            height: 0,
            visible: false,
            dark_mode: false,
            accent_index: 0,
        };
        let _ = request("embed_panel", json!({"id": id, "embed": embed}));
    }
}

fn has_sidebar(ui: &SettingsCenter, id: &str) -> bool {
    !id.is_empty()
        && ui
            .global::<Extensions>()
            .get_sidebar_plugins()
            .iter()
            .any(|item| item.id == id)
}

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
    autostart: bool,
    #[serde(default)]
    runtime: Option<String>,
    #[serde(default)]
    icon: Option<PluginIconSpec>,
    #[serde(default)]
    summary: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    highlights: Vec<String>,
    #[serde(default)]
    latest_change: Option<String>,
    #[serde(default)]
    slots: Vec<lumi_sdk::SlotSpec>,
    #[serde(default)]
    standalone_window: bool,
    #[serde(default)]
    settings_sidebar: Option<SidebarSpec>,
}

#[derive(Deserialize)]
struct SidebarSpec {
    panel_slot: Option<String>,
    #[serde(default)]
    native_panel: bool,
    #[serde(default)]
    standalone_window: bool,
    #[serde(default)]
    icon: Option<String>,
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
    runtime: String,
    #[serde(default)]
    icon: PluginIconSpec,
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    highlights: Vec<String>,
    #[serde(default)]
    latest_change: String,
    #[serde(default)]
    size_bytes: u64,
    #[serde(default)]
    sha256: String,
}

fn parse_accent_color(hex: Option<&str>, fallback_id: &str) -> Color {
    if let Some(raw) = hex.map(str::trim)
        && raw.len() == 7
        && raw.starts_with('#')
        && let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&raw[1..3], 16),
            u8::from_str_radix(&raw[3..5], 16),
            u8::from_str_radix(&raw[5..7], 16),
        )
    {
        return Color::from_rgb_u8(r, g, b);
    }
    match fallback_id {
        "salary" => Color::from_rgb_u8(0xF5, 0xC1, 0x6C),
        "wallpaper" => Color::from_rgb_u8(0x63, 0x66, 0xF1),
        "notify" => Color::from_rgb_u8(0xA7, 0x8B, 0xFA),
        "netguard" => Color::from_rgb_u8(0x34, 0xD3, 0x99),
        "startup" => Color::from_rgb_u8(0x81, 0x8C, 0xF8),
        "ai-quota" => Color::from_rgb_u8(0xFB, 0x71, 0x85),
        _ => Color::from_rgb_u8(0x8B, 0x7C, 0xF6),
    }
}

fn default_icon_key(spec_key: &str, plugin_id: &str) -> String {
    let trimmed = spec_key.trim();
    if !trimmed.is_empty() {
        return trimmed.to_owned();
    }
    match plugin_id {
        "salary" => "coins",
        "wallpaper" => "layers",
        "notify" => "message",
        "netguard" => "shield",
        "startup" => "zap",
        "ai-quota" => "orbit",
        _ => "puzzle",
    }
    .to_owned()
}

fn format_size_label(bytes: u64) -> String {
    if bytes == 0 {
        return "—".into();
    }
    let kb = bytes as f64 / 1024.0;
    if kb < 1024.0 {
        format!("{kb:.0} KB")
    } else {
        format!("{:.1} MB", kb / 1024.0)
    }
}

fn plugin_tag_label(id: &str, kind: &str) -> &'static str {
    match id {
        "salary" | "notify" | "ai-quota" => "灵动岛",
        "wallpaper" => "桌面组件",
        "startup" | "netguard" => "Sidecar",
        _ if kind == "sidecar" => "Sidecar",
        _ => "扩展",
    }
}

fn load_store_icon(plugin_id: &str, version: &str, spec: &PluginIconSpec) -> (Image, bool) {
    let root = lumi_core::config::AppConfig::data_dir();
    let installed_dir = root.join("plugins").join(plugin_id);
    let cache_dir = root.join("cache").join("plugin-icons");
    let local_path = resolve_local_icon_path(
        plugin_id,
        version,
        spec,
        installed_dir.is_dir().then_some(installed_dir.as_path()),
        cache_dir.as_path(),
    );
    if let Some(path) = local_path
        && let Ok(img) = Image::load_from_path(&path)
    {
        return (img, true);
    }
    (Image::default(), false)
}

fn chunk_store_rows(entries: &[StorePluginEntry]) -> Vec<StorePluginRow> {
    entries
        .chunks(2)
        .map(|pair| StorePluginRow {
            left: pair[0].clone(),
            has_right: pair.len() > 1,
            right: pair.get(1).cloned().unwrap_or_default(),
        })
        .collect()
}

fn chunk_extension_rows(entries: &[ExtensionEntry]) -> Vec<ExtensionRow> {
    entries
        .chunks(2)
        .map(|pair| ExtensionRow {
            left: pair[0].clone(),
            has_right: pair.len() > 1,
            right: pair.get(1).cloned().unwrap_or_default(),
        })
        .collect()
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

fn shift_hours_text(start: &str, end: &str, unpaid: u64) -> String {
    let Some((start, end)) = parse_clock(start).zip(parse_clock(end)) else {
        return "—".into();
    };
    let duration = shift_minutes(start, end) - unpaid;
    let mut label = format!("{} 小时", duration / 60);
    if !duration.is_multiple_of(60) {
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

    // 用相对上班时间的偏移校验，夜班的午休也可跨过午夜。
    fn unpaid_minutes(&self, start: &str, end: &str) -> io::Result<u64> {
        let value = |key: &str| self.edits.get(key).cloned().or_else(|| self.baseline_value(key));
        if value("break_enabled").as_deref() != Some("true") {
            return Ok(0);
        }
        let clock = |text: &str| parse_clock(text).ok_or_else(|| io::Error::other("请选择有效的班次和午休时间"));
        let start = clock(start)?;
        let span = shift_minutes(start, clock(end)?);
        let offset = |key: &str| clock(&value(key).unwrap_or_default()).map(|v| (v + 1440 - start) % 1440);
        let from = offset("break_start")?;
        let to = offset("break_end")?;
        if from >= to || to > span || to - from == span {
            return Err(io::Error::other("午休须在班次内，且需保留有效工时"));
        }
        Ok(to - from)
    }

    fn hours_label(&self, start: &str, end: &str) -> String {
        match self.unpaid_minutes(start, end) {
            Ok(minutes) => shift_hours_text(start, end, minutes),
            Err(_) => "请检查午休时间".into(),
        }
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
            for field in &mut fields {
                if matches!(field.key.as_str(), "break_start" | "break_end") {
                    *field = clock(&field.key, &field.label, &field.value);
                }
            }
            fields.splice(index.min(fields.len())..index.min(fields.len()), [
                clock(SHIFT_START, "上班时间", &start),
                clock(SHIFT_END, "下班时间", &end),
                ExtensionField { key: SHIFT_HOURS.into(), label: "每日工时".into(), value: self.hours_label(&start, &end).into(), kind: 8, ..Default::default() },
            ]);
        }
        fields
    }

    fn baseline_value(&self, key: &str) -> Option<String> {
        if self.plugin_id == "salary" && matches!(key, SHIFT_START | SHIFT_END) {
            let saved = |field_key: &str| {
                let field = self.form.schema.iter().find(|field| field.key == field_key)?;
                self.form
                    .config
                    .values
                    .get(field_key)
                    .or(field.default.as_ref())?
                    .as_u64()
            };
            let start = saved(SHIFT_START)?.min(1439);
            let duration = saved(SHIFT_END)?.clamp(1, 1440);
            return Some(if key == SHIFT_START {
                clock_text(start)
            } else {
                clock_text((start + duration) % 1440)
            });
        }
        let field = self.form.schema.iter().find(|field| field.key == key)?;
        let value = self
            .form
            .config
            .values
            .get(&field.key)
            .or(field.default.as_ref());
        Some(match field.kind {
            SettingKind::Boolean => value.and_then(Value::as_bool).unwrap_or(false).to_string(),
            SettingKind::Enum | SettingKind::Text | SettingKind::SecretRef => {
                value.and_then(Value::as_str).unwrap_or("").to_string()
            }
            SettingKind::Integer
            | SettingKind::Number
            | SettingKind::Slider
            | SettingKind::Rgb
            | SettingKind::Group => value.map_or_else(String::new, Value::to_string),
        })
    }

    fn is_dirty(&self) -> bool {
        self.edits.iter().any(|(key, value)| {
            self.baseline_value(key)
                .is_none_or(|baseline| baseline != *value)
        })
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
        if let Some((start, end)) = shift {
            self.unpaid_minutes(&start, &end)?;
            let span = shift_minutes(parse_clock(&start).unwrap_or(0), parse_clock(&end).unwrap_or(0));
            let overtime = config.values.get("overtime_hours").and_then(Value::as_f64).unwrap_or(0.0);
            if span as f64 + overtime * 60.0 > 1440.0 {
                return Err(io::Error::other("班次含午休和加班不能超过 24 小时"));
            }
            // 插件应用配置前先在草稿中指出错误，保留尚未保存的其它字段。
            if config.values.get("skip_weekends").and_then(Value::as_bool).unwrap_or(true)
                && config.values.get("weekend_mode").and_then(Value::as_str) == Some("alternate")
            {
                use chrono::Datelike;
                let anchor = self.edits.get("working_saturday").cloned()
                    .or_else(|| self.baseline_value("working_saturday")).unwrap_or_default();
                if !chrono::NaiveDate::parse_from_str(anchor.trim(), "%Y-%m-%d")
                    .is_ok_and(|day| day.weekday() == chrono::Weekday::Sat)
                {
                    return Err(io::Error::other("大小周基准须是有效的周六，格式 YYYY-MM-DD"));
                }
            }
            let mut dates = std::collections::BTreeSet::new();
            let records = config.values.get("overtime_dates").and_then(Value::as_str).unwrap_or_default();
            for entry in records.split([',', '，', ';', '；', '\n']).map(str::trim).filter(|v| !v.is_empty()) {
                let (date, hours) = entry.split_once('=')
                    .ok_or_else(|| io::Error::other("单日加班格式为 YYYY-MM-DD=小时"))?;
                let date = chrono::NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d")
                    .map_err(|_| io::Error::other("加班日期无效"))?;
                let hours = hours.trim().parse::<f64>().ok().filter(|h| (0.0..=12.0).contains(h))
                    .ok_or_else(|| io::Error::other("单日加班应为 0 至 12 小时"))?;
                if !dates.insert(date) || span * 60 + (hours * 3600.0).round() as u64 > 86400 {
                    return Err(io::Error::other(format!("{date} 加班日期重复或班次超过 24 小时")));
                }
            }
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

/// 将受控字段（布尔开关、枚举下拉框、时钟选择器、派生只读值）的编辑结果回写到 Slint 表单模型。
fn sync_edited_field(
    fields: &ModelRc<ExtensionField>,
    draft: &Draft,
    key: &str,
    value: SharedString,
) {
    if let Some(index) = fields.iter().position(|field| field.kind == 7 && field.key == key)
        && let Some(mut field) = fields.row_data(index)
    {
        set_clock_field(&mut field, value.as_str());
        fields.set_row_data(index, field);
    }
    if draft.plugin_id == "salary"
        && matches!(key, SHIFT_START | SHIFT_END | "break_start" | "break_end" | "break_enabled")
        && let Some((start, end)) = draft.salary_shift()
        && let Some(index) = fields.iter().position(|field| field.key == SHIFT_HOURS)
        && let Some(mut field) = fields.row_data(index)
    {
        field.value = draft.hours_label(&start, &end).into();
        fields.set_row_data(index, field);
    }
    if let Some(index) = fields
            .iter()
            .position(|field| field.key == key && matches!(field.kind, 0 | 1 | 8))
        && let Some(mut field) = fields.row_data(index)
    {
        field.value = value;
        fields.set_row_data(index, field);
    }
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

fn install_progress_path() -> std::path::PathBuf {
    std::env::var_os("APPDATA")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(lumi_core::config::AppConfig::data_dir)
        .join("Lumi/temp/install-progress.json")
}

fn build_installed_entries(entries: Vec<Entry>) -> Vec<ExtensionEntry> {
    entries
        .into_iter()
        .filter(|entry| !builtin_id(&entry.id))
        .map(|entry| {
            let (label, running) = match entry.state.as_str() {
                "running" => ("运行中", true),
                "starting" => ("启动中", true),
                "retrying" => ("等待重试", true),
                "failed" => ("启动失败", false),
                _ if !entry.autostart => ("按需待命", false),
                _ => ("已停止", false),
            };
            let is_dev = entry.source == "dev";
            let origin = if is_dev { "开发版" } else { "已安装" };
            let in_sidebar = entry.settings_sidebar.is_some();
            let icon_spec = entry.icon.unwrap_or_default();
            let icon_key = default_icon_key(&icon_spec.key, &entry.id);
            let icon_accent = parse_accent_color(icon_spec.accent.as_deref(), &entry.id);
            let (icon_image, has_custom_icon) =
                load_store_icon(&entry.id, &entry.version, &icon_spec);
            let runtime_label = match entry.runtime.as_deref() {
                Some(rt) if rt.eq_ignore_ascii_case("sidecar") => "Sidecar 进程".to_owned(),
                Some(rt) if !rt.trim().is_empty() => rt.to_owned(),
                _ if entry.kind == "sidecar" => "Sidecar 进程".to_owned(),
                _ => "轻量数据".to_owned(),
            };
            let summary = entry
                .summary
                .as_deref()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| entry.description.as_deref().filter(|s| !s.trim().is_empty()))
                .unwrap_or("")
                .to_owned();
            let description = entry.description.unwrap_or_default();
            let highlights = model(
                entry
                    .highlights
                    .into_iter()
                    .map(SharedString::from)
                    .collect::<Vec<_>>(),
            );
            let latest_change = entry.latest_change.unwrap_or_default();
            let tag_label = plugin_tag_label(&entry.id, &entry.kind);
            ExtensionEntry {
                id: entry.id.into(),
                title: entry.name.into(),
                detail: format!("{origin} · v{}", entry.version).into(),
                summary: summary.into(),
                description: description.into(),
                version: entry.version.into(),
                kind: entry.kind.into(),
                runtime_label: runtime_label.into(),
                tag_label: tag_label.into(),
                highlights,
                latest_change: latest_change.into(),
                state: entry.state.into(),
                slots: serde_json::to_string(&entry.slots).unwrap_or_default().into(),
                status_label: label.into(),
                diagnostic: entry.detail.into(),
                running,
                is_dev,
                in_sidebar,
                standalone_window: entry.standalone_window,
                icon_key: icon_key.into(),
                icon_image,
                has_custom_icon,
                icon_accent,
            }
        })
        .collect()
}

/// 根据最新已安装列表原地同步插件市场条目状态、可更新计数和详情弹窗，避免额外网络刷新。
fn sync_store_entries_with_installed(ui: &SettingsCenter, installed_entries: &[ExtensionEntry]) {
    let global = ui.global::<Extensions>();
    let current = global.get_store_entries();
    if current.row_count() == 0 {
        global.set_updatable_count(0);
        return;
    }
    let updated_entries: Vec<StorePluginEntry> = current
        .iter()
        .map(|mut entry| {
            if let Some(inst) = installed_entries.iter().find(|item| item.id == entry.id) {
                let updatable = is_newer_version(entry.latest_version.as_str(), inst.version.as_str());
                entry.installed = true;
                entry.version = inst.version.clone();
                entry.is_dev = inst.is_dev;
                entry.running = inst.running;
                entry.in_sidebar = inst.in_sidebar;
                entry.standalone_window = inst.standalone_window;
                entry.updatable = updatable;
                entry.status_label = if inst.is_dev {
                    format!("开发版覆盖（v{}）", inst.version)
                } else if updatable {
                    format!("有更新（v{} → v{}）", inst.version, entry.latest_version)
                } else {
                    format!("已安装（v{}）", inst.version)
                }
                .into();
                entry.action_label = if updatable { "更新" } else { "已安装" }.into();
            } else {
                entry.installed = false;
                entry.updatable = false;
                entry.is_dev = false;
                entry.running = false;
                entry.in_sidebar = false;
                entry.standalone_window = false;
                entry.version = entry.latest_version.clone();
                entry.status_label = "可安装".into();
                entry.action_label = "安装".into();
            }
            entry
        })
        .collect();
    let updatable_count = updated_entries
        .iter()
        .filter(|entry| entry.installed && entry.updatable)
        .count() as i32;
    let rows = chunk_store_rows(&updated_entries);
    if global.get_detail_open() {
        let open_id = global.get_detail_plugin().id;
        if let Some(updated) = updated_entries.iter().find(|entry| entry.id == open_id) {
            global.set_detail_plugin(updated.clone());
        }
    }
    global.set_store_entries(model(updated_entries));
    global.set_store_rows(model(rows));
    global.set_updatable_count(updatable_count);
}

fn format_batch_update_summary(succeeded: usize, failed: &[(String, String)]) -> String {
    if failed.is_empty() {
        format!("已全部更新 {succeeded} 个插件")
    } else if succeeded == 0 {
        format!("全部更新失败（{}）：{}", failed[0].0, failed[0].1)
    } else {
        format!(
            "已更新 {succeeded} 个插件，{} 个失败（{}）",
            failed.len(),
            failed[0].0
        )
    }
}

// 独立导航回调：切换页面时需要调用 request 关闭旧草稿并读取新配置，避免递归调用同一 Slint 回调。
fn bind_sidebar(ui: &SettingsCenter) {
    let weak = ui.as_weak();
    ui.global::<Extensions>().on_open_sidebar(move |id| {
        if let Some(ui) = weak.upgrade() && !ui.global::<Extensions>().get_busy() {
            open_sidebar(&ui, id);
        }
    });
    let weak_open = ui.as_weak();
    ui.global::<Extensions>().on_open_detail(move |id| {
        if let Some(ui) = weak_open.upgrade() {
            let global = ui.global::<Extensions>();
            if let Some(mut entry) = global
                .get_store_entries()
                .iter()
                .find(|item| item.id == id)
            {
                if let Some(inst) = global.get_entries().iter().find(|item| item.id == id) {
                    entry.running = inst.running;
                    entry.standalone_window = inst.standalone_window;
                    entry.in_sidebar = inst.in_sidebar;
                }
                global.set_detail_plugin(entry);
                global.set_detail_open(true);
            } else if let Some(entry) = global.get_entries().iter().find(|item| item.id == id) {
                global.set_detail_plugin(StorePluginEntry {
                    id: entry.id,
                    title: entry.title,
                    detail: entry.detail,
                    summary: entry.summary,
                    description: entry.description,
                    version: entry.version.clone(),
                    latest_version: entry.version,
                    kind: entry.kind,
                    runtime_label: entry.runtime_label,
                    tag_label: entry.tag_label,
                    size_label: "—".into(),
                    verify_label: if entry.is_dev { "开发版".into() } else { "已安装".into() },
                    highlights: entry.highlights,
                    latest_change: entry.latest_change,
                    status_label: entry.status_label,
                    action_label: "已安装".into(),
                    installed: true,
                    updatable: false,
                    running: entry.running,
                    is_dev: entry.is_dev,
                    in_sidebar: entry.in_sidebar,
                    standalone_window: entry.standalone_window,
                    icon_key: entry.icon_key,
                    icon_image: entry.icon_image,
                    has_custom_icon: entry.has_custom_icon,
                    icon_accent: entry.icon_accent,
                });
                global.set_detail_open(true);
            }
        }
    });
    let weak_close = ui.as_weak();
    ui.global::<Extensions>().on_close_detail(move || {
        if let Some(ui) = weak_close.upgrade() {
            ui.global::<Extensions>().set_detail_open(false);
        }
    });
}

fn open_sidebar(ui: &SettingsCenter, id: SharedString) {
    let global = ui.global::<Extensions>();
    let Some(plugin) = global.get_sidebar_plugins().iter().find(|item| item.id == id) else {
        return;
    };
    let default_tab = if plugin.panel_slot.is_empty() && !plugin.native_panel { 1 } else { 0 };
    if global.get_feature_id().is_empty() {
        global.invoke_request("close".into(), "".into());
    }
    ui.global::<Settings>().invoke_navigate(PLUGIN_SETTINGS_TAB as i32);
    global.set_plugin_tab(default_tab);
    global.set_active_plugin(plugin);
    global.set_feature_id(id.clone());
    global.invoke_request("read".into(), id);
}

fn sidebar_items(entries: &[Entry]) -> Vec<SidebarPlugin> {
    entries.iter().filter_map(|entry| {
        let spec = entry.settings_sidebar.as_ref()?;
        Some(SidebarPlugin {
            id: entry.id.as_str().into(),
            title: entry.name.as_str().into(),
            icon: spec.icon.as_deref().unwrap_or_default().into(),
            panel_slot: spec.panel_slot.as_deref().unwrap_or_default().into(),
            native_panel: spec.native_panel,
            standalone_window: spec.standalone_window,
            running: entry.state == "running",
        })
    }).collect()
}

fn sync_sidebar(ui: &SettingsCenter, entries: &[Entry]) {
    let global = ui.global::<Extensions>();
    let plugins = sidebar_items(entries);
    let active = global.get_feature_id();
    if !active.is_empty() {
        if let Some(item) = plugins.iter().find(|item| item.id == active) {
            global.set_active_plugin(item.clone());
        } else {
            // 卸载或取消声明后不能继续向旧插件提交配置。
            ui.global::<Settings>().invoke_navigate(EXTENSIONS_TAB as i32);
        }
    }
    if !global.get_sidebar_plugins().iter().eq(plugins.iter().cloned()) {
        global.set_sidebar_plugins(model(plugins.clone()));
    }
    // 已融入侧边栏的插件不再使用扩展中心的配置抽屉。
    let selected = global.get_selected();
    if active.is_empty()
        && !selected.is_empty()
        && plugins.iter().any(|item| item.id == selected)
    {
        global.invoke_request("close".into(), "".into());
    }
}

// 独立读取导航，不占用扩展中心的 busy 状态，也不覆盖表单草稿。
fn refresh_sidebar(ui: &SettingsCenter, pending: &std::sync::Arc<std::sync::atomic::AtomicBool>) {
    use std::sync::atomic::Ordering;
    let global = ui.global::<Extensions>();
    if global.get_busy() || pending.swap(true, Ordering::AcqRel) {
        return;
    }
    let revision = global.get_request_revision();
    let weak = ui.as_weak();
    let pending = pending.clone();
    thread::spawn(move || {
        let list = request("list", json!({})).ok()
            .and_then(|value| serde_json::from_value::<List>(value).ok());
        let _ = weak.upgrade_in_event_loop(move |ui| {
            pending.store(false, Ordering::Release);
            let global = ui.global::<Extensions>();
            if let Some(list) = list
                && !global.get_busy() && global.get_request_revision() == revision
            {
                sync_sidebar(&ui, &list.entries);
            }
        });
    });
}

pub(super) fn bind(ui: &SettingsCenter, status: impl Fn(&SettingsCenter, &str) + 'static) -> ExtensionTimers {
    bind_sidebar(ui);
    let draft = Rc::new(RefCell::new(None::<Draft>));
    let detached_plugins = Rc::new(RefCell::new(BTreeMap::<String, u64>::new()));
    let status = Rc::new(status);
    let native_status: crate::native_panel::StatusCallback = status.clone();
    let native_panel_timer = crate::native_panel::bind(ui, native_status);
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
        if draft.baseline_value(key.as_str()).as_deref() == Some(value.as_str()) {
            draft.edits.remove(key.as_str());
        } else {
            draft.edits.insert(key.to_string(), value.to_string());
        }
        let global = ui.global::<Extensions>();
        global.set_dirty(draft.is_dirty());
        let fields = global.get_fields();
        sync_edited_field(&fields, draft, key.as_str(), value);
    });
    let slide_weak = ui.as_weak();
    let slide_draft = Rc::clone(&draft);
    global.on_slide(move |key, position| {
        let Some(ui) = slide_weak.upgrade() else { return };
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
        if draft.baseline_value(key.as_str()).as_deref() == Some(value.as_str()) {
            draft.edits.remove(key.as_str());
        } else {
            draft.edits.insert(key.to_string(), value.clone());
        }
        let global = ui.global::<Extensions>();
        global.set_dirty(draft.is_dirty());
        let fields = global.get_fields();
        if let Some(row) = fields.iter().position(|field| field.kind == 6 && field.key == key)
            && let Some(mut field) = fields.row_data(row)
        {
            field.slide_index = index as f32;
            field.value = value.into();
            fields.set_row_data(row, field);
        }
    });
    let weak = ui.as_weak();
    let request_draft = Rc::clone(&draft);
    let request_detached = Rc::clone(&detached_plugins);
    let request_status = Rc::clone(&status);
    global.on_request(move |operation, id| {
        let Some(ui) = weak.upgrade() else { return };
        let global = ui.global::<Extensions>();
        if operation == "recall_panel" {
            request_detached.borrow_mut().remove(id.as_str());
            if global.get_feature_id() == id {
                global.set_active_detached(false);
            }
            return;
        }
        if global.get_busy() && operation != "close" {
            if operation == "open" {
                global.set_pending_plugin(id);
            }
            return;
        }
        let operation = if operation == "open" { "read".into() } else { operation };
        // 已融入侧边栏的插件不再具备配置抽屉，忽略来自扩展中心的抽屉读取请求。
        if operation == "read"
            && global.get_feature_id().is_empty()
            && has_sidebar(&ui, id.as_str())
        {
            return;
        }
        if operation == "read" && id == global.get_feature_id() {
            global.set_feature_error("".into());
        }
        if operation == "discard" {
            if let Some(draft) = request_draft.borrow_mut().as_mut() {
                draft.edits.clear();
                global.set_fields(model(draft.rows()));
            }
            global.set_dirty(false);
            global.set_request_revision(global.get_request_revision().wrapping_add(1));
            return;
        }
        if operation == "close" {
            *request_draft.borrow_mut() = None;
            global.set_dirty(false);
            global.set_selected("".into());
            global.set_selected_title("".into());
            global.set_schema("".into());
            global.set_fields(model(Vec::new()));
            global.set_request_revision(global.get_request_revision().wrapping_add(1));
            return;
        }
        let registry_url = global.get_registry_url().to_string();
        if operation == "store_update_all" {
            let targets: Vec<(String, String)> = global
                .get_store_entries()
                .iter()
                .filter(|entry| entry.installed && entry.updatable)
                .map(|entry| (entry.id.to_string(), entry.title.to_string()))
                .collect();
            if targets.is_empty() {
                request_status(&ui, "当前所有已安装插件均为最新版本");
                return;
            }
            let total = targets.len() as i32;
            let first_id = targets[0].0.clone();
            global.set_busy(true);
            global.set_busy_operation("store_update_all".into());
            global.set_batch_update_total(total);
            global.set_batch_update_index(1);
            global.set_updating_plugin(first_id.as_str().into());
            global.set_update_progress(0.04);
            global.set_update_status("正在连接插件源…".into());

            let current_target = std::sync::Arc::new(Mutex::new(first_id));
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let poll_ui = ui.as_weak();
            let poll_target = std::sync::Arc::clone(&current_target);
            let poll_stop = std::sync::Arc::clone(&stop);
            thread::spawn(move || {
                let progress_path = install_progress_path();
                while !poll_stop.load(std::sync::atomic::Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(120));
                    let active_id = poll_target.lock().ok().map(|guard| guard.clone());
                    if let Some(active_id) = active_id
                        && let Ok(bytes) = std::fs::read(&progress_path)
                        && let Ok(progress) = serde_json::from_slice::<InstallProgressFile>(&bytes)
                        && progress.id == active_id
                    {
                        let (pct, label) = format_install_progress(&progress);
                        let done = std::sync::Arc::clone(&poll_stop);
                        if poll_ui
                            .upgrade_in_event_loop(move |ui| {
                                if !done.load(std::sync::atomic::Ordering::Acquire) {
                                    let ext = ui.global::<Extensions>();
                                    ext.set_update_progress(pct);
                                    ext.set_update_status(label.into());
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            });

            let weak = ui.as_weak();
            thread::spawn(move || {
                let mut succeeded = 0usize;
                let mut failed: Vec<(String, String)> = Vec::new();
                for (index, (plugin_id, title)) in targets.into_iter().enumerate() {
                    if let Ok(mut guard) = current_target.lock() {
                        *guard = plugin_id.clone();
                    }
                    let ui_id = plugin_id.clone();
                    let step = (index + 1) as i32;
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        let ext = ui.global::<Extensions>();
                        ext.set_batch_update_index(step);
                        ext.set_updating_plugin(ui_id.into());
                        ext.set_update_progress(0.04);
                        ext.set_update_status("正在连接插件源…".into());
                    });
                    let params = if registry_url.trim().is_empty() {
                        json!({"id": plugin_id.as_str()})
                    } else {
                        json!({"id": plugin_id.as_str(), "url": registry_url.trim()})
                    };
                    match request("store_install", params) {
                        Ok(value) => {
                            succeeded += 1;
                            if let Ok(list) = serde_json::from_value::<List>(value) {
                                let _ = weak.upgrade_in_event_loop(move |ui| {
                                    let ext = ui.global::<Extensions>();
                                    sync_sidebar(&ui, &list.entries);
                                    let empty = list.entries.iter().all(|entry| builtin_id(&entry.id));
                                    let installed_entries = build_installed_entries(list.entries);
                                    let entry_rows = chunk_extension_rows(&installed_entries);
                                    sync_store_entries_with_installed(&ui, &installed_entries);
                                    ext.set_entries(model(installed_entries));
                                    ext.set_entry_rows(model(entry_rows));
                                    let diagnostic = if empty && list.diagnostic.is_empty() {
                                        "暂无已安装插件。可前往插件市场安装。".into()
                                    } else {
                                        list.diagnostic
                                    };
                                    ext.set_diagnostic(diagnostic.into());
                                });
                            }
                        }
                        Err(error) => {
                            failed.push((title, error.to_string()));
                        }
                    }
                }
                stop.store(true, std::sync::atomic::Ordering::Release);
                let payload = json!({
                    "succeeded": succeeded,
                    "failed": failed,
                })
                .to_string();
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.global::<Extensions>().invoke_completed(
                        "store_update_all".into(),
                        "".into(),
                        payload.into(),
                    );
                });
            });
            return;
        }
        let params = match operation.as_str() {
            "open_panel" if !id.is_empty() && id == global.get_feature_id() => {
                let active = global.get_active_plugin();
                if active.id != id || active.panel_slot.is_empty() { return; }
                json!({"id": id.as_str(), "slot": active.panel_slot.as_str()})
            }
            "open_standalone" if !id.is_empty() => {
                let active = global.get_active_plugin();
                if active.id == id && !active.native_panel && !active.panel_slot.is_empty() {
                    request_detached.borrow_mut().insert(id.to_string(), u64::MAX);
                    global.set_active_detached(true);
                }
                json!({"id": id.as_str()})
            }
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
        let mut progress_stop = None;
        if operation == "store_install" {
            global.set_updating_plugin(id.clone());
            global.set_update_progress(0.04);
            global.set_update_status("正在连接插件源…".into());
            let poll_ui = ui.as_weak();
            let target_id = id.to_string();
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            progress_stop = Some(stop.clone());
            // 文件读取不占用 Slint 线程。任务结束和窗口销毁都必须停止轮询。
            thread::spawn(move || {
                let progress_path = install_progress_path();
                while !stop.load(std::sync::atomic::Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(120));
                    if let Ok(bytes) = std::fs::read(&progress_path)
                        && let Ok(progress) = serde_json::from_slice::<InstallProgressFile>(&bytes)
                        && progress.id == target_id
                    {
                        let (pct, label) = format_install_progress(&progress);
                        let done = stop.clone();
                        if poll_ui.upgrade_in_event_loop(move |ui| {
                            if !done.load(std::sync::atomic::Ordering::Acquire) {
                                let ext = ui.global::<Extensions>();
                                ext.set_update_progress(pct);
                                ext.set_update_status(label.into());
                            }
                        }).is_err() { break; }
                    }
                }
            });
        }
        let weak = ui.as_weak();
        let feature = global.get_feature_id();
        thread::spawn(move || {
            let result = request(operation.as_str(), params).map(|result| result.to_string());
            if let Some(stop) = progress_stop {
                stop.store(true, std::sync::atomic::Ordering::Release);
            }
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let global = ui.global::<Extensions>();
                // 离开独立页后丢弃延迟返回的表单，避免在扩展中心误开抽屉。
                if operation == "read" && !feature.is_empty() && feature != global.get_feature_id() {
                    global.invoke_completed("stale".into(), id, "{}".into());
                    return;
                }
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
    let completed_detached = Rc::clone(&detached_plugins);
    global.on_completed(move |operation, id, payload| {
        let Some(ui) = weak.upgrade() else { return };
        let global = ui.global::<Extensions>();
        global.set_busy(false);
        global.set_busy_operation("".into());
        global.set_updating_plugin("".into());
        global.set_update_progress(0.0);
        global.set_update_status("".into());
        global.set_batch_update_index(0);
        global.set_batch_update_total(0);
        global.set_request_revision(global.get_request_revision().wrapping_add(1));
        let result = serde_json::from_str::<Value>(payload.as_str()).and_then(|result| {
            if let Some(error) = result["error"].as_str() {
                if operation == "read" && !id.is_empty() && id == global.get_feature_id() {
                    global.set_feature_error(error.into());
                } else if operation == "list" {
                    global.set_entries(model(Vec::new()));
                    global.set_entry_rows(model(Vec::new()));
                    global.set_diagnostic(format!("扩展宿主不可用 · {error}").into());
                } else if operation == "store_list" {
                    global.set_store_entries(model(Vec::new()));
                    global.set_store_rows(model(Vec::new()));
                    global.set_updatable_count(0);
                    global.set_store_diagnostic(format!("无法获取插件市场索引 · {error}").into());
                } else {
                    status(&ui, error);
                }
                return Ok(());
            }
            match operation.as_str() {
                "stale" => {}
                "read" => {
                    if (builtin_id(id.as_str()) || has_sidebar(&ui, id.as_str()))
                        && id != global.get_feature_id()
                    {
                        return Ok(());
                    }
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
                    let title = if id == global.get_feature_id() {
                        global.get_active_plugin().title
                    } else { title };
                    global.set_selected_title(title);
                    global.set_selected(id.clone());
                    global.set_dirty(false);
                    global.set_fields(model(rows));
                }
                "save" | "reset_settings" => {
                    let config = serde_json::from_value(result["config"].clone())?;
                    if let Some(draft) = draft.borrow_mut().as_mut() {
                        draft.form.config = config;
                        draft.edits.clear();
                        global.set_fields(model(draft.rows()));
                    }
                    global.set_dirty(false);
                    if operation == "save" {
                        global.set_save_revision(global.get_save_revision().wrapping_add(1));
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
                            let runtime_label = if !item.runtime.trim().is_empty() {
                                if item.runtime.eq_ignore_ascii_case("sidecar") {
                                    "Sidecar 进程".to_owned()
                                } else {
                                    item.runtime.clone()
                                }
                            } else if item.kind == "sidecar" {
                                "Sidecar 进程".to_owned()
                            } else {
                                "轻量数据".to_owned()
                            };
                            let summary = if !item.summary.trim().is_empty() {
                                item.summary.clone()
                            } else {
                                item.description.clone()
                            };
                            let detail = if summary.is_empty() {
                                format!("v{} · {kind_label}", item.version)
                            } else {
                                format!("v{} · {kind_label} · {summary}", item.version)
                            };
                            let icon_key = default_icon_key(&item.icon.key, &item.id);
                            let icon_accent = parse_accent_color(item.icon.accent.as_deref(), &item.id);
                            let (icon_image, has_custom_icon) =
                                load_store_icon(&item.id, &item.version, &item.icon);
                            let verify_label = if item.sha256.len() == 64 && item.sha256.bytes().all(|b| b == b'0') {
                                "本地目录"
                            } else if item.sha256.len() == 64 {
                                "SHA-256 已通过"
                            } else {
                                "官方索引"
                            };
                            let highlights = model(
                                item.highlights
                                    .into_iter()
                                    .map(SharedString::from)
                                    .collect::<Vec<_>>(),
                            );
                            let in_sidebar = has_sidebar(&ui, &item.id);
                            StorePluginEntry {
                                id: item.id.clone().into(),
                                title: item.name.into(),
                                detail: detail.into(),
                                summary: summary.into(),
                                description: item.description.into(),
                                version: installed_meta
                                    .map_or(item.version.as_str(), |meta| meta.version.as_str())
                                    .into(),
                                latest_version: item.version.into(),
                                kind: item.kind.clone().into(),
                                runtime_label: runtime_label.into(),
                                tag_label: plugin_tag_label(&item.id, &item.kind).into(),
                                size_label: format_size_label(item.size_bytes).into(),
                                verify_label: verify_label.into(),
                                highlights,
                                latest_change: item.latest_change.into(),
                                status_label: status_label.into(),
                                action_label: action_label.into(),
                                installed,
                                updatable,
                                running: false,
                                is_dev,
                                in_sidebar,
                                standalone_window: false,
                                icon_key: icon_key.into(),
                                icon_image,
                                has_custom_icon,
                                icon_accent,
                            }
                        })
                        .collect();
                    let detected_count = entries.len();
                    let updatable_count = entries.iter().filter(|entry| entry.updatable).count();
                    let rows = chunk_store_rows(&entries);
                    if global.get_detail_open() {
                        let open_id = global.get_detail_plugin().id;
                        if let Some(updated) = entries.iter().find(|entry| entry.id == open_id) {
                            global.set_detail_plugin(updated.clone());
                        }
                    }
                    global.set_store_entries(model(entries));
                    global.set_store_rows(model(rows));
                    global.set_updatable_count(updatable_count as i32);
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
                "store_update_all" => {
                    let succeeded = result["succeeded"].as_u64().unwrap_or(0) as usize;
                    let failed: Vec<(String, String)> = result["failed"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| {
                                    let arr = item.as_array()?;
                                    Some((
                                        arr.first()?.as_str()?.to_owned(),
                                        arr.get(1)?.as_str()?.to_owned(),
                                    ))
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    status(&ui, &format_batch_update_summary(succeeded, &failed));
                }
                "open_panel" => {
                    let ok = result["ok"].as_bool().unwrap_or(false);
                    status(&ui, if ok { "已请求打开管理面板" } else { "插件未就绪，请确认已启用并运行" });
                }
                "open_standalone" => {
                    let ok = result["ok"].as_bool().unwrap_or(false);
                    if !ok {
                        completed_detached.borrow_mut().remove(id.as_str());
                        if global.get_feature_id() == id.as_str() {
                            global.set_active_detached(false);
                        }
                    } else if let Some(slot) = completed_detached.borrow_mut().get_mut(id.as_str()) {
                        *slot = result["closed_seq"].as_u64().unwrap_or(0);
                    }
                    status(&ui, if ok { "已以独立窗口打开" } else { "插件未就绪，请确认已启用并运行" });
                }
                _ => {
                    let list: List = serde_json::from_value(result)?;
                    sync_sidebar(&ui, &list.entries);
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
                    let installed_entries = build_installed_entries(list.entries);
                    let target_id = if installed_id.is_empty() {
                        id.as_str()
                    } else {
                        installed_id.as_str()
                    };
                    let was_installed_in_store = global
                        .get_store_entries()
                        .iter()
                        .find(|entry| entry.id == target_id)
                        .map(|entry| entry.installed);
                    let entry_rows = chunk_extension_rows(&installed_entries);
                    sync_store_entries_with_installed(&ui, &installed_entries);
                    global.set_entries(model(installed_entries));
                    global.set_entry_rows(model(entry_rows));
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
                            // 安装或更新完成后留在当前页面，不自动打开插件配置面板。
                            let message = match (operation.as_str(), was_installed_in_store) {
                                ("store_install", Some(true)) => "插件更新完成",
                                ("store_install", Some(false)) => "插件安装完成",
                                _ => "插件安装/更新完成",
                            };
                            status(&ui, message);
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
    let pending = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    refresh_sidebar(ui, &pending);
    let mut ticks = 0;
    timer.start(TimerMode::Repeated, Duration::from_secs(2), move || {
        ticks = (ticks + 1) % 3;
        if ticks == 0 && let Some(ui) = weak.upgrade()
            && ui.window().is_visible() && ui.global::<Settings>().get_page() != EXTENSIONS_TAB as i32
        {
            refresh_sidebar(&ui, &pending);
        } else if let Some(ui) = weak.upgrade()
            && ui.window().is_visible()
            && ui.global::<Settings>().get_page() == PLUGIN_SETTINGS_TAB as i32
            && !ui.global::<Extensions>().get_active_plugin().running
        {
            // 插件刚请求启动时加快同步运行态，以便管理面板及时嵌入。
            refresh_sidebar(&ui, &pending);
        }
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

    // 独立后台通道顺序派发管理面板嵌入/尺寸同步/脱离请求，避免阻塞 UI 线程或并发乱序。
    let (embed_tx, embed_rx) = mpsc::channel::<(String, PanelEmbed)>();
    thread::spawn(move || {
        dispatch_panels(embed_rx, |id, embed| {
            request("embed_panel", json!({"id": id, "embed": embed}))
                .is_ok_and(|reply| reply["ok"].as_bool() == Some(true))
        });
    });

    // 仅在有嵌入插件处于独立窗口态时低频检查是否已被用户关闭，关闭后自动收回。
    let (sa_tx, sa_rx) = mpsc::channel::<String>();
    let (sa_out_tx, sa_out_rx) = mpsc::channel::<(String, bool, u64)>();
    thread::spawn(move || {
        for id in sa_rx {
            let (running, seq) = request("standalone_status", json!({"id": id}))
                .ok()
                .map_or((false, 0), |v| {
                    (
                        v["running"].as_bool().unwrap_or(false),
                        v["closed_seq"].as_u64().unwrap_or(0),
                    )
                });
            if sa_out_tx.send((id, running, seq)).is_err() {
                break;
            }
        }
    });

    let embed_timer = Timer::default();
    let embed_weak = ui.as_weak();
    let embed_detached = Rc::clone(&detached_plugins);
    let mut last_embed: Option<(String, PanelEmbed)> = None;
    let mut sa_inflight = false;
    let mut sa_last_poll = Instant::now() - Duration::from_secs(1);
    embed_timer.start(TimerMode::Repeated, Duration::from_millis(60), move || {
        let Some(ui) = embed_weak.upgrade() else { return };
        while let Ok((id, running, seq)) = sa_out_rx.try_recv() {
            sa_inflight = false;
            let should_recall = embed_detached
                .borrow()
                .get(&id)
                .is_some_and(|&baseline| !running || (baseline != u64::MAX && seq > baseline));
            if should_recall {
                embed_detached.borrow_mut().remove(&id);
            }
        }
        let settings = ui.global::<Settings>();
        let ext = ui.global::<Extensions>();
        let active = ext.get_active_plugin();
        let is_detached = !active.id.is_empty() && embed_detached.borrow().contains_key(active.id.as_str());
        if is_detached && !sa_inflight && sa_last_poll.elapsed() >= Duration::from_millis(300) {
            sa_last_poll = Instant::now();
            sa_inflight = sa_tx.send(active.id.to_string()).is_ok();
        }
        if ext.get_active_detached() != is_detached {
            ext.set_active_detached(is_detached);
        }
        let should_embed = settings.get_page() == PLUGIN_SETTINGS_TAB as i32
            && !active.id.is_empty()
            && !active.panel_slot.is_empty()
            && !active.native_panel
            && !is_detached
            && ext.get_plugin_tab() == 0
            && !ui.get_panel_covered()
            && ui.window().is_visible()
            && !crate::native::is_minimized(ui.window());

        let desired = if should_embed {
            crate::native::hwnd(ui.window()).and_then(|hwnd| {
                let scale = ui.window().scale_factor();
                let x = (ui.get_plugin_panel_x() * scale).round() as i32;
                let y = (ui.get_plugin_panel_y() * scale).round() as i32;
                let width = (ui.get_plugin_panel_width() * scale).round() as i32;
                let height = (ui.get_plugin_panel_height() * scale).round() as i32;
                (width > 0 && height > 0).then(|| {
                    (
                        active.id.to_string(),
                        PanelEmbed {
                            parent_hwnd: hwnd.0 as usize as u64,
                            x,
                            y,
                            width,
                            height,
                            visible: true,
                            dark_mode: ui.global::<Theme>().get_dark_mode(),
                            accent_index: ui.global::<Theme>().get_accent_index(),
                        },
                    )
                })
            })
        } else {
            None
        };

        if desired == last_embed {
            return;
        }
        if let Some((prev_id, _)) = &last_embed {
            let switching_or_hiding = desired
                .as_ref()
                .is_none_or(|(next_id, _)| next_id != prev_id);
            if switching_or_hiding {
                let detach = PanelEmbed {
                    parent_hwnd: 0,
                    x: 0,
                    y: 0,
                    width: 0,
                    height: 0,
                    visible: false,
                    dark_mode: false,
                    accent_index: 0,
                };
                let _ = embed_tx.send((prev_id.clone(), detach));
                if let Ok(mut slot) = EMBEDDED_PLUGIN.lock()
                    && slot.as_deref() == Some(prev_id.as_str()) {
                        *slot = None;
                    }
            }
        }
        if let Some((next_id, next_embed)) = &desired {
            let _ = embed_tx.send((next_id.clone(), *next_embed));
            if let Ok(mut slot) = EMBEDDED_PLUGIN.lock() {
                *slot = Some(next_id.clone());
            }
        }
        last_embed = desired;
    });

    ExtensionTimers {
        _poll: timer,
        _embed: embed_timer,
        _overlay: crate::panel_overlay::bind(ui),
        _native_panel: native_panel_timer,
    }
}

/// 管道返回 ok 只代表宿主已转发。原生挂载由插件复核，传输失败在后台有限重试。
/// 新尺寸或脱离请求立即取代旧的显示重试，跨插件切换必须先发脱离再发挂载。
fn dispatch_panels(
    rx: mpsc::Receiver<(String, PanelEmbed)>,
    mut send: impl FnMut(&str, PanelEmbed) -> bool,
) {
    let mut next = None;
    while let Some((id, mut panel)) = next.take().or_else(|| rx.recv().ok()) {
        while let Ok((other, update)) = rx.try_recv() {
            if other == id && update.visible == panel.visible {
                panel = update;
            } else {
                next = Some((other, update));
                break;
            }
        }
        for delay in [80, 200, 0] {
            if send(&id, panel) || delay == 0 {
                break;
            }
            if !panel.visible {
                // 隐藏失败仍要完成清理，避免前一插件遮挡后一个面板。
                thread::sleep(Duration::from_millis(delay));
                continue;
            }
            if next.is_some() {
                break;
            }
            match rx.recv_timeout(Duration::from_millis(delay)) {
                Ok(update) => {
                    next = Some(update);
                    break;
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }
}

pub(crate) fn request(operation: &str, params: Value) -> io::Result<Value> {
    let (method, timeout) = match operation {
        "ai_policy" => ("extensions.ai_policy", Duration::from_secs(6)),
        "list" => ("extensions.list", Duration::from_secs(6)),
        "scan" => ("extensions.scan", Duration::from_secs(6)),
        "reload" => ("extensions.reload", Duration::from_secs(10)),
        "stop" => ("extensions.stop", Duration::from_secs(6)),
        "open_panel" => ("extensions.open_panel", Duration::from_secs(6)),
        "open_standalone" => ("extensions.open_standalone", Duration::from_secs(6)),
        "standalone_status" => ("extensions.standalone_status", Duration::from_secs(2)),
        "overlay" => ("extensions.overlay", Duration::from_secs(2)),
        "embed_panel" => ("extensions.embed_panel", Duration::from_secs(2)),
        "panel_mount" => ("extensions.panel_mount", Duration::from_secs(2)),
        "panel_view" => ("extensions.panel_view", Duration::from_secs(2)),
        "panel_event" => ("extensions.panel_event", Duration::from_secs(2)),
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
    fn panel_delivery_retries_and_cancels_stale_show() {
        let (tx, rx) = mpsc::channel();
        let panel = PanelEmbed {
            parent_hwnd: 1, x: 10, y: 20, width: 800, height: 600, visible: true,
            dark_mode: false, accent_index: 0,
        };
        tx.send(("a".into(), panel)).unwrap();
        let mut calls = Vec::new();
        let mut tx = Some(tx);
        dispatch_panels(rx, |id, req| {
            calls.push((id.to_owned(), req.visible));
            if calls.len() == 2 {
                let tx = tx.take().unwrap();
                tx.send(("a".into(), PanelEmbed { visible: false, parent_hwnd: 0, ..panel })).unwrap();
                tx.send(("b".into(), panel)).unwrap();
            }
            id != "a" || !req.visible
        });
        assert_eq!(calls, [
            ("a".into(), true), ("a".into(), true), ("a".into(), false), ("b".into(), true),
        ]);
    }

    #[test]
    fn legacy_and_opt_in_sidebar_entries_are_distinct() {
        let mut item = json!({
            "id":"sample", "name":"示例", "state":"stopped", "detail":"", "version":"1.0.0"
        });
        let legacy: Entry = serde_json::from_value(item.clone()).unwrap();
        item["settings_sidebar"] = json!({"panel_slot":null});
        let config_only: Entry = serde_json::from_value(item).unwrap();
        let items = sidebar_items(&[legacy, config_only]);
        assert_eq!(items.len(), 1);
        assert!(items[0].panel_slot.is_empty());
        assert!(!items[0].running);
    }

    #[test]
    fn startup_sidebar_form_round_trips_native_fields() {
        let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../plugins/plugin-startup/manifest.json"
        )).unwrap();
        let draft = Draft {
            plugin_id: manifest.id,
            form: ConfigForm {
                config: PluginConfig {
                    schema_version: 1, revision: 7, values: Default::default(),
                },
                schema: manifest.settings_schema,
            },
            edits: BTreeMap::from([
                ("parallelism".into(), "3".into()),
                ("adaptive".into(), "true".into()),
                ("login_mode".into(), "静默预启动".into()),
            ]),
        };
        assert_eq!(draft.rows().len(), draft.form.schema.len());
        let config = draft.config().unwrap();
        assert_eq!(config.values["parallelism"], 3);
        assert_eq!(config.values["adaptive"], true);
        assert_eq!(config.values["login_mode"], "静默预启动");
        assert_eq!(config.revision, 7);
    }

    #[test]
    fn draft_dirty_tracks_edits_and_clears_when_reverted_to_baseline() {
        let form: ConfigForm = serde_json::from_value(json!({
            "config": { "schema_version": 1, "revision": 1, "values": { "mode": "auto" } },
            "schema": [{
                "key": "mode",
                "label": "模式",
                "type": "enum",
                "default": "auto",
                "options": ["auto", "manual"]
            }]
        })).unwrap();
        let mut draft = Draft {
            plugin_id: "demo".into(),
            form,
            edits: BTreeMap::new(),
        };
        assert!(!draft.is_dirty());
        draft.edits.insert("mode".into(), "manual".into());
        assert!(draft.is_dirty());
        draft.edits.insert("mode".into(), "auto".into());
        assert!(!draft.is_dirty());
    }

    #[test]
    #[ignore = "需要 Windows 图形会话，在隐藏窗口验证动态导航"]
    fn native_sidebar_navigation_and_removal() {
        let ui = SettingsCenter::new().unwrap();
        let ext = ui.global::<Extensions>();
        let weak = ui.as_weak();
        ui.global::<Settings>().on_navigate(move |page| {
            weak.unwrap().global::<Settings>().set_page(page);
        });
        let calls = Rc::new(RefCell::new(Vec::new()));
        let log = calls.clone();
        ext.on_request(move |op,id| log.borrow_mut().push((op.to_string(),id.to_string())));
        let mut entry: Entry = serde_json::from_value(json!({
            "id":"startup", "name":"序曲", "state":"running", "detail":"", "version":"1.0.0",
            "settings_sidebar":{"panel_slot":"manager_entry"}
        })).unwrap();
        sync_sidebar(&ui, std::slice::from_ref(&entry));
        bind_sidebar(&ui);
        ext.invoke_open_sidebar("unknown".into());
        assert!(calls.borrow().is_empty());
        ext.invoke_open_sidebar("startup".into());
        assert_eq!(ui.global::<Settings>().get_page(), PLUGIN_SETTINGS_TAB as i32);
        assert_eq!(ext.get_feature_id(), "startup");
        assert_eq!(ext.get_active_plugin().panel_slot, "manager_entry");
        for kind in ["loading", "drawer", "confirm"] {
            ext.set_overlay_kind(kind.into());
            assert!(ui.get_panel_covered());
            ext.set_overlay_kind("".into());
            assert!(!ui.get_panel_covered());
        }
        ui.global::<Settings>().set_appearance_open(true);
        assert!(ui.get_panel_covered());
        ui.global::<Settings>().set_appearance_open(false);
        assert!(!ui.get_panel_covered());
        assert_eq!(calls.borrow().last().unwrap(), &("read".into(), "startup".into()));
        entry.state = "stopped".into();
        sync_sidebar(&ui, &[entry]);
        assert!(!ext.get_active_plugin().running);
        sync_sidebar(&ui, &[]);
        assert_eq!(ext.get_sidebar_plugins().row_count(), 0);
        assert_eq!(ui.global::<Settings>().get_page(), EXTENSIONS_TAB as i32);
    }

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
        assert_eq!(shift_hours_text("22:30", "07:15", 0), "8 小时 45 分钟（次日结束）");
        assert_eq!(shift_hours_text("09:00", "09:00", 0), "24 小时（次日结束）");

        draft.edits.insert("break_enabled".into(), "true".into());
        assert!(draft.config().is_err());
        draft.edits.insert("break_start".into(), "23:45".into());
        draft.edits.insert("break_end".into(), "00:45".into());
        assert_eq!(draft.hours_label("22:30", "07:15"), "7 小时 45 分钟（次日结束）");
        let saved = draft.config().unwrap();
        assert_eq!(saved.values["break_end"], "00:45");
        draft.form.config = saved;
        draft.edits.clear();
        let fields = model(draft.rows());
        let row = |key: &str| fields.iter().find(|field| field.key == key).unwrap();
        assert_eq!(row("break_end").kind, 7);
        assert_eq!(row("break_end").clock_minute, "45");
        assert_eq!(row(SHIFT_HOURS).value, "7 小时 45 分钟（次日结束）");
        draft.edits.insert("break_enabled".into(), "false".into());
        sync_edited_field(&fields, &draft, "break_enabled", "false".into());
        assert_eq!(row("break_enabled").value, "false");
        assert_eq!(row(SHIFT_HOURS).value, "8 小时 45 分钟（次日结束）");
        draft.edits.insert("weekend_mode".into(), "alternate".into());
        draft.edits.insert("working_saturday".into(), "2026-12-20".into());
        assert!(draft.config().is_err());
        draft.edits.insert("working_saturday".into(), "2026-12-19".into());
        draft.edits.insert("overtime_dates".into(), "2026-12-19=2，2026-12-19=0".into());
        assert!(draft.config().is_err());
        draft.edits.insert("overtime_dates".into(), "2026-12-19=2，2026-12-21=0".into());
        assert!(draft.config().is_ok());
        draft.edits.insert(SHIFT_END.into(), "24:00".into());
        assert!(draft.config().is_err());
    }

    #[test]
    fn enum_field_edit_updates_controlled_model_row() {
        let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../plugins/plugin-startup/manifest.json"
        ))
        .unwrap();
        let mut draft = Draft {
            plugin_id: manifest.id,
            form: ConfigForm {
                config: serde_json::from_value(json!({
                    "schema_version": 1,
                    "revision": 1,
                    "values": {}
                }))
                .unwrap(),
                schema: manifest.settings_schema,
            },
            edits: BTreeMap::new(),
        };
        let fields = model(draft.rows());
        let login_mode_value = || {
            fields
                .iter()
                .find(|field| field.key == "login_mode")
                .unwrap()
                .value
                .to_string()
        };
        assert_eq!(login_mode_value(), "解锁后启动");

        draft.edits.insert("login_mode".into(), "静默预启动".into());
        sync_edited_field(&fields, &draft, "login_mode", "静默预启动".into());
        assert_eq!(login_mode_value(), "静默预启动");
        assert_eq!(draft.config().unwrap().values["login_mode"], "静默预启动");
    }

    #[test]
    fn batch_update_summary_formats_all_outcomes() {
        assert_eq!(format_batch_update_summary(3, &[]), "已全部更新 3 个插件");
        assert_eq!(
            format_batch_update_summary(2, &[("天气".into(), "timeout".into())]),
            "已更新 2 个插件，1 个失败（天气）"
        );
        assert_eq!(
            format_batch_update_summary(0, &[("天气".into(), "网络超时".into())]),
            "全部更新失败（天气）：网络超时"
        );
    }
}
