//! P4 插件桌面小组件协议。
//! 纯数据结构，无 GUI 依赖（轻量数据插件与 Sidecar 均可使用）。
//! 插件仅声明组件模板并推送数据，由宿主桌面组件引擎统一绘制并自动联动主题中心外观。

use serde::{Deserialize, Serialize};

use crate::{native_panel::PanelTone, valid_id};

/// 插件 manifest.json 中声明启用桌面小组件的能力名。
pub const DESKTOP_WIDGET_CAPABILITY: &str = "desktop-widget";
/// 插件 → 宿主：新增或更新桌面小组件数据快照。
pub const WIDGET_UPSERT: &str = "widget.upsert";
/// 插件 → 宿主：撤回指定桌面小组件实例的数据。
pub const WIDGET_REMOVE: &str = "widget.remove";
/// 宿主 → 插件：用户在桌面小组件上触发点击操作。
pub const WIDGET_ACTION: &str = "widget.action";

pub const MAX_DESKTOP_WIDGETS: usize = 8;
pub const MAX_WIDGET_ITEMS: usize = 5;

/// 内置桌面组件稳定语义 ID 列表（10 类核心 + 8 类 P5B 扩展），供宿主与插件避免 ID 冲突。
pub const BUILTIN_WIDGET_IDS: [&str; 18] = [
    "clock",
    "music",
    "hardware",
    "countdown",
    "calendar",
    "weather",
    "battery",
    "todo",
    "companion",
    "lyrics",
    "focus",
    "note",
    "photo",
    "mixer",
    "aiquota",
    "parcel",
    "water",
    "mail",
];

/// 桌面组件动效降级语义模式（新增持续动效默认 `Static`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetMotionMode {
    #[default]
    Static,
    Subtle,
    Reduced,
}

fn default_widget_size() -> [u16; 2] {
    [260, 128]
}

fn default_min_refresh_ms() -> u32 {
    1000
}

fn valid_text(value: &str, max_chars: usize, allow_empty: bool) -> bool {
    let count = value.chars().count();
    (allow_empty || !value.trim().is_empty())
        && count <= max_chars
        && !value.chars().any(char::is_control)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DesktopWidgetTemplate {
    Metric,
    Status,
    Progress,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DesktopWidgetSpec {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub template: DesktopWidgetTemplate,
    #[serde(default = "default_widget_size")]
    pub default_size: [u16; 2],
    #[serde(default = "default_min_refresh_ms")]
    pub min_refresh_ms: u32,
}

impl DesktopWidgetSpec {
    pub fn valid(&self) -> bool {
        let [w, h] = self.default_size;
        valid_id(&self.id)
            && valid_text(&self.title, 32, false)
            && valid_text(&self.description, 96, true)
            && (140..=640).contains(&w)
            && (72..=480).contains(&h)
            && self.min_refresh_ms >= 500
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetKey {
    pub widget_id: String,
    #[serde(default)]
    pub instance_id: String,
}

impl WidgetKey {
    pub fn valid(&self) -> bool {
        valid_id(&self.widget_id)
            && (self.instance_id.is_empty() || valid_id(&self.instance_id))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetUpdate {
    pub widget_id: String,
    #[serde(default)]
    pub instance_id: String,
    pub title: String,
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub subtitle: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<f32>,
    #[serde(default)]
    pub tone: PanelTone,
    #[serde(default)]
    pub items: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action_id: Option<String>,
}

impl WidgetUpdate {
    pub fn key(&self) -> WidgetKey {
        WidgetKey {
            widget_id: self.widget_id.clone(),
            instance_id: self.instance_id.clone(),
        }
    }

    pub fn valid(&self) -> bool {
        let progress_ok = self
            .progress
            .is_none_or(|p| p.is_finite() && (0.0..=1.0).contains(&p));
        self.key().valid()
            && valid_text(&self.title, 40, false)
            && valid_text(&self.value, 48, true)
            && valid_text(&self.subtitle, 96, true)
            && progress_ok
            && self.items.len() <= MAX_WIDGET_ITEMS
            && self.items.iter().all(|s| valid_text(s, 64, false))
            && self.action_id.as_deref().is_none_or(valid_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WidgetActionEvent {
    pub widget_id: String,
    #[serde(default)]
    pub instance_id: String,
    pub action_id: String,
}

impl WidgetActionEvent {
    pub fn valid(&self) -> bool {
        valid_id(&self.widget_id)
            && (self.instance_id.is_empty() || valid_id(&self.instance_id))
            && valid_id(&self.action_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::Message;
    use serde_json::json;

    #[test]
    fn desktop_widget_spec_and_update_validate_and_roundtrip() {
        let spec = DesktopWidgetSpec {
            id: "today_income".into(),
            title: "今日收入".into(),
            description: "实时展示今日已赚金额与班次进度".into(),
            template: DesktopWidgetTemplate::Progress,
            default_size: [260, 128],
            min_refresh_ms: 1000,
        };
        assert!(spec.valid());

        let update = WidgetUpdate {
            widget_id: "today_income".into(),
            instance_id: String::new(),
            title: "今日已赚".into(),
            value: "¥168.50".into(),
            subtitle: "距下班还有 2 小时 15 分".into(),
            progress: Some(0.72),
            tone: PanelTone::Mint,
            items: vec![],
            action_id: Some("refresh".into()),
        };
        assert!(update.valid());

        let frame = Message::call(None, WIDGET_UPSERT, json!(update))
            .encode()
            .unwrap();
        let decoded = Message::decode(&frame[..frame.len() - 1]).unwrap();
        let Message::Call(call) = decoded else {
            panic!("expected call");
        };
        assert_eq!(call.method, WIDGET_UPSERT);
        let parsed: WidgetUpdate = serde_json::from_value(call.params).unwrap();
        assert_eq!(parsed, update);

        let mut bad = update;
        bad.progress = Some(1.5);
        assert!(!bad.valid());
    }
}
