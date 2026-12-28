use std::io;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{MAX_FRAME, invalid};

pub const HELLO: &str = "plugin.hello";
pub const READY: &str = "plugin.ready";
pub const SNAPSHOT: &str = "host.snapshot";
pub const PING: &str = "plugin.ping";
pub const SHUTDOWN: &str = "plugin.shutdown";
pub const CONFIG_APPLY: &str = "config.apply";
/// Sidecar 在 ready 后发送空参数请求，成功后本次连接订阅绑定变化。
pub const PERSONA_CURRENT: &str = "persona.current";
pub const PERSONA_CHANGED: &str = "persona.changed";
pub const PERSONA_BINDING: &str = "persona-binding";

/// Sidecar 声明后可在设置中心由用户手动授权调用宿主默认 AI 渠道。
pub const AI_GENERATE_CAPABILITY: &str = "ai-generate";
/// 插件向宿主发起单轮 AI 文本生成请求（需先由用户在设置中心授权）。
pub const AI_GENERATE: &str = "ai.generate";
/// 插件向宿主发起独立多轮 AI 对话请求（需先由用户在设置中心授权；历史由插件自行维护）。
pub const AI_CHAT: &str = "ai.chat";
pub const AI_STREAM: &str = "ai.stream";
pub const AI_DELTA: &str = "ai.delta";
/// 仅正文增量，最终结果仍按请求 ID 以 AiChatResponse 返回。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiDelta {
    pub request_id: u64,
    pub text: String,
}
pub const AI_MAX_INPUT_BYTES: usize = 32 * 1024;
pub const AI_MAX_OUTPUT_TOKENS: u32 = 2048;
pub const AI_MAX_HISTORY_MESSAGES: usize = 24;

fn default_ai_max_tokens() -> u32 {
    512
}

/// 插件单轮 AI 生成请求。仅传递本次任务的提示词与输入，不得指定模型地址、密钥或读取陪伴上下文。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiGenerateRequest {
    #[serde(default)]
    pub system: String,
    pub input: String,
    #[serde(default = "default_ai_max_tokens")]
    pub max_tokens: u32,
    /// 可选：请求宿主附带当前陪伴人格的表达风格（须同时声明 `persona-binding` 且用户已开启人格共享）。
    #[serde(default)]
    pub use_persona_style: bool,
}

impl AiGenerateRequest {
    pub fn new(system: impl Into<String>, input: impl Into<String>, max_tokens: u32) -> Self {
        Self {
            system: system.into(),
            input: input.into(),
            max_tokens,
            use_persona_style: false,
        }
    }

    pub fn with_persona_style(mut self, enabled: bool) -> Self {
        self.use_persona_style = enabled;
        self
    }

    pub fn valid(&self) -> bool {
        !self.input.trim().is_empty()
            && self.system.len().saturating_add(self.input.len()) <= AI_MAX_INPUT_BYTES
            && (1..=AI_MAX_OUTPUT_TOKENS).contains(&self.max_tokens)
    }
}

/// 插件独立多轮对话中的单条消息角色（禁止在历史中注入 `system` 角色）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AiChatRole {
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiChatMessage {
    pub role: AiChatRole,
    pub content: String,
}

impl AiChatMessage {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: AiChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: AiChatRole::Assistant,
            content: content.into(),
        }
    }
}

/// 插件独立多轮 AI 对话请求。插件按自身会话键（或 `PersonaBinding.binding`）隔离历史，绝不读写宿主陪伴记忆。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiChatRequest {
    #[serde(default)]
    pub system: String,
    pub messages: Vec<AiChatMessage>,
    #[serde(default = "default_ai_max_tokens")]
    pub max_tokens: u32,
    /// 可选：请求宿主附带当前陪伴人格的表达风格（须同时声明 `persona-binding` 且用户已开启人格共享）。
    #[serde(default)]
    pub use_persona_style: bool,
}

impl AiChatRequest {
    pub fn new(system: impl Into<String>, messages: Vec<AiChatMessage>, max_tokens: u32) -> Self {
        Self {
            system: system.into(),
            messages,
            max_tokens,
            use_persona_style: false,
        }
    }

    pub fn with_persona_style(mut self, enabled: bool) -> Self {
        self.use_persona_style = enabled;
        self
    }

    pub fn valid(&self) -> bool {
        if self.messages.is_empty()
            || self.messages.len() > AI_MAX_HISTORY_MESSAGES
            || !(1..=AI_MAX_OUTPUT_TOKENS).contains(&self.max_tokens)
        {
            return false;
        }
        if self
            .messages
            .last()
            .is_none_or(|m| m.role != AiChatRole::User || m.content.trim().is_empty())
        {
            return false;
        }
        let mut total_bytes = self.system.len();
        for msg in &self.messages {
            if msg.content.trim().is_empty() {
                return false;
            }
            total_bytes = total_bytes.saturating_add(msg.content.len());
            if total_bytes > AI_MAX_INPUT_BYTES {
                return false;
            }
        }
        true
    }
}

/// 宿主返回的 AI 生成结果（单轮与多轮共用）。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AiGenerateResponse {
    pub text: String,
}

pub type AiChatResponse = AiGenerateResponse;

/// binding 为插件专属会话分区键，撤回共享时为 null。revision 只在当前宿主代内比较。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersonaBinding {
    pub binding: Option<String>,
    pub revision: u64,
}

pub const SIDECAR_ANCHOR: &str = "sidecar.anchor";
pub const PANEL_EMBED: &str = "panel.embed";
pub use crate::desktop_widget::{
    DESKTOP_WIDGET_CAPABILITY, DesktopWidgetSpec, DesktopWidgetTemplate, WIDGET_ACTION,
    WIDGET_REMOVE, WIDGET_UPSERT, WidgetActionEvent, WidgetKey, WidgetUpdate,
};
pub use crate::native_panel::{
    NATIVE_PANEL_CAPABILITY, PANEL_EVENT, PANEL_MOUNT, PANEL_OPEN_STANDALONE, PANEL_RENDER,
    PANEL_STANDALONE_CLOSED, PanelAction, PanelBadge, PanelEvent, PanelFormInput, PanelFormRow,
    PanelInputPatch, PanelListItem, PanelMount, PanelSection, PanelTextLine, PanelTimelineBar,
    PanelToast, PanelToggle, PanelTone, PanelView, STANDALONE_WINDOW_CAPABILITY,
};

/// 面板只能请求固定的展示类型。插件身份取自 RPC 会话，不接受自报 HWND、路由或命令。
pub const PANEL_OVERLAY: &str = "panel.overlay";
pub const PANEL_OVERLAY_RESULT: &str = "panel.overlay.result";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayKind {
    Loading,
    Confirm,
    Drawer,
    Close,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelOverlay {
    pub token: u64,
    pub kind: OverlayKind,
    pub message: String,
}

impl PanelOverlay {
    /// 限制面板文本长度，避免遮挡宿主标识和操作按钮。
    pub fn valid(&self) -> bool {
        self.token != 0
            && self.message.chars().count() <= 120
            && !self.message.chars().any(char::is_control)
            && (self.kind == OverlayKind::Close || !self.message.trim().is_empty())
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct OverlayResult {
    pub token: u64,
    pub confirmed: bool,
}

/// 宿主请求将插件管理面板嵌入设置中心内容区。
/// `parent_hwnd == 0` 或 `visible == false` 时脱离宿主并隐藏。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PanelEmbed {
    pub parent_hwnd: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub visible: bool,
    #[serde(default)]
    pub dark_mode: bool,
    #[serde(default)]
    pub accent_index: i32,
}

/// 虚拟桌面的物理像素坐标。窗口隐藏时通过 null 清除锚点。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SidecarEdge {
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SidecarAnchor {
    pub bounds: [i32; 4],
    pub dpi: u32,
    pub edge: SidecarEdge,
}

pub const THEME_CHANGED: &str = "theme.changed";
pub const MEDIA_STATE: &str = "media.state";
pub const WALLPAPER_THEME_HINT: &str = "wallpaper.theme_hint";
pub const WALLPAPER_APPLIED: &str = "wallpaper.applied";
/// 宿主向插件派发的全局快捷键触发通知。
pub const HOTKEY_TRIGGERED: &str = "hotkey.triggered";

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HotkeyTriggered {
    pub id: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ThemeChanged {
    pub light: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MediaState {
    pub playing: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WallpaperThemeHint {
    pub light: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WallpaperApplied {
    pub id: Option<String>,
    pub title: String,
    pub light: Option<bool>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    pub plugin_id: String,
    pub protocol: u32,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HelloResult {
    pub protocol: u32,
    pub generation: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostSnapshot {
    pub config: crate::PluginConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_dir: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_dir: Option<std::path::PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub models_dir: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(untagged)]
pub enum Message {
    Call(Call),
    Success(Success),
    Failure(Failure),
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    jsonrpc: Version,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Success {
    jsonrpc: Version,
    pub id: u64,
    pub result: Value,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    jsonrpc: Version,
    pub id: u64,
    pub error: RpcError,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum Version {
    #[serde(rename = "2.0")]
    V2,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RpcError {
    pub code: i32,
    pub message: String,
}

impl Message {
    pub fn call(id: Option<u64>, method: impl Into<String>, params: Value) -> Self {
        Self::Call(Call {
            jsonrpc: Version::V2,
            id,
            method: method.into(),
            params,
        })
    }

    pub fn success(id: u64, result: Value) -> Self {
        Self::Success(Success {
            jsonrpc: Version::V2,
            id,
            result,
        })
    }

    pub fn failure(id: u64, code: i32, message: impl Into<String>) -> Self {
        Self::Failure(Failure {
            jsonrpc: Version::V2,
            id,
            error: RpcError {
                code,
                message: message.into(),
            },
        })
    }

    pub fn encode(&self) -> io::Result<Vec<u8>> {
        let mut bytes = serde_json::to_vec(self)?;
        if bytes.len() > MAX_FRAME {
            return Err(invalid("RPC frame exceeds 64 KiB"));
        }
        bytes.push(b'\n');
        Ok(bytes)
    }

    pub fn decode(frame: &[u8]) -> io::Result<Self> {
        if frame.len() > MAX_FRAME {
            return Err(invalid("RPC frame exceeds 64 KiB"));
        }
        let message = serde_json::from_slice(frame)?;
        if let Self::Call(Call { method, .. }) = &message
            && (method.is_empty() || method.len() > 64)
        {
            return Err(invalid("invalid RPC method"));
        }
        Ok(message)
    }

    pub fn result(self, id: u64) -> io::Result<Value> {
        match self {
            Self::Success(reply) if reply.id == id => Ok(reply.result),
            Self::Failure(reply) if reply.id == id => Err(io::Error::other(reply.error.message)),
            _ => Err(invalid("unexpected RPC response")),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn preserves_request_response_and_notification_ids() {
        let check = |message: Message| {
            let mut bytes = message.encode().unwrap();
            assert_eq!(bytes.pop(), Some(b'\n'));
            Message::decode(&bytes).unwrap()
        };
        assert!(
            matches!(check(Message::call(Some(1), HELLO, json!({}))), Message::Call(call) if call.id == Some(1))
        );
        assert!(
            matches!(check(Message::call(None, SNAPSHOT, json!({}))), Message::Call(call) if call.id.is_none())
        );
        assert_eq!(
            check(Message::success(1, json!("ok"))).result(1).unwrap(),
            "ok"
        );
        assert!(check(Message::success(1, Value::Null)).result(2).is_err());
    }

    #[test]
    fn rejects_wrong_versions_mixed_message_shapes_and_large_frames() {
        assert!(Message::decode(br#"{"jsonrpc":"1.0","method":"plugin.ping","id":1}"#).is_err());
        assert!(
            Message::decode(br#"{"jsonrpc":"2.0","method":"plugin.ping","id":1,"result":null}"#)
                .is_err()
        );
        assert!(Message::decode(&vec![b' '; MAX_FRAME + 1]).is_err());
        assert!(
            Message::call(None, "data", json!("x".repeat(MAX_FRAME)))
                .encode()
                .is_err()
        );
    }
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    #[test]
    fn overlay_is_bounded_and_legacy_embed_still_decodes() {
        let legacy: PanelEmbed = serde_json::from_str(
            r#"{"parent_hwnd":1,"x":0,"y":0,"width":640,"height":480,"visible":true}"#,
        )
        .unwrap();
        assert!(!legacy.dark_mode);
        let mut layer = PanelOverlay {
            token: 3,
            kind: OverlayKind::Confirm,
            message: "移出队列？".into(),
        };
        assert!(layer.valid());
        layer.message = "a".repeat(121);
        assert!(!layer.valid());
        layer.message.clear();
        assert!(!layer.valid());
        layer.kind = OverlayKind::Close;
        assert!(layer.valid());
        layer.token = 0;
        assert!(!layer.valid());
    }
}

#[test]
fn ai_stream_frames_are_correlated() {
    let data = serde_json::json!({"request_id":77,"text":"内容"});
    let event = Message::call(None, AI_DELTA, data.clone());
    let value = serde_json::to_value(event).unwrap();
    assert_eq!(value["method"], "ai.delta");
    assert!(value["id"].is_null());
    let delta: AiDelta = serde_json::from_value(value["params"].clone()).unwrap();
    assert_eq!(delta.request_id, 77);
    assert_eq!(delta.text, "内容");
}
