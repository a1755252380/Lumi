use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

use lumi_sdk::{
    rpc::{
        self, AiChatMessage, AiChatRequest, AiDelta, AiGenerateRequest, AiGenerateResponse,
        Message, PanelEmbed, ThemeChanged,
    },
    slots::{SlotAction, SlotAddress, SlotContent, SlotUpdate, ACTION_INVOKE, SLOT_UPSERT},
    storage, Client, PluginConfig,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TarotConfig {
    pub default_spread: String,
    pub enable_dust: bool,
    pub fetch_rws_images: bool,
    pub use_host_ai: bool,
}

impl Default for TarotConfig {
    fn default() -> Self {
        Self {
            default_spread: "single".to_string(),
            enable_dust: true,
            fetch_rws_images: true,
            use_host_ai: true,
        }
    }
}

impl TarotConfig {
    pub fn from_plugin_config(cfg: &PluginConfig) -> Result<Self, String> {
        let mut parsed: TarotConfig =
            serde_json::from_value(Value::Object(cfg.values.clone())).map_err(|e| e.to_string())?;
        if !matches!(
            parsed.default_spread.as_str(),
            "single" | "trinity" | "choice"
        ) {
            parsed.default_spread = "single".to_string();
        }
        Ok(parsed)
    }
}

#[derive(Debug)]
pub enum HostToUi {
    Init {
        config: TarotConfig,
        data_dir: Option<PathBuf>,
        cache_dir: Option<PathBuf>,
    },
    ApplyConfig(TarotConfig),
    SurfaceChanged(lumi_sdk::surface::Changes),
    ThemeChanged {
        light: bool,
    },
    OpenPanel,
    OpenStandalone,
    PanelEmbed(PanelEmbed),
    AiDelta(u64, String),
    AiResult(u64, Result<String, String>),
    Shutdown,
}

#[derive(Debug)]
pub enum UiToHost {
    StandaloneClosed,
    RequestAi {
        reading: u64,
        system: String,
        input: String,
    },
}

pub struct IpcBridge {
    pub connected: bool,
    pub rx_from_host: Receiver<HostToUi>,
    pub tx_to_host: Sender<UiToHost>,
}

/// Attempts to connect to Lumi host via `Client::from_host_args("tarot")`.
/// If launched standalone (e.g. `cargo run -p plugin-tarot` without pipe args),
/// returns `connected = false` so the UI opens directly in standalone preview mode.
pub fn spawn_ipc_bridge() -> IpcBridge {
    let client = match Client::from_host_args("tarot") {
        Ok(c) => c,
        Err(_) => {
            return IpcBridge {
                connected: false,
                rx_from_host: mpsc::channel().1,
                tx_to_host: mpsc::channel().0,
            };
        }
    };

    bridge(client)
}

// 为单牌提示词和 380～550 字正文留出预算，仍由宿主按实际输入和用户限额决定能否发送。
const READING_OUTPUT_TOKENS: u32 = 960;

struct Pending {
    id: u64,
    reading: u64,
    last: Instant,
    // 仅在明确返回方法不存在且没有任何正文时允许兼容旧宿主。
    legacy: Option<AiGenerateRequest>,
    bytes: usize,
}

pub(super) fn bridge(mut client: Client) -> IpcBridge {
    let (tx_ui, rx_ui) = mpsc::channel::<HostToUi>();
    let (tx_host, rx_host) = mpsc::channel::<UiToHost>();
    thread::spawn(move || {
        let data_dir = client.snapshot.data_dir.clone();
        let download_dir = client.snapshot.download_dir.clone();
        let cache_dir = client.snapshot.cache_dir.clone();
        let models_dir = client.snapshot.models_dir.clone();
        if let Some(dir) = data_dir.clone() {
            let _ = storage::initialize_paths(dir, download_dir, cache_dir.clone(), models_dir);
        }

        let mut current_revision = client.snapshot.config.revision;
        let initial_cfg =
            TarotConfig::from_plugin_config(&client.snapshot.config).unwrap_or_default();

        let _ = tx_ui.send(HostToUi::Init {
            config: initial_cfg,
            data_dir,
            cache_dir,
        });

        // Handshake ready
        if let Ok(ready_id) = client.ready() {
            if let Ok(frame) = client.receive(Duration::from_secs(3)) {
                let _ = frame.result(ready_id);
            }
        }

        // Register grid entry slot so Lumi / Settings can launch 星语
        let _ = client.notify(
            SLOT_UPSERT,
            json!(SlotUpdate {
                address: SlotAddress {
                    slot_id: "tarot_entry".into(),
                    item_id: "main".into(),
                },
                content: SlotContent::Status {
                    title: "星语塔罗".into(),
                    detail: "1909 韦特 · 78 张典藏版".into(),
                },
                reaction: None,
            }),
        );

        let mut pending: Option<Pending> = None;

        loop {
            // Drain outbound commands from UI thread
            while let Ok(cmd) = rx_host.try_recv() {
                match cmd {
                    UiToHost::StandaloneClosed => {
                        let _ = client.notify(rpc::PANEL_STANDALONE_CLOSED, json!({}));
                    }
                    UiToHost::RequestAi {
                        reading,
                        system,
                        input,
                    } => {
                        let req = AiChatRequest::new(
                            &system,
                            vec![AiChatMessage::user(&input)],
                            READING_OUTPUT_TOKENS,
                        );
                        pending = None;
                        match client.ai_stream(&req) {
                            Ok(id) => {
                                pending = Some(Pending {
                                    id,
                                    reading,
                                    last: Instant::now(),
                                    legacy: Some(AiGenerateRequest::new(
                                        system,
                                        input,
                                        READING_OUTPUT_TOKENS,
                                    )),
                                    bytes: 0,
                                })
                            }
                            Err(_) => {
                                let _ = tx_ui.send(HostToUi::AiResult(
                                    reading,
                                    Err("无法发送推演请求".into()),
                                ));
                            }
                        }
                    }
                }
            }
            if pending
                .as_ref()
                .is_some_and(|p| p.last.elapsed() >= Duration::from_secs(45))
            {
                if let Some(p) = pending.take() {
                    let _ = tx_ui.send(HostToUi::AiResult(
                        p.reading,
                        Err("等待模型回复超时".into()),
                    ));
                }
            }

            let frame = match client.receive(Duration::from_millis(50)) {
                Ok(f) => f,
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                    ) =>
                {
                    continue;
                }
                Err(_) => {
                    let _ = tx_ui.send(HostToUi::Shutdown);
                    break;
                }
            };

            match frame {
                Message::Call(msg) => match msg.method.as_str() {
                    rpc::AI_DELTA if msg.id.is_none() => {
                        let Some(p) = pending.as_mut() else { continue };
                        let Ok(delta) = serde_json::from_value::<AiDelta>(msg.params) else {
                            continue;
                        };
                        if delta.request_id != p.id || delta.text.is_empty() {
                            continue;
                        }
                        p.legacy = None;
                        p.last = Instant::now();
                        p.bytes += delta.text.len();
                        if p.bytes > lumi_sdk::MAX_FRAME {
                            let _ = tx_ui.send(HostToUi::AiResult(
                                p.reading,
                                Err("推演内容超过长度限制".into()),
                            ));
                            pending = None;
                            continue;
                        }
                        let _ = tx_ui.send(HostToUi::AiDelta(p.reading, delta.text));
                    }
                    rpc::PING => {
                        if let Some(id) = msg.id {
                            let _ = client.reply(id, Value::Null);
                        }
                    }
                    rpc::SHUTDOWN => {
                        if let Some(id) = msg.id {
                            let _ = client.reply(id, Value::Null);
                        }
                        let _ = tx_ui.send(HostToUi::Shutdown);
                        break;
                    }
                    rpc::CONFIG_APPLY => {
                        if let Ok(cfg) = serde_json::from_value::<PluginConfig>(msg.params) {
                            if cfg.revision > current_revision {
                                match TarotConfig::from_plugin_config(&cfg) {
                                    Ok(parsed) => {
                                        current_revision = cfg.revision;
                                        let _ = tx_ui.send(HostToUi::ApplyConfig(parsed));
                                        if let Some(id) = msg.id {
                                            let _ = client.reply(id, Value::Null);
                                        }
                                    }
                                    Err(err) => {
                                        if let Some(id) = msg.id {
                                            let _ = client.reject(id, -32602, &err);
                                        }
                                    }
                                }
                            } else if let Some(id) = msg.id {
                                let _ = client.reply(id, Value::Null);
                            }
                        } else if let Some(id) = msg.id {
                            let _ = client.reject(id, -32602, "invalid config payload");
                        }
                    }
                    lumi_sdk::surface::CHANGED => {
                        let changes = lumi_sdk::surface::CURRENT.accept(msg.params);
                        if changes.embedded || changes.standalone {
                            let _ = tx_ui.send(HostToUi::SurfaceChanged(changes));
                        }
                    }
                    rpc::THEME_CHANGED => {
                        if let Ok(t) = serde_json::from_value::<ThemeChanged>(msg.params) {
                            let _ = tx_ui.send(HostToUi::ThemeChanged { light: t.light });
                        }
                    }
                    ACTION_INVOKE => {
                        if let Ok(act) = serde_json::from_value::<SlotAction>(msg.params) {
                            if act.action == "open_panel" {
                                let _ = tx_ui.send(HostToUi::OpenPanel);
                                if let Some(id) = msg.id {
                                    let _ = client.reply(id, Value::Null);
                                }
                            } else if let Some(id) = msg.id {
                                let _ = client.reject(id, -32602, "unknown action");
                            }
                        } else if let Some(id) = msg.id {
                            let _ = client.reject(id, -32602, "invalid action payload");
                        }
                    }
                    rpc::PANEL_OPEN_STANDALONE => {
                        let _ = tx_ui.send(HostToUi::OpenStandalone);
                    }
                    rpc::PANEL_EMBED => {
                        if let Ok(embed) = serde_json::from_value::<PanelEmbed>(msg.params) {
                            let _ = tx_ui.send(HostToUi::PanelEmbed(embed));
                        }
                    }
                    _ => {
                        if let Some(id) = msg.id {
                            let _ = client.reply(id, Value::Null);
                        }
                    }
                },
                other => {
                    let Some(p) = pending.as_mut() else { continue };
                    match &other {
                        Message::Success(r) if r.id == p.id => {}
                        Message::Failure(r) if r.id == p.id => {
                            // 早期 Lumi 将未知方法与参数错误都编码成 -32602，只匹配明确的未知方法文案。
                            if r.error.code == -32601
                                || (r.error.code == -32602
                                    && r.error.message == "unknown plugin RPC method")
                            {
                                if let Some(req) = p.legacy.take() {
                                    if let Ok(id) = client.ai_generate(&req) {
                                        p.id = id;
                                        p.last = Instant::now();
                                        continue;
                                    }
                                }
                            }
                        }
                        _ => continue,
                    }
                    let result = other
                        .result(p.id)
                        .map_err(|e| format!("宿主 AI 调用未完成：{e}"))
                        .and_then(|v| {
                            serde_json::from_value::<AiGenerateResponse>(v)
                                .ok()
                                .map(|r| r.text)
                                .filter(|s| !s.trim().is_empty())
                                .ok_or_else(|| "宿主返回了空的推演结果".to_owned())
                        });
                    let _ = tx_ui.send(HostToUi::AiResult(p.reading, result));
                    pending = None;
                }
            }
        }
    });

    IpcBridge {
        connected: true,
        rx_from_host: rx_ui,
        tx_to_host: tx_host,
    }
}
