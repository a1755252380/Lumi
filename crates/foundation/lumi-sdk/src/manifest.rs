use std::{
    collections::BTreeSet,
    io,
    path::{Component, Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub manifest_version: u32,
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: PluginKind,
    pub entry: PathBuf,
    pub protocol: ProtocolRange,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidebar_icon: Option<String>,
    #[serde(default)]
    pub slots: Vec<SlotSpec>,
    #[serde(default)]
    pub settings_schema: Vec<SettingField>,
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
        validate_fields(&self.settings_schema, 0)
    }

    pub fn config_values(&self, values: Map<String, Value>) -> io::Result<Map<String, Value>> {
        normalize_fields(&self.settings_schema, values)
    }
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
}
