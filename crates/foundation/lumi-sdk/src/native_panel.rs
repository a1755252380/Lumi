//! 宿主原生渲染面板协议（方案 A：分层结构化面板模型）。
//! 纯数据结构，无 GUI 依赖，插件与宿主共享同一套序列化与合法性校验。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::valid_id;

/// 插件 manifest.json 中声明启用宿主原生渲染的能力名。
pub const NATIVE_PANEL_CAPABILITY: &str = "native-panel";
/// 插件 manifest.json 中声明支持以独立顶层窗口打开的能力名。
pub const STANDALONE_WINDOW_CAPABILITY: &str = "standalone-window";
/// 宿主 → 插件：通知原生管理面板是否处于可见挂载态。
pub const PANEL_MOUNT: &str = "panel.mount";
/// 插件 → 宿主：推送最新面板视图快照。
pub const PANEL_RENDER: &str = "panel.render";
/// 宿主 → 插件：转发用户在原生面板触发的交互事件。
pub const PANEL_EVENT: &str = "panel.event";
/// 宿主 → 插件：要求插件脱离嵌入并以独立顶层窗口打开/前置。
pub const PANEL_OPEN_STANDALONE: &str = "panel.open_standalone";
/// 插件 → 宿主：独立顶层窗口被用户关闭后上报，供设置中心自动收回嵌入态。
pub const PANEL_STANDALONE_CLOSED: &str = "panel.standalone_closed";

pub const MAX_TOOLBAR_ACTIONS: usize = 6;
pub const MAX_SECTIONS: usize = 8;
pub const MAX_FORM_ROWS: usize = 4;
pub const MAX_ROW_INPUTS: usize = 4;
pub const MAX_ROW_ACTIONS: usize = 4;
pub const MAX_LIST_ITEMS: usize = 80;
pub const MAX_ITEM_BADGES: usize = 4;
pub const MAX_ITEM_ACTIONS: usize = 6;
pub const MAX_ITEM_LINES: usize = 3;
pub const MAX_TIMELINE_BARS: usize = 40;
pub const MAX_EVENT_INPUTS: usize = 16;

fn default_true() -> bool {
    true
}

fn default_stretch() -> i32 {
    1
}

fn valid_text(value: &str, max_chars: usize, allow_empty: bool) -> bool {
    let count = value.chars().count();
    (allow_empty || !value.trim().is_empty())
        && count <= max_chars
        && !value.chars().any(char::is_control)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelTone {
    #[default]
    Neutral,
    Amber,
    Mint,
    Accent,
    Danger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelMount {
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelToast {
    pub seq: u64,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelInputPatch {
    pub seq: u64,
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelAction {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub primary: bool,
    #[serde(default)]
    pub danger: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub submit_inputs: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub require_non_empty: Option<String>,
}

impl PanelAction {
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_text(&self.label, 32, false)
            && valid_text(&self.target_id, 128, true)
            && self
                .require_non_empty
                .as_deref()
                .is_none_or(valid_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelFormInput {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub placeholder: String,
    #[serde(default = "default_stretch")]
    pub stretch: i32,
}

impl PanelFormInput {
    pub fn valid(&self) -> bool {
        valid_id(&self.key)
            && valid_text(&self.label, 40, false)
            && valid_text(&self.placeholder, 80, true)
            && (1..=4).contains(&self.stretch)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelFormRow {
    #[serde(default)]
    pub inputs: Vec<PanelFormInput>,
    #[serde(default)]
    pub actions: Vec<PanelAction>,
}

impl PanelFormRow {
    pub fn valid(&self) -> bool {
        self.inputs.len() <= MAX_ROW_INPUTS
            && self.actions.len() <= MAX_ROW_ACTIONS
            && (!self.inputs.is_empty() || !self.actions.is_empty())
            && self.inputs.iter().all(PanelFormInput::valid)
            && self.actions.iter().all(PanelAction::valid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelBadge {
    pub text: String,
    #[serde(default)]
    pub tone: PanelTone,
}

impl PanelBadge {
    pub fn valid(&self) -> bool {
        valid_text(&self.text, 24, false)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelTextLine {
    pub text: String,
    #[serde(default)]
    pub tone: PanelTone,
}

impl PanelTextLine {
    pub fn valid(&self) -> bool {
        valid_text(&self.text, 260, true)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelToggle {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub target_id: String,
    pub checked: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl PanelToggle {
    pub fn valid(&self) -> bool {
        valid_id(&self.id)
            && valid_text(&self.label, 40, false)
            && valid_text(&self.target_id, 128, true)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelTimelineBar {
    pub label: String,
    pub start: f32,
    pub span: f32,
    pub duration: String,
    #[serde(default)]
    pub failed: bool,
}

impl PanelTimelineBar {
    pub fn valid(&self) -> bool {
        valid_text(&self.label, 64, false)
            && valid_text(&self.duration, 24, false)
            && self.start.is_finite()
            && self.span.is_finite()
            && (0.0..=1.0).contains(&self.start)
            && (0.0..=1.0).contains(&self.span)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelListItem {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub highlight: PanelTone,
    #[serde(default)]
    pub badges: Vec<PanelBadge>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count_action: Option<PanelAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toggle: Option<PanelToggle>,
    #[serde(default)]
    pub actions: Vec<PanelAction>,
    #[serde(default)]
    pub lines: Vec<PanelTextLine>,
}

impl PanelListItem {
    pub fn valid(&self) -> bool {
        valid_text(&self.id, 128, false)
            && valid_text(&self.title, 80, false)
            && self.badges.len() <= MAX_ITEM_BADGES
            && self.badges.iter().all(PanelBadge::valid)
            && self.count_action.as_ref().is_none_or(PanelAction::valid)
            && self.toggle.as_ref().is_none_or(PanelToggle::valid)
            && self.actions.len() <= MAX_ITEM_ACTIONS
            && self.actions.iter().all(PanelAction::valid)
            && self.lines.len() <= MAX_ITEM_LINES
            && self.lines.iter().all(PanelTextLine::valid)
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PanelSection {
    Form {
        id: String,
        #[serde(default)]
        rows: Vec<PanelFormRow>,
    },
    List {
        id: String,
        #[serde(default)]
        compact: bool,
        #[serde(default)]
        empty_text: String,
        #[serde(default)]
        items: Vec<PanelListItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        footer_action: Option<PanelAction>,
    },
    Timeline {
        id: String,
        title: String,
        #[serde(default)]
        bars: Vec<PanelTimelineBar>,
    },
    Detail {
        id: String,
        title: String,
        body: String,
    },
}

impl PanelSection {
    pub fn valid(&self) -> bool {
        match self {
            Self::Form { id, rows } => {
                valid_id(id)
                    && !rows.is_empty()
                    && rows.len() <= MAX_FORM_ROWS
                    && rows.iter().all(PanelFormRow::valid)
            }
            Self::List {
                id,
                empty_text,
                items,
                footer_action,
                ..
            } => {
                valid_id(id)
                    && valid_text(empty_text, 120, true)
                    && items.len() <= MAX_LIST_ITEMS
                    && items.iter().all(PanelListItem::valid)
                    && footer_action.as_ref().is_none_or(PanelAction::valid)
            }
            Self::Timeline { id, title, bars } => {
                valid_id(id)
                    && valid_text(title, 80, false)
                    && bars.len() <= MAX_TIMELINE_BARS
                    && bars.iter().all(PanelTimelineBar::valid)
            }
            Self::Detail { id, title, body } => {
                valid_id(id)
                    && valid_text(title, 80, false)
                    && body.chars().count() <= 4096
                    && !body
                        .chars()
                        .any(|c| c.is_control() && c != '\n' && c != '\r' && c != '\t')
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelView {
    pub revision: u64,
    #[serde(default)]
    pub busy: bool,
    #[serde(default)]
    pub busy_message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub toast: Option<PanelToast>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_patch: Option<PanelInputPatch>,
    #[serde(default)]
    pub toolbar_left: Vec<PanelAction>,
    #[serde(default)]
    pub toolbar_right: Vec<PanelAction>,
    #[serde(default)]
    pub banner: String,
    #[serde(default)]
    pub sections: Vec<PanelSection>,
}

impl PanelView {
    /// 严格校验快照字段、上限和合法性，防止异常或超长载荷破坏宿主渲染。
    pub fn valid(&self) -> bool {
        let toast_ok = self.toast.as_ref().is_none_or(|t| {
            t.seq > 0 && valid_text(&t.message, 120, false)
        });
        let patch_ok = self.input_patch.as_ref().is_none_or(|p| {
            p.seq > 0
                && p.values.len() <= MAX_EVENT_INPUTS
                && p.values
                    .iter()
                    .all(|(k, v)| valid_id(k) && valid_text(v, 512, true))
        });
        toast_ok
            && patch_ok
            && valid_text(&self.busy_message, 80, true)
            && self.toolbar_left.len() <= MAX_TOOLBAR_ACTIONS
            && self.toolbar_left.iter().all(PanelAction::valid)
            && self.toolbar_right.len() <= MAX_TOOLBAR_ACTIONS
            && self.toolbar_right.iter().all(PanelAction::valid)
            && valid_text(&self.banner, 160, true)
            && self.sections.len() <= MAX_SECTIONS
            && self.sections.iter().all(PanelSection::valid)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelEvent {
    pub action: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
}

impl PanelEvent {
    pub fn valid(&self) -> bool {
        valid_id(&self.action)
            && valid_text(&self.target_id, 128, true)
            && self.inputs.len() <= MAX_EVENT_INPUTS
            && self
                .inputs
                .iter()
                .all(|(k, v)| valid_id(k) && valid_text(v, 512, true))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rpc::Message;
    use serde_json::json;

    #[test]
    fn panel_view_and_event_roundtrip_and_bounds() {
        let mut patch = BTreeMap::new();
        patch.insert("exe_path".into(), "C:\\Apps\\demo.exe".into());
        let view = PanelView {
            revision: 3,
            busy: false,
            busy_message: String::new(),
            toast: Some(PanelToast {
                seq: 1,
                message: "已添加断网规则".into(),
            }),
            input_patch: Some(PanelInputPatch {
                seq: 2,
                values: patch,
            }),
            toolbar_left: vec![PanelAction {
                id: "tab_rules".into(),
                label: "受控程序 (1)".into(),
                target_id: String::new(),
                primary: true,
                danger: false,
                enabled: true,
                submit_inputs: false,
                require_non_empty: None,
            }],
            toolbar_right: vec![],
            banner: "仅记录受控程序的拦截请求".into(),
            sections: vec![
                PanelSection::Form {
                    id: "add_rule_form".into(),
                    rows: vec![PanelFormRow {
                        inputs: vec![PanelFormInput {
                            key: "exe_path".into(),
                            label: "程序路径".into(),
                            placeholder: "选择或输入 .exe 路径".into(),
                            stretch: 1,
                        }],
                        actions: vec![PanelAction {
                            id: "add_rule".into(),
                            label: "添加并断网".into(),
                            target_id: String::new(),
                            primary: true,
                            danger: false,
                            enabled: true,
                            submit_inputs: true,
                            require_non_empty: Some("exe_path".into()),
                        }],
                    }],
                },
                PanelSection::List {
                    id: "rules_list".into(),
                    compact: false,
                    empty_text: "暂无受控程序".into(),
                    items: vec![PanelListItem {
                        id: "rule-1".into(),
                        title: "DemoApp".into(),
                        highlight: PanelTone::Amber,
                        badges: vec![PanelBadge {
                            text: "临时放行".into(),
                            tone: PanelTone::Amber,
                        }],
                        count_action: Some(PanelAction {
                            id: "view_app_logs".into(),
                            label: "已拦截 3 次".into(),
                            target_id: "rule-1".into(),
                            primary: false,
                            danger: false,
                            enabled: true,
                            submit_inputs: false,
                            require_non_empty: None,
                        }),
                        toggle: None,
                        actions: vec![],
                        lines: vec![PanelTextLine {
                            text: "C:\\Apps\\demo.exe".into(),
                            tone: PanelTone::Neutral,
                        }],
                    }],
                    footer_action: None,
                },
            ],
        };
        assert!(view.valid());
        let frame = Message::call(None, PANEL_RENDER, json!(view))
            .encode()
            .unwrap();
        let decoded = Message::decode(&frame[..frame.len() - 1]).unwrap();
        let Message::Call(call) = decoded else {
            panic!("expected call");
        };
        assert_eq!(call.method, PANEL_RENDER);
        let parsed: PanelView = serde_json::from_value(call.params).unwrap();
        assert_eq!(parsed, view);

        let mut bad = view.clone();
        bad.toolbar_left[0].id = "INVALID ID!".into();
        assert!(!bad.valid());

        let mut too_many = view;
        too_many.sections = vec![PanelSection::List {
            id: "overflow".into(),
            compact: true,
            empty_text: String::new(),
            items: (0..=MAX_LIST_ITEMS)
                .map(|i| PanelListItem {
                    id: format!("i-{i}"),
                    title: "item".into(),
                    highlight: PanelTone::Neutral,
                    badges: vec![],
                    count_action: None,
                    toggle: None,
                    actions: vec![],
                    lines: vec![],
                })
                .collect(),
            footer_action: None,
        }];
        assert!(!too_many.valid());

        let ev = PanelEvent {
            action: "add_rule".into(),
            target_id: String::new(),
            inputs: BTreeMap::from([("exe_path".into(), "C:\\a.exe".into())]),
        };
        assert!(ev.valid());
        let bad_ev = PanelEvent {
            action: "bad action".into(),
            target_id: String::new(),
            inputs: BTreeMap::new(),
        };
        assert!(!bad_ev.valid());
    }
}
