use std::time::{Duration, Instant};

use lumi_core::event::{
    MediaProgress, MediaSessionInfo, PluginDockWidget, PluginIslandCard, PluginToast,
};
use serde::Deserialize;
use serde_json::{Value, json};

pub const MAX_LINE_BYTES: usize = 64 * 1024;

pub(crate) enum Request {
    MediaUpdate(MediaSessionInfo, Option<MediaProgress>),
    MediaClear,
    RegisterDock(PluginDockWidget, bool),
    UnregisterDock(String),
    RegisterCard(PluginIslandCard, bool, Option<Duration>),
    UnregisterCard(String),
    Toast(PluginToast),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RpcError {
    Parse,
    InvalidRequest,
    UnknownMethod,
    InvalidParams,
    Capacity,
    Ownership,
}

impl RpcError {
    fn wire(self) -> (i32, &'static str) {
        match self {
            Self::Parse => (-32700, "Parse error"),
            Self::InvalidRequest => (-32600, "Invalid Request"),
            Self::UnknownMethod => (-32601, "Method not found"),
            Self::InvalidParams => (-32602, "Invalid params"),
            Self::Capacity => (-32001, "Registration limit reached"),
            Self::Ownership => (-32002, "Registration belongs to another client"),
        }
    }
}

pub(crate) fn dispatch_line(line: &[u8], mut apply: impl FnMut(Request) -> Result<(), RpcError>) -> Option<Vec<u8>> {
    let error = |err: RpcError| response(Value::Null, Err(err));
    if line.len() > MAX_LINE_BYTES {
        return Some(error(RpcError::InvalidRequest));
    }
    let Ok(value) = serde_json::from_slice::<Value>(line) else {
        return Some(error(RpcError::Parse));
    };
    if let Some(batch) = value.as_array() {
        if batch.is_empty() || batch.len() > 16 {
            return Some(error(RpcError::InvalidRequest));
        }
        let replies: Vec<_> = batch.iter().filter_map(|message| dispatch(message, &mut apply)).collect();
        return (!replies.is_empty()).then(|| encode(&replies));
    }
    dispatch(&value, apply).map(|reply| encode(&reply))
}

fn dispatch(message: &Value, mut apply: impl FnMut(Request) -> Result<(), RpcError>) -> Option<Value> {
    let id = message.get("id");
    if message["jsonrpc"] != "2.0" || !message["method"].is_string()
        || id.is_some_and(|id| !id.is_null() && !id.is_number()
            && !id.as_str().is_some_and(|text| text.len() <= 128))
    {
        return Some(response_value(Value::Null, Err(RpcError::InvalidRequest)));
    }
    let result = parse(message["method"].as_str().unwrap(), &message["params"]).and_then(&mut apply);
    id.map(|id| response_value(id.clone(), result))
}

fn response(id: Value, result: Result<(), RpcError>) -> Vec<u8> {
    encode(&response_value(id, result))
}

fn response_value(id: Value, result: Result<(), RpcError>) -> Value {
    match result {
        Ok(()) => json!({"jsonrpc":"2.0","id":id,"result":null}),
        Err(error) => {
            let (code, message) = error.wire();
            json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
        }
    }
}

fn encode(value: &impl serde::Serialize) -> Vec<u8> {
    let mut bytes = serde_json::to_vec(value).expect("JSON-RPC messages serialize");
    bytes.push(b'\n');
    bytes
}

pub(crate) fn notification(method: &str, params: Value) -> Vec<u8> {
    encode(&json!({"jsonrpc":"2.0","method":method,"params":params}))
}

#[derive(Deserialize)]
struct DockParams {
    id: String,
    #[serde(alias = "label")]
    title: String,
    #[serde(default, alias = "value", deserialize_with = "display_text")]
    subtitle: String,
    progress: Option<f32>,
    accent_rgb: Option<[u8; 3]>,
    target_bar: Option<String>,
    #[serde(default = "ephemeral")]
    ephemeral: bool,
}

#[derive(Deserialize)]
struct CardParams {
    id: String,
    title: String,
    #[serde(default, alias = "detail")]
    body: String,
    progress: Option<f32>,
    badge: Option<String>,
    accent_rgb: Option<[u8; 3]>,
    ttl_secs: Option<u32>,
    #[serde(default = "ephemeral")]
    ephemeral: bool,
}

fn display_text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    match Value::deserialize(deserializer)? {
        Value::String(text) => Ok(text),
        Value::Number(number) => Ok(number.to_string()),
        Value::Null => Ok(String::new()),
        _ => Err(serde::de::Error::custom("expected text or a number")),
    }
}

fn ephemeral() -> bool {
    true
}

fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64
        && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"_-.:".contains(&byte))
}

fn valid_text(text: &str, limit: usize) -> bool {
    text.len() <= limit && !text.contains('\0')
}

fn valid_progress(progress: Option<f32>) -> bool {
    progress.is_none_or(|progress| (0.0..=1.0).contains(&progress))
}

fn deserialize<T: for<'de> Deserialize<'de>>(params: &Value) -> Result<T, RpcError> {
    T::deserialize(params).map_err(|_| RpcError::InvalidParams)
}

fn parse(method: &str, params: &Value) -> Result<Request, RpcError> {
    let invalid = RpcError::InvalidParams;
    Ok(match method {
        "media.update" => {
            let title = params["title"].as_str().map(str::trim).filter(|title| !title.is_empty()).ok_or(invalid)?;
            let string = |field: &str| params[field].as_str().unwrap_or_default().to_owned();
            let progress = params["duration_secs"].as_f64()
                .filter(|&duration| duration > 0.0 && Duration::try_from_secs_f64(duration).is_ok())
                .map(|duration_seconds| MediaProgress {
                    position_seconds: params["position_secs"].as_f64().unwrap_or_default().clamp(0.0, duration_seconds),
                    duration_seconds,
                    sampled_at: Instant::now(),
                });
            Request::MediaUpdate(MediaSessionInfo {
                is_video: false,
                title: title.into(),
                artist: string("artist"),
                album: string("album"),
                lyric: params["lyric"].as_str().map(str::to_owned),
                is_playing: params["is_playing"].as_bool().ok_or(invalid)?,
                can_seek: params["can_seek"].as_bool().unwrap_or(true),
                accent_rgb: deserialize(&params["accent_rgb"]).ok(),
                artwork: None,
                source_app: params["source_app"].as_str().unwrap_or("Bridge").into(),
                song_id: params["song_id"].as_u64().filter(|&id| id > 0),
                volume: None,
            }, progress)
        }
        "media.clear" => Request::MediaClear,
        "register_dock_widget" => {
            let p: DockParams = deserialize(params)?;
            if !valid_id(&p.id) || p.title.trim().is_empty() || !valid_text(&p.title, 128)
                || !valid_text(&p.subtitle, 256) || !valid_progress(p.progress)
                || p.target_bar.as_ref().is_some_and(|bar| bar.trim().is_empty() || !valid_text(bar, 128))
            {
                return Err(invalid);
            }
            Request::RegisterDock(PluginDockWidget {
                id:p.id, title:p.title, subtitle:p.subtitle, progress:p.progress,
                accent_rgb:p.accent_rgb, target_bar:p.target_bar,
            }, p.ephemeral)
        }
        "register_island_card" => {
            let p: CardParams = deserialize(params)?;
            if !valid_id(&p.id) || p.title.trim().is_empty() || !valid_text(&p.title, 128)
                || !valid_text(&p.body, 512) || !valid_progress(p.progress)
                || p.badge.as_ref().is_some_and(|badge| !valid_text(badge, 64))
                || p.ttl_secs.is_some_and(|ttl| !(1..=86_400).contains(&ttl))
            {
                return Err(invalid);
            }
            Request::RegisterCard(PluginIslandCard {
                id:p.id, title:p.title, body:p.body, progress:p.progress,
                badge:p.badge, accent_rgb:p.accent_rgb,
            }, p.ephemeral, p.ttl_secs.map(|ttl| Duration::from_secs(u64::from(ttl))))
        }
        "unregister_dock_widget" | "unregister_island_card" => {
            let id = params["id"].as_str().filter(|id| valid_id(id)).ok_or(invalid)?.to_owned();
            if method == "unregister_dock_widget" { Request::UnregisterDock(id) }
            else { Request::UnregisterCard(id) }
        }
        "toast.push" | "push_toast" => {
            let title = params["title"].as_str().ok_or(invalid)?;
            let detail = params["detail"].as_str().unwrap_or_default();
            let legacy = method == "toast.push";
            if !legacy && (title.trim().is_empty() || !valid_text(title, 128) || !valid_text(detail, 512)) {
                return Err(invalid);
            }
            Request::Toast(PluginToast {
                title: title.into(), detail: detail.into(),
                duration_ms: params["duration_ms"].as_u64().unwrap_or(2500)
                    .clamp(1, if legacy { 0x7fff_ffff } else { 30_000 }) as u32,
            })
        }
        _ => return Err(RpcError::UnknownMethod),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_aliases_progress_and_notification_rules() {
        let line = br#"{"jsonrpc":"2.0","id":4,"method":"register_dock_widget","params":{"id":"demo","label":"Demo","value":12,"progress":0.4}}"#;
        let reply = dispatch_line(line, |request| {
            assert!(matches!(request, Request::RegisterDock(widget, true) if widget.subtitle == "12"));
            Ok(())
        }).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["id"], 4);
        let reply = dispatch_line(br#"{"jsonrpc":"2.0","id":1,"method":"register_island_card","params":{"id":"x","title":"x","progress":1.1}}"#, |_| panic!("invalid card")).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["error"]["code"], -32602);
        assert!(dispatch_line(br#"{"jsonrpc":"2.0","method":"toast.push","params":{"title":"hello"}}"#, |request| {
            assert!(matches!(request, Request::Toast(toast) if toast.duration_ms == 2500));
            Ok(())
        }).is_none());
    }

    #[test]
    fn replies_to_batch_requests_and_rejects_overlong_lines() {
        let line = br#"[{"jsonrpc":"2.0","method":"media.clear"},{"jsonrpc":"2.0","id":"request","method":"missing"}]"#;
        let reply = dispatch_line(line, |_| Ok(())).unwrap();
        let value: Value = serde_json::from_slice(&reply).unwrap();
        assert_eq!(value.as_array().unwrap().len(), 1);
        assert_eq!(value[0]["error"]["code"], -32601);
        let reply = dispatch_line(&vec![b' '; MAX_LINE_BYTES + 1], |_| panic!("oversize request")).unwrap();
        assert_eq!(serde_json::from_slice::<Value>(&reply).unwrap()["error"]["code"], -32600);
    }
}
