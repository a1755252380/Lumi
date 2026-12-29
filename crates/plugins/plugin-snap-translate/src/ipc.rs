//! 独立后台线程 Named Pipe 通信循环
//! 支持：HELLO/READY、PING(5s)、SHUTDOWN(2s)、CONFIG_APPLY、THEME_CHANGED、
//! theme.surface.v1、PANEL_OPEN_STANDALONE、PANEL_MOUNT、PANEL_EVENT、PANEL_RENDER、
//! hotkey.triggered、ai.stream / ai.delta

use crate::config::{OfflineModelId, SnapTranslateConfig};
use crate::models;
use crate::native_view::{self, NativePanelAction};
use crate::storage_paths::{self, PluginDirs};
use crate::translate::ai::{self, AiTaskKind};
use lumi_sdk::{
    native_panel::PanelView,
    rpc::{
        self, AiChatResponse, AiDelta, Message, AI_DELTA, PANEL_EVENT, PANEL_MOUNT, PANEL_RENDER,
        PANEL_STANDALONE_CLOSED,
    },
    Client,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub const METHOD_HOTKEY_TRIGGERED: &str = "hotkey.triggered";
pub const METHOD_THEME_SURFACE_V1: &str = "theme.surface.v1";

#[derive(Debug, Deserialize)]
struct HotkeyTriggeredParams {
    id: String,
}

#[derive(Debug, Clone, Copy)]
pub struct SurfaceStyle {
    pub material: i32,
    pub tone: i32,
    pub dark: bool,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            material: 0,
            tone: 0,
            dark: false,
        }
    }
}

/// 窗口未创建前仅在纯 Rust 内存中缓存最新状态（Strict Lazy UI）
pub struct SharedHostState {
    pub config: SnapTranslateConfig,
    pub config_revision: u64,
    pub active_offline: OfflineModelId,
    pub rapid_ocr_enabled: bool,
    pub surface: SurfaceStyle,
    pub dirs: Option<PluginDirs>,
}

impl Default for SharedHostState {
    fn default() -> Self {
        Self {
            config: SnapTranslateConfig::default(),
            config_revision: 0,
            active_offline: OfflineModelId::None,
            rapid_ocr_enabled: false,
            surface: SurfaceStyle::default(),
            dirs: None,
        }
    }
}

/// IPC 后台线程 -> 主协调器 / UI 事件
#[derive(Debug, Clone)]
pub enum HostEvent {
    OpenStandalone,
    HotkeySnap,
    HotkeyQuickTranslate,
    ConfigUpdated(SnapTranslateConfig),
    SurfaceUpdated(SurfaceStyle),
    NativePanelMount(bool),
    NativePanelEvent(NativePanelAction),
    AiDelta { target_tag: String, text: String },
    AiFinished { target_tag: String, full_text: String },
    AiError { target_tag: String, unauthorized: bool, message: String },
    Shutdown,
}

/// 主协调器 / UI -> IPC 后台线程出站请求
#[derive(Debug)]
pub enum IpcCommand {
    StandaloneClosed,
    Options(Option<OfflineModelId>, Option<OfflineModelId>),
    RenderNativePanel(PanelView),
    StartAiStream {
        target_tag: String,
        kind: AiTaskKind,
        source_text: String,
        src_is_zh: bool,
        context_text: Option<String>,
    },
    CancelAiStreams,
}

pub fn spawn_ipc_thread(
    shared: Arc<RwLock<SharedHostState>>,
    event_tx: Sender<HostEvent>,
) -> io::Result<(Sender<IpcCommand>, std::thread::JoinHandle<()>)> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<IpcCommand>();

    let handle = std::thread::Builder::new()
        .name("lumi-ipc".into())
        .spawn(move || {
            if let Err(err) = run_ipc_loop(shared, event_tx.clone(), cmd_rx) {
                eprintln!("[snap-translate] IPC loop ended: {err}");
            }
            let _ = event_tx.send(HostEvent::Shutdown);
        })?;

    Ok((cmd_tx, handle))
}

fn parse_surface_params(params: &Value) -> Option<SurfaceStyle> {
    let standalone = params.get("standalone")?;
    let mat_str = standalone.get("material")?.as_str().unwrap_or("liquid_glass");
    let tone_str = standalone.get("tone").and_then(|v| v.as_str()).unwrap_or("default");
    let dark = standalone.get("dark").and_then(|v| v.as_bool()).unwrap_or(false);
    let material = match mat_str {
        "liquid_glass" => 0,
        "acrylic" => 1,
        "mica" => 2,
        "metal" => 3,
        "paper" => 4,
        "obsidian" => 5,
        "borderless" => 6,
        _ => 0,
    };
    let tone = match tone_str {
        "cyber" => 1,
        "studio" => 2,
        _ => 0,
    };
    Some(SurfaceStyle { material, tone, dark })
}

fn options(dirs: &PluginDirs, status: (Option<OfflineModelId>, Option<OfflineModelId>)) -> Value {
    let mut rows = vec![json!({"value":"none","disabled":false})];
    for spec in models::MODEL_SPECS {
        let installed = models::is_installed(dirs, spec.id);
        let hint = if installed { "" }
            else if status.0 == Some(spec.id) { "下载中" }
            else if status.1 == Some(spec.id) { "下载未完成，可重试" }
            else { "未下载" };
        rows.push(json!({"value":spec.id,"disabled":!installed,"hint":hint}));
    }
    json!({"preferred_offline":rows})
}

#[test]
fn option_snapshot_unlocks_only_after_model_installation() {
    let root = std::env::temp_dir().join(format!("lumi-snap-options-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let dirs = PluginDirs { data_dir:root.clone(), cache_dir:root.clone(), models_dir:root.clone() };
    let manifest: lumi_sdk::Manifest = serde_json::from_str(include_str!("../manifest.json")).unwrap();
    manifest.validate().unwrap();
    let snapshot = || {
        let states: lumi_sdk::OptionStates = serde_json::from_value(options(&dirs,(None,None))).unwrap();
        lumi_sdk::validate_option_states(&manifest.settings_schema,&states).unwrap();
        states
    };
    assert!(snapshot()["preferred_offline"][1].disabled);
    let spec = &models::MODEL_SPECS[0];
    let dir = root.join(spec.slug);
    for name in spec.required_files {
        let path = dir.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, b"fixture").unwrap();
    }
    assert!(snapshot()["preferred_offline"][1].disabled);
    std::fs::write(dir.join("installed.json"), b"{}").unwrap();
    assert!(!snapshot()["preferred_offline"][1].disabled);
    std::fs::remove_dir_all(root).unwrap();
}

fn run_ipc_loop(
    shared: Arc<RwLock<SharedHostState>>,
    event_tx: Sender<HostEvent>,
    cmd_rx: Receiver<IpcCommand>,
) -> io::Result<()> {
    let mut client = Client::from_host_args("snap-translate")?;

    let dirs = storage_paths::init_from_snapshot(
        client.snapshot.data_dir.clone(),
        client.snapshot.download_dir.clone(),
        client.snapshot.cache_dir.clone(),
        client.snapshot.models_dir.clone(),
    )?;

    let initial_cfg = SnapTranslateConfig::from_config_map(client.snapshot.config.values.clone())
        .unwrap_or_default();
    let initial_rev = client.snapshot.config.revision;
    let active_offline = models::load_active_model(&dirs);
    let rapid_ocr_enabled = models::load_rapid_ocr_enabled(&dirs);

    if let Ok(mut guard) = shared.write() {
        guard.config = initial_cfg;
        guard.config_revision = initial_rev;
        guard.active_offline = active_offline;
        guard.rapid_ocr_enabled = rapid_ocr_enabled;
        guard.dirs = Some(dirs.clone());
    }

    let ready_id = client.ready()?;
    client.receive(Duration::from_secs(3))?.result(ready_id)?;

    let mut model_status = (None, None);
    let mut pending_ai: HashMap<u64, String> = HashMap::new();

    loop {
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                IpcCommand::Options(downloading, failed) => {
                    model_status = (downloading, failed);
                    client.notify("settings.options", options(&dirs, model_status))?;
                }
                IpcCommand::StandaloneClosed => {
                    let _ = client.notify(PANEL_STANDALONE_CLOSED, json!({}));
                }
                IpcCommand::RenderNativePanel(view) => {
                    if let Ok(val) = serde_json::to_value(&view) {
                        let _ = client.notify(PANEL_RENDER, val);
                    }
                }
                IpcCommand::CancelAiStreams => {
                    pending_ai.clear();
                }
                IpcCommand::StartAiStream {
                    target_tag,
                    kind,
                    source_text,
                    src_is_zh,
                    context_text,
                } => {
                    let req = ai::build_ai_request(
                        kind,
                        &source_text,
                        src_is_zh,
                        context_text.as_deref(),
                    );
                    match client.ai_stream(&req) {
                        Ok(req_id) => {
                            pending_ai.insert(req_id, target_tag);
                        }
                        Err(e) => {
                            let _ = event_tx.send(HostEvent::AiError {
                                target_tag,
                                unauthorized: false,
                                message: format!("发起 AI 请求失败: {e}"),
                            });
                        }
                    }
                }
            }
        }

        let frame = match client.receive(Duration::from_millis(50)) {
            Ok(f) => f,
            Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                continue;
            }
            Err(e) => return Err(e),
        };

        match frame {
            Message::Call(msg) => match msg.method.as_str() {
                "settings.query" => client.notify("settings.options", options(&dirs, model_status))?,
                "settings.action" if msg.params["key"] == "preferred_offline" => {
                    if let Some(act @ (NativePanelAction::DownloadModel(_) | NativePanelAction::CancelDownload)) =
                        native_view::parse_panel_event(&msg.params)
                    {
                        let _ = event_tx.send(HostEvent::NativePanelEvent(act));
                    }
                }
                rpc::PING => {
                    if let Some(id) = msg.id {
                        client.reply(id, Value::Null)?;
                    }
                }
                rpc::SHUTDOWN => {
                    if let Some(id) = msg.id {
                        let _ = client.reply(id, Value::Null);
                    }
                    let _ = event_tx.send(HostEvent::Shutdown);
                    break;
                }
                rpc::CONFIG_APPLY => {
                    let rev = msg.params.get("revision").and_then(|v| v.as_u64()).unwrap_or(0);
                    let values = msg
                        .params
                        .get("values")
                        .and_then(|v| v.as_object())
                        .cloned()
                        .unwrap_or_default();

                    match SnapTranslateConfig::from_config_map(values) {
                        Ok(cfg) => {
                            let mut applied = false;
                            if let Ok(mut guard) = shared.write() {
                                if rev >= guard.config_revision {
                                    guard.config_revision = rev;
                                    guard.config = cfg.clone();
                                    applied = true;
                                }
                            }
                            if let Some(id) = msg.id {
                                client.reply(id, Value::Null)?;
                            }
                            if applied {
                                let _ = event_tx.send(HostEvent::ConfigUpdated(cfg));
                            }
                        }
                        Err(e) => {
                            if let Some(id) = msg.id {
                                client.reject(id, -32602, &e.to_string())?;
                            }
                        }
                    }
                }
                rpc::PANEL_OPEN_STANDALONE => {
                    let _ = event_tx.send(HostEvent::OpenStandalone);
                }
                PANEL_MOUNT => {
                    let active = msg
                        .params
                        .get("active")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false);
                    let _ = event_tx.send(HostEvent::NativePanelMount(active));
                }
                PANEL_EVENT => {
                    if let Some(act) = native_view::parse_panel_event(&msg.params) {
                        let _ = event_tx.send(HostEvent::NativePanelEvent(act));
                    }
                }
                METHOD_HOTKEY_TRIGGERED => {
                    if let Ok(hk) = serde_json::from_value::<HotkeyTriggeredParams>(msg.params) {
                        match hk.id.as_str() {
                            "snap" => {
                                let _ = event_tx.send(HostEvent::HotkeySnap);
                            }
                            "quick_translate" => {
                                let _ = event_tx.send(HostEvent::HotkeyQuickTranslate);
                            }
                            _ => {}
                        }
                    }
                }
                METHOD_THEME_SURFACE_V1 => {
                    let _ = lumi_sdk::surface::CURRENT.accept(msg.params.clone());
                    if let Some(style) = parse_surface_params(&msg.params) {
                        if let Ok(mut guard) = shared.write() {
                            guard.surface = style;
                        }
                        let _ = event_tx.send(HostEvent::SurfaceUpdated(style));
                    }
                }
                rpc::THEME_CHANGED => {
                    if let Some(light) = msg.params.get("light").and_then(|v| v.as_bool()) {
                        let mut style = SurfaceStyle::default();
                        if let Ok(mut guard) = shared.write() {
                            guard.surface.dark = !light;
                            style = guard.surface;
                        }
                        let _ = event_tx.send(HostEvent::SurfaceUpdated(style));
                    }
                }
                AI_DELTA => {
                    if let Ok(delta) = serde_json::from_value::<AiDelta>(msg.params) {
                        if let Some(tag) = pending_ai.get(&delta.request_id).cloned() {
                            let _ = event_tx.send(HostEvent::AiDelta {
                                target_tag: tag,
                                text: delta.text,
                            });
                        }
                    }
                }
                _ => {
                    if let Some(id) = msg.id {
                        let _ = client.reject(id, -32601, "method not found");
                    }
                }
            },
            other => {
                if let Ok(val) = serde_json::to_value(&other) {
                    if let Some(id) = val.get("id").and_then(|v| v.as_u64()) {
                        if let Some(tag) = pending_ai.remove(&id) {
                            if let Some(err) = val.get("error") {
                                let code = err
                                    .get("code")
                                    .and_then(|v| v.as_i64())
                                    .unwrap_or(-32020);
                                let message = err
                                    .get("message")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("unknown error");
                                let (unauth, text) = ai::classify_ai_error(code, message);
                                let _ = event_tx.send(HostEvent::AiError {
                                    target_tag: tag,
                                    unauthorized: unauth,
                                    message: text,
                                });
                            } else if let Some(result) = val.get("result") {
                                match serde_json::from_value::<AiChatResponse>(result.clone()) {
                                    Ok(parsed) => {
                                        let _ = event_tx.send(HostEvent::AiFinished {
                                            target_tag: tag,
                                            full_text: parsed.text,
                                        });
                                    }
                                    Err(e) => {
                                        let _ = event_tx.send(HostEvent::AiError {
                                            target_tag: tag,
                                            unauthorized: false,
                                            message: format!("AI 响应解析失败: {e}"),
                                        });
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    Ok(())
}
