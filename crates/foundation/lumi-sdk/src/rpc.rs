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

/// binding 为插件专属会话分区键，撤回共享时为 null。revision 只在当前宿主代内比较。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PersonaBinding {
    pub binding: Option<String>,
    pub revision: u64,
}

pub const SIDECAR_ANCHOR: &str = "sidecar.anchor";
pub const PANEL_EMBED: &str = "panel.embed";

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
        ).unwrap();
        assert!(!legacy.dark_mode);
        let mut layer = PanelOverlay { token: 3, kind: OverlayKind::Confirm, message: "移出队列？".into() };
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
