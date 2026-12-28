use std::{
    collections::BTreeSet,
    io,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 插件图标描述（支持阶段一内置矢量 key 秒开占位，以及阶段二本地/远程图片覆盖）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PluginIconSpec {
    /// 阶段一：内置图标 key（兜底 & 秒开占位，如 "layers" / "coins" / "shield"）
    #[serde(default)]
    pub key: String,
    /// 插件包内图标相对路径（仅 manifest.json 使用，如 "assets/icon.png"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// 阶段二：远程图标地址（仅 registry.json 由打包脚本注入）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// 可选：远程图标 SHA-256 完整性校验值
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// 可选：图标容器微光强调色（如 "#6366F1"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accent: Option<String>,
    /// 清单使用包内路径，市场使用带摘要的远程对象。消费时按来源分别验证。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<Value>,
}

/// 同步解析当前可直接用于渲染的图标路径（无阻塞）。
/// 优先使用已安装插件包内图标，其次读远程图标本地缓存，均未命中返回 `None` 交由内置矢量图标兜底。
pub fn resolve_local_icon_path(
    plugin_id: &str,
    version: &str,
    spec: &PluginIconSpec,
    installed_dir: Option<&Path>,
    cache_dir: &Path,
) -> Option<PathBuf> {
    // 1. 优先读已安装插件包内的本地图标（仅接受安全相对路径）
    if let (Some(dir), Some(rel)) = (installed_dir, &spec.file) {
        let rel_path = Path::new(rel);
        if is_safe_relative_asset_path(rel_path) {
            let local = dir.join(rel_path);
            if local.is_file() {
                return Some(local);
            }
        }
    }

    // 2. 其次读远程图标的本地缓存
    if let Some(url) = &spec.url {
        let clean_url = url.split(['?', '#']).next().unwrap_or(url);
        let raw_ext = clean_url.rsplit('.').next().unwrap_or("png");
        let ext = if raw_ext.len() <= 5 && raw_ext.bytes().all(|b| b.is_ascii_alphanumeric()) {
            raw_ext.to_ascii_lowercase()
        } else {
            "png".to_owned()
        };
        let cached = cache_dir.join(format!("{plugin_id}-{version}.{ext}"));
        if cached.is_file() {
            return Some(cached);
        }
    }

    // 3. 均未命中返回 None，交由 Slint 按 spec.key 渲染内置图标，同时可触发后台下载
    None
}

fn is_safe_relative_asset_path(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
}

fn is_valid_hex_color(value: &str) -> bool {
    value.len() == 7
        && value.starts_with('#')
        && value.bytes().skip(1).all(|b| b.is_ascii_hexdigit())
}

fn is_valid_sha256_hex(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default)]
    pub manifest_version: u32,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    pub kind: PluginKind,
    /// 是否随宿主启动自动拉起；默认 false 表示按需启动，避免未打开的 Sidecar 后台常驻占用内存。
    #[serde(default)]
    pub autostart: bool,
    #[serde(default)]
    pub entry: PathBuf,
    pub protocol: ProtocolRange,
    /// 可选：展示用运行形态标签（如 "Sidecar" / "Data" / "Window"）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// 可选：插件图标描述（内置矢量 key + 包内图片/远程 URL + 强调色）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<PluginIconSpec>,
    /// 可选：卡片一行/两行精简摘要
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// 可选：详情弹窗完整简介
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 可选：详情弹窗核心亮点列表（建议 3 条）
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<String>,
    /// 可选：当前版本最新变更摘要（单行）
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_change: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_icon: Option<String>,
    #[serde(default)]
    pub slots: Vec<SlotSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop_widgets: Vec<crate::desktop_widget::DesktopWidgetSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hotkeys: Vec<HotkeySpec>,
    #[serde(default)]
    pub settings_schema: Vec<SettingField>,
}

/// 插件在 `manifest.json` 中声明的全局快捷键，由宿主统一注册、查重与派发。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeySpec {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// 默认组合键（如 "Ctrl+Shift+B"），留空表示默认不绑定。
    #[serde(default)]
    pub default: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PluginKind {
    Data,
    Window,
    Sidecar,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtocolRange {
    pub min: u32,
    pub max: u32,
}

impl ProtocolRange {
    pub fn supports(self, version: u32) -> bool {
        self.min <= version && version <= self.max
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SlotSpec {
    pub id: String,
    pub mode: SlotMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface: Option<SlotSurface>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_title: Option<String>,
    pub group: String,
    #[serde(default)]
    pub priority: i16,
    pub template: String,
    pub duration_ms: Option<u32>,
    pub ttl_ms: Option<u32>,
    pub action: Option<String>,
    #[serde(default)]
    pub extra_actions: Vec<SlotActionSpec>,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotMode {
    Exclusive,
    Queued,
    Preemptive,
    Grid,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotSurface {
    NotchCompact,
    NotchPopup,
    NotchSide,
    CompanionRing,
    CompanionFeed,
    PanelTab,
}

impl SlotSpec {
    /// 保留旧清单的通知、网格及待机内容路由。
    pub fn resolved_surface(&self) -> SlotSurface {
        self.surface.unwrap_or(match self.mode {
            SlotMode::Preemptive => SlotSurface::NotchPopup,
            SlotMode::Grid => SlotSurface::PanelTab,
            _ => SlotSurface::NotchCompact,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SlotActionSpec {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SettingField {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: SettingKind,
    #[serde(default)]
    pub required: bool,
    pub default: Option<Value>,
    pub min: Option<f64>,
    pub max: Option<f64>,
    pub step: Option<f64>,
    #[serde(default)]
    pub options: Vec<String>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub option_labels: std::collections::BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<SlotActionSpec>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub dynamic_options: bool,
    #[serde(default)]
    pub fields: Vec<SettingField>,
    pub max_items: Option<usize>,
    pub max_length: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingKind {
    Boolean,
    Integer,
    Number,
    Slider,
    Text,
    Enum,
    SecretRef,
    Rgb,
    Group,
}

/// 插件只可上报自己已声明的选项，完整快照防止旧状态残留。
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct OptionState {
    pub value: String,
    pub disabled: bool,
    #[serde(default)]
    pub hint: String,
}

pub type OptionStates = std::collections::BTreeMap<String, Vec<OptionState>>;

pub fn validate_option_states(schema: &[SettingField], states: &OptionStates) -> io::Result<()> {
    let mut count = 0;
    for field in schema.iter().filter(|f| f.dynamic_options) {
        count += 1;
        let rows = states.get(&field.key).ok_or_else(|| invalid("missing option states"))?;
        if rows.len() != field.options.len() || rows.iter().any(|r| r.hint.len() > 128
            || r.hint.chars().any(char::is_control))
            || rows.iter().map(|r| &r.value).collect::<BTreeSet<_>>() != field.options.iter().collect()
        {
            return Err(invalid("invalid option states"));
        }
    }
    if count != states.len() { return Err(invalid("unknown option field")); }
    Ok(())
}

pub fn valid_id(id: &str) -> bool {
    let reserved = ["con", "prn", "aux", "nul", "com0", "lpt0"];
    !id.is_empty()
        && id.len() <= 64
        && !reserved.contains(&id)
        && !(id.len() == 4
            && (id.starts_with("com") || id.starts_with("lpt"))
            && id.as_bytes()[3].is_ascii_digit())
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
}

fn local_relative_exe(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        && path.components().all(|component| match component {
            Component::Normal(part) => part.to_str().is_some_and(|name| {
                !name.ends_with([' ', '.'])
                    && valid_id(
                        &name
                            .split('.')
                            .next()
                            .unwrap_or_default()
                            .to_ascii_lowercase(),
                    )
                    && name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
            }),
            _ => false,
        })
}

pub fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

impl Manifest {
    pub fn validate(&self) -> io::Result<()> {
        if self.manifest_version != 1 || !self.protocol.supports(crate::PROTOCOL_VERSION) {
            return Err(invalid("unsupported manifest or protocol version"));
        }
        if !valid_id(&self.id)
            || self.name.trim().is_empty()
            || self.name.len() > 128
            || self.version.trim().is_empty()
            || self.version.len() > 64
            || !local_relative_exe(&self.entry)
            || self.slots.len() > 32
            || self.capabilities.len() > 32
            || self.capabilities.iter().any(|name| !valid_id(name))
        {
            return Err(invalid("invalid manifest metadata"));
        }
        if self.kind != PluginKind::Sidecar
            && self
                .capabilities
                .iter()
                .any(|name| name == "sidecar-anchor")
        {
            return Err(invalid("sidecar-anchor requires a sidecar plugin"));
        }
        if self.kind != PluginKind::Sidecar
            && self.capabilities.iter().any(|name| name == crate::rpc::PERSONA_BINDING)
        {
            return Err(invalid("persona-binding requires a sidecar plugin"));
        }
        if self.kind != PluginKind::Sidecar
            && self
                .capabilities
                .iter()
                .any(|name| name == crate::rpc::AI_GENERATE_CAPABILITY)
        {
            return Err(invalid("ai-generate requires a sidecar plugin"));
        }
        if let Some(icon) = &self.icon {
            if icon.key.len() > 64 {
                return Err(invalid("invalid icon.key length"));
            }
            if let Some(file) = &icon.file
                && (!is_safe_relative_asset_path(Path::new(file)) || file.len() > 256) {
                    return Err(invalid("invalid icon.file path"));
                }
            if let Some(sha) = &icon.sha256
                && !is_valid_sha256_hex(sha) {
                    return Err(invalid("invalid icon.sha256"));
                }
            if let Some(accent) = &icon.accent
                && !is_valid_hex_color(accent) {
                    return Err(invalid("invalid icon.accent hex color"));
                }
        }
        if !self.desktop_widgets.is_empty() {
            if !self
                .capabilities
                .iter()
                .any(|cap| cap == crate::desktop_widget::DESKTOP_WIDGET_CAPABILITY)
            {
                return Err(invalid("desktop_widgets requires desktop-widget capability"));
            }
            if self.desktop_widgets.len() > crate::desktop_widget::MAX_DESKTOP_WIDGETS {
                return Err(invalid("too many desktop_widgets declarations"));
            }
            let mut widget_ids = BTreeSet::new();
            for spec in &self.desktop_widgets {
                if !spec.valid() || !widget_ids.insert(&spec.id) {
                    return Err(invalid("invalid or duplicate desktop_widget declaration"));
                }
            }
        }
        if self.runtime.as_deref().is_some_and(|v| v.len() > 32)
            || self.summary.as_deref().is_some_and(|v| v.len() > 256)
            || self.description.as_deref().is_some_and(|v| v.len() > 1024)
            || self.latest_change.as_deref().is_some_and(|v| v.len() > 256)
            || self.highlights.len() > 8
            || self.highlights.iter().any(|item| item.len() > 160)
        {
            return Err(invalid("invalid manifest presentation metadata"));
        }
        if let Some(icon) = &self.sidebar_icon {
            let trimmed = icon.trim();
            if trimmed.is_empty()
                || trimmed.len() > 512
                || !trimmed.bytes().all(|b| {
                    b.is_ascii_digit()
                        || matches!(
                            b,
                            b' ' | b',' | b'.' | b'-' | b'+'
                                | b'M' | b'm' | b'L' | b'l' | b'H' | b'h' | b'V' | b'v'
                                | b'C' | b'c' | b'S' | b's' | b'Q' | b'q' | b'T' | b't'
                                | b'A' | b'a' | b'Z' | b'z'
                        )
                })
            {
                return Err(invalid("invalid sidebar_icon SVG path"));
            }
        }
        let mut slots = BTreeSet::new();
        for slot in &self.slots {
            let capability = match slot.surface {
                Some(SlotSurface::NotchSide) => Some("surface-notch-side"),
                Some(SlotSurface::PanelTab) => Some("surface-panel-tab"),
                _ => None,
            };
            if let Some(required) = capability
                && !self.capabilities.iter().any(|name| name == required)
            {
                return Err(invalid(format!("slot {} requires {required}", slot.id)));
            }
            if !valid_id(&slot.id)
                || !slots.insert(&slot.id)
                || !valid_id(&slot.group)
                || !matches!(
                    slot.template.as_str(),
                    "status"
                        | "progress"
                        | "list"
                        | "notice"
                        | "salary"
                        | "badge"
                        | "feed_item"
                        | "metric"
                        | "ring"
                )
                || slot.tab_title.as_ref().is_some_and(|title| {
                    slot.surface != Some(SlotSurface::PanelTab)
                        || title.trim().is_empty()
                        || title.chars().count() > 16
                        || title.chars().any(char::is_control)
                })
                || slot.action.as_deref().is_some_and(|id| !valid_id(id))
                || slot.extra_actions.len() > 2
                || slot.extra_actions.iter().any(|action| {
                    !valid_id(&action.id)
                        || action.label.trim().is_empty()
                        || action.label.chars().count() > 6
                        || action.label.chars().any(char::is_control)
                })
                || [slot.ttl_ms, slot.duration_ms]
                    .into_iter()
                    .flatten()
                    .any(|ms| ms == 0)
            {
                return Err(invalid("invalid or duplicate slot"));
            }
        }
        if self.hotkeys.len() > 16 {
            return Err(invalid("too many hotkey declarations"));
        }
        let mut hotkey_ids = std::collections::BTreeSet::new();
        for hk in &self.hotkeys {
            if !valid_id(&hk.id) {
                return Err(invalid("invalid hotkey id"));
            }
            if hk.label.trim().is_empty() || hk.label.chars().count() > 32 {
                return Err(invalid("invalid hotkey label"));
            }
            if hk.description.chars().count() > 120 {
                return Err(invalid("hotkey description too long"));
            }
            if !hotkey_ids.insert(hk.id.as_str()) {
                return Err(invalid("duplicate hotkey id"));
            }
        }
        validate_fields(&self.settings_schema, 0)
    }

    pub fn config_values(&self, values: Map<String, Value>) -> io::Result<Map<String, Value>> {
        normalize_fields(&self.settings_schema, values)
    }
}

#[test]
fn option_schema_rejects_unknown_labels_duplicate_actions_and_incomplete_pushes() {
    let mut field: SettingField = serde_json::from_str(r#"{"key":"model","type":"enum","label":"Model",
        "options":["a","b"],"option_labels":{"a":"A"},"dynamic_options":true,
        "actions":[{"id":"get","label":"Get"}]}"#).unwrap();
    assert!(validate_fields(std::slice::from_ref(&field),0).is_ok());
    let states = serde_json::from_str(r#"{"model":[{"value":"a","disabled":false}]}"#).unwrap();
    assert!(validate_option_states(std::slice::from_ref(&field), &states).is_err());
    field.actions.push(field.actions[0].clone());
    assert!(validate_fields(std::slice::from_ref(&field),0).is_err());
    field.actions.clear();
    field.option_labels.insert("bad".into(),"B".into());
    assert!(validate_fields(&[field],0).is_err());
}

fn validate_fields(fields: &[SettingField], depth: usize) -> io::Result<()> {
    if fields.len() > 32 || depth > 2 {
        return Err(invalid("settings schema exceeds limits"));
    }
    let mut keys = BTreeSet::new();
    for field in fields {
        if !valid_id(&field.key)
            || !keys.insert(&field.key)
            || field.label.trim().is_empty()
            || field.label.len() > 128
            || field.min.zip(field.max).is_some_and(|(min, max)| min > max)
            || field.max_items.is_some_and(|max| !(1..=32).contains(&max))
            || (depth > 0 && (!field.actions.is_empty() || field.dynamic_options || !field.option_labels.is_empty()))
            || ((field.dynamic_options || !field.option_labels.is_empty())
                && (field.kind != SettingKind::Enum || field.options.is_empty()))
            || field.option_labels.iter().any(|(k,v)| !field.options.contains(k)
                || v.trim().is_empty() || v.len() > 128 || v.chars().any(char::is_control))
            || field.actions.len() > 4
            || field.actions.iter().map(|a| &a.id).collect::<BTreeSet<_>>().len() != field.actions.len()
            || field.actions.iter().any(|a| !valid_id(&a.id) || a.label.trim().is_empty()
                || a.label.len() > 64 || a.label.chars().any(char::is_control))
            || field.options.len() > 32
            || field
                .options
                .iter()
                .any(|item| item.is_empty() || item.len() > 128)
        {
            return Err(invalid("invalid or duplicate settings field"));
        }
        if field.max_length.is_some_and(|limit| {
            !matches!(field.kind, SettingKind::Text) || !(1..=4096).contains(&limit)
        }) {
            return Err(invalid("invalid text length limit"));
        }
        if matches!(field.kind, SettingKind::Slider) && field.slider().is_none() {
            return Err(invalid("slider requires a valid min, max and step"));
        }
        if matches!(field.kind, SettingKind::Group) {
            validate_fields(&field.fields, depth + 1)?;
        } else if !field.fields.is_empty() {
            return Err(invalid("only groups can define nested fields"));
        }
        if matches!(field.kind, SettingKind::SecretRef) && field.default.is_some() {
            return Err(invalid("secret reference fields cannot declare defaults"));
        }
        if let Some(value) = &field.default {
            field.normalize(value.clone())?;
        }
    }
    Ok(())
}

fn normalize_fields(
    fields: &[SettingField],
    mut values: Map<String, Value>,
) -> io::Result<Map<String, Value>> {
    let mut normalized = Map::new();
    for field in fields {
        if let Some(value) = values.remove(&field.key).or_else(|| field.default.clone()) {
            normalized.insert(field.key.clone(), field.normalize(value)?);
        } else if field.required {
            return Err(invalid(format!(
                "required setting is missing: {}",
                field.key
            )));
        }
    }
    if !values.is_empty() {
        return Err(invalid("unknown settings field"));
    }
    Ok(normalized)
}

impl SettingField {
    pub fn slider(&self) -> Option<(f64, f64, u32)> {
        let (min, max, step) = (self.min?, self.max?, self.step.unwrap_or(1.0));
        let steps = (max - min) / step;
        (min.is_finite()
            && max.is_finite()
            && step.is_finite()
            && step > 0.0
            && (1.0..=10_000.0).contains(&steps.round())
            && (steps - steps.round()).abs() < 1e-8)
            .then_some((min, step, steps.round() as u32))
    }

    fn normalize(&self, value: Value) -> io::Result<Value> {
        let number = || {
            value.as_f64().is_some_and(|n| {
                self.min.is_none_or(|min| n >= min) && self.max.is_none_or(|max| n <= max)
            })
        };
        let valid = match self.kind {
            SettingKind::Boolean => value.is_boolean(),
            SettingKind::Integer => (value.is_i64() || value.is_u64()) && number(),
            SettingKind::Number => number(),
            SettingKind::Slider => {
                value
                    .as_f64()
                    .zip(self.slider())
                    .is_some_and(|(n, (min, step, max))| {
                        let index = (n - min) / step;
                        (0.0..=f64::from(max)).contains(&index.round())
                            && (index - index.round()).abs() < 1e-8
                    })
            }
            SettingKind::Text => value.as_str().is_some_and(|text| {
                text.len() <= 4096
                    && self.max_length.is_none_or(|limit| {
                        text.chars().count() <= limit && !text.chars().any(char::is_control)
                    })
            }),
            SettingKind::Enum => value
                .as_str()
                .is_some_and(|text| self.options.iter().any(|item| item == text)),
            SettingKind::SecretRef => value.as_str().is_some_and(|name| {
                !name.is_empty()
                    && name.len() <= 256
                    && name
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || b"-_: .".contains(&ch))
            }),
            SettingKind::Rgb => value.as_array().is_some_and(|values| {
                values.len() == 3
                    && values
                        .iter()
                        .all(|value| value.as_u64().is_some_and(|channel| channel <= 255))
            }),
            SettingKind::Group => {
                if let Value::Array(items) = &value
                    && items.len() <= self.max_items.unwrap_or(16)
                {
                    let groups = items
                        .iter()
                        .cloned()
                        .map(|item| match item {
                            Value::Object(group) => {
                                normalize_fields(&self.fields, group).map(Value::Object)
                            }
                            _ => Err(invalid("expected a settings group")),
                        })
                        .collect::<io::Result<Vec<_>>>()?;
                    return Ok(Value::Array(groups));
                }
                false
            }
        };
        valid
            .then_some(value)
            .ok_or_else(|| invalid(format!("invalid setting: {}", self.key)))
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PluginConfig {
    pub schema_version: u32,
    pub revision: u64,
    pub values: Map<String, Value>,
}

#[cfg(test)]
mod surface_tests {
    use super::*;

    #[test]
    fn legacy_grid_and_popup_keep_their_routes() {
        let parse = |mode| {
            serde_json::from_value::<SlotSpec>(serde_json::json!({
                "id": "slot", "mode": mode, "group": "test", "template": "status",
            }))
            .unwrap()
        };
        assert_eq!(parse("grid").resolved_surface(), SlotSurface::PanelTab);
        assert_eq!(
            parse("preemptive").resolved_surface(),
            SlotSurface::NotchPopup
        );
        assert_eq!(
            parse("queued").resolved_surface(),
            SlotSurface::NotchCompact
        );
    }

    #[test]
    fn restricted_mounts_require_their_declared_capability() {
        for (surface, capability) in [
            ("notch_side", "surface-notch-side"),
            ("panel_tab", "surface-panel-tab"),
        ] {
            let mut manifest: Manifest = serde_json::from_value(serde_json::json!({
                "manifest_version": 1, "id": "fixture", "name": "Fixture", "version": "1.0.0", "kind": "data",
                "protocol": {"min": 1, "max": 1}, "entry": "plugin-fixture.exe",
                "slots": [{"id": "sample", "mode": "preemptive", "surface": surface,
                    "group": "fixture", "template": "badge"}]
            })).unwrap();
            assert!(
                manifest
                    .validate()
                    .unwrap_err()
                    .to_string()
                    .contains(capability)
            );
            manifest.capabilities.push(capability.into());
            assert!(manifest.validate().is_ok());
        }
    }

    #[test]
    fn parses_legacy_and_extended_manifest_metadata() {
        let legacy: Manifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1,
            "id": "legacy",
            "name": "旧版插件",
            "version": "1.0.0",
            "kind": "data",
            "entry": "plugin-legacy.exe",
            "protocol": { "min": 1, "max": 1 }
        }))
        .unwrap();
        assert!(legacy.validate().is_ok());
        assert!(legacy.icon.is_none());
        assert!(legacy.highlights.is_empty());

        let extended: Manifest = serde_json::from_value(serde_json::json!({
            "manifest_version": 1,
            "id": "wallpaper",
            "name": "光影随行",
            "version": "3.1.0",
            "kind": "sidecar",
            "runtime": "Sidecar",
            "entry": "plugin-wallpaper.exe",
            "protocol": { "min": 1, "max": 1 },
            "icon": {
                "key": "layers",
                "file": "assets/icon.png",
                "accent": "#6366F1"
            },
            "summary": "独立壁纸管理与 Wallpaper Engine 联动控制。",
            "description": "独立壁纸管理窗口，支持本地静态/动态壁纸切换，深度对接 Wallpaper Engine 播放控制。",
            "highlights": [
                "支持本地壁纸库与 Wallpaper Engine 统一管理",
                "根据当前壁纸明暗自动同步 Lumi 主题色",
                "独立窗口进程，不阻塞主程序渲染"
            ],
            "latest_change": "新增动态壁纸帧率自适应与休眠暂停机制"
        }))
        .unwrap();
        assert!(extended.validate().is_ok());
        assert_eq!(extended.runtime.as_deref(), Some("Sidecar"));
        assert_eq!(extended.icon.as_ref().unwrap().key, "layers");
        assert_eq!(extended.icon.as_ref().unwrap().accent.as_deref(), Some("#6366F1"));
        assert_eq!(extended.highlights.len(), 3);
    }

    #[test]
    fn icon_spec_defaults_missing_fields() {
        let icon: PluginIconSpec = serde_json::from_value(serde_json::json!({})).unwrap();
        assert!(icon.key.is_empty());
        assert!(icon.file.is_none());
        assert!(icon.url.is_none());
        assert!(icon.sha256.is_none());
        assert!(icon.accent.is_none());
    }
}
