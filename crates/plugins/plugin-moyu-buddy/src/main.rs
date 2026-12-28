#![cfg_attr(not(test), windows_subsystem = "windows")]

mod actions;
mod body;
mod camera;
mod config;
mod detector;
mod embed;
mod hotkeys;
mod identity;
mod priority;
mod profiles;
mod sface;
mod state_machine;
mod tracking;

use std::{
    cell::RefCell,
    collections::BTreeMap,
    io,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use lumi_sdk::{
    Client, PluginConfig,
    data_plugin::preview,
    rpc::{self, Message},
    slots::{
        ACTION_INVOKE, AmbientReaction, SLOT_REMOVE, SLOT_UPSERT, SlotAction, SlotAddress,
        SlotContent, SlotUpdate,
    },
};
use serde_json::Value;
use slint::{
    CloseRequestResponse, Color, ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer,
    SharedString, Timer, TimerMode, VecModel, Weak,
};

use crate::{
    actions::BossActionExecutor,
    camera::CameraCapture,
    config::{MoyuConfig, NormalizedRoi},
    detector::{CascadeDetector, FrameAnalysis},
    hotkeys::{GlobalHotkeyGuard, HotkeyCommand},
    identity::{ArchiveSnapshot, LiveFaceTag},
    profiles::Risk,
    state_machine::{GuardEvent, GuardState, MoyuStateMachine, reaction_cn_label},
};

slint::include_modules!();

const PREVIEW_WINDOW_TITLE: &str = "摸鱼搭子";
const MOTION_THRESHOLD: f32 = 0.012;
const FORCE_L2_INTERVAL: Duration = Duration::from_millis(1500);

thread_local! {
    static TOAST_TIMER: Timer = Timer::default();
    static EMBED_CTRL: RefCell<lumi_sdk::panel::EmbedController> = RefCell::new(lumi_sdk::panel::EmbedController::default());
}

#[derive(serde::Deserialize)]
struct ThemeChangedPayload {
    #[serde(default)]
    light: bool,
}

type UiHandles = Arc<Mutex<Option<(Weak<MoyuPreviewWindow>, Weak<LivePreviewWindow>)>>>;

enum UiLaunch {
    Embed(rpc::PanelEmbed),
    OpenStandalone,
    OpenPanel,
    ToggleLivePreview,
    Shutdown,
}

enum WorkerCommand {
    UpdateConfig(MoyuConfig),
    SetRoi(NormalizedRoi),
    TogglePause,
    ManualTrigger,
    RestoreScene,
    Identity(String, i32),
    Shutdown,
}

#[derive(Clone, Debug)]
struct SlotPushPayload {
    panel_title: String,
    panel_detail: String,
    mood_detail: String,
    reaction: AmbientReaction,
    notice: Option<(String, String)>,
}

fn main() -> io::Result<()> {
    let standalone = std::env::args().any(|arg| arg == "--standalone");

    if standalone {
        run_plugin(None, None, MoyuConfig::default(), true)
    } else {
        let mut client = Client::from_host_args("moyu-buddy")?;
        let data_dir = client.snapshot.data_dir.clone();
        if let Some(dir) = data_dir.clone() {
            lumi_sdk::storage::initialize(dir)?;
        }
        let initial_config =
            MoyuConfig::from_plugin_config(&client.snapshot.config).unwrap_or_default();
        let ready_id = client.ready()?;
        client.receive(Duration::from_secs(3))?.result(ready_id)?;
        run_plugin(Some(client), data_dir, initial_config, false)
    }
}

fn run_plugin(
    client: Option<Client>,
    data_dir: Option<PathBuf>,
    initial_config: MoyuConfig,
    standalone: bool,
) -> io::Result<()> {
    let initial_roi = NormalizedRoi::load(data_dir.as_deref());
    let ui_handles: UiHandles = Arc::new(Mutex::new(None));
    let latest_dark = Arc::new(Mutex::new(None::<bool>));

    let preview_visible = Arc::new(AtomicBool::new(standalone));
    let live_preview_visible = Arc::new(AtomicBool::new(false));
    let standalone_closed = Arc::new(AtomicBool::new(false));
    let shutdown_flag = Arc::new(AtomicBool::new(false));
    let (cmd_tx, cmd_rx) = mpsc::channel::<WorkerCommand>();
    let (slot_tx, slot_rx) = mpsc::channel::<SlotPushPayload>();
    let (launch_tx, launch_rx) = mpsc::channel::<UiLaunch>();

    let show_toast = {
        let ui_handles = Arc::clone(&ui_handles);
        move |msg: String| {
            let Some((ui_weak, _)) = ui_handles.lock().unwrap().clone() else {
                return;
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = ui_weak.upgrade() {
                    win.set_toast_text(SharedString::from(msg));
                    win.set_toast_visible(true);
                    let w2 = win.as_weak();
                    TOAST_TIMER.with(|timer| {
                        timer.stop();
                        timer.start(
                            TimerMode::SingleShot,
                            Duration::from_millis(2400),
                            move || {
                                if let Some(w) = w2.upgrade() {
                                    w.set_toast_visible(false);
                                }
                            },
                        );
                    });
                }
            });
        }
    };

    // 启动后台望风工作线程（采集 + ONNX + 状态机 + 全局热键 + Win32 执行器）
    let worker_handle = {
        let handles = Arc::clone(&ui_handles);
        let vis = Arc::clone(&preview_visible);
        let live_vis = Arc::clone(&live_preview_visible);
        let stop = Arc::clone(&shutdown_flag);
        let toast = show_toast.clone();
        let worker_data_dir = data_dir.clone();
        let use_local_hotkeys = client.is_none();
        thread::Builder::new()
            .name("moyu-buddy-worker".into())
            .spawn(move || {
                run_guard_worker(
                    worker_data_dir,
                    initial_config,
                    initial_roi,
                    cmd_rx,
                    slot_tx,
                    handles,
                    vis,
                    live_vis,
                    stop,
                    use_local_hotkeys,
                    toast,
                );
            })?
    };

    // 若由 Lumi 宿主托管，启动 RPC 监听与槽位同步线程（在创建 Slint 窗口前启动）
    let rpc_handle = if let Some(client) = client {
        let tx = cmd_tx.clone();
        let vis = Arc::clone(&preview_visible);
        let live_vis = Arc::clone(&live_preview_visible);
        let stop = Arc::clone(&shutdown_flag);
        let handles = Arc::clone(&ui_handles);
        let dark = Arc::clone(&latest_dark);
        let ltx = launch_tx.clone();
        let closed_flag = Arc::clone(&standalone_closed);
        Some(
            thread::Builder::new()
                .name("moyu-buddy-rpc".into())
                .spawn(move || {
                    run_rpc_loop(
                        client,
                        slot_rx,
                        tx,
                        handles,
                        dark,
                        ltx,
                        (vis, live_vis, closed_flag),
                        stop,
                    );
                })?,
        )
    } else {
        drop(slot_rx);
        None
    };

    // 非独立调试模式下：收到显式打开/嵌入指令前保持纯 Headless，绝不创建 Slint 窗口。
    let first_launch = if standalone {
        None
    } else {
        match launch_rx.recv() {
            Ok(UiLaunch::Shutdown) | Err(_) => {
                shutdown_flag.store(true, Ordering::Release);
                let _ = cmd_tx.send(WorkerCommand::Shutdown);
                let _ = worker_handle.join();
                if let Some(handle) = rpc_handle {
                    let _ = handle.join();
                }
                return Ok(());
            }
            Ok(cmd) => Some(cmd),
        }
    };

    let ui = MoyuPreviewWindow::new()
        .map_err(|e| io::Error::other(format!("创建摸鱼搭子预览窗失败: {e}")))?;
    let live_ui = LivePreviewWindow::new()
        .map_err(|e| io::Error::other(format!("创建摸鱼搭子实时预览窗失败: {e}")))?;
    if let Some(dark) = *latest_dark.lock().unwrap() {
        ui.set_dark_mode(dark);
        live_ui.set_dark_mode(dark);
    }

    // 关闭预览窗仅隐藏（独立运行模式除外），通知宿主启动 15 秒闲置回收倒计时
    {
        let vis = Arc::clone(&preview_visible);
        let closed_flag = Arc::clone(&standalone_closed);
        let ui_weak = ui.as_weak();
        ui.window().on_close_requested(move || {
            if standalone {
                CloseRequestResponse::HideWindow
            } else {
                vis.store(false, Ordering::Release);
                if let Some(win) = ui_weak.upgrade() {
                    let was_standalone = !win.get_embedded();
                    TOAST_TIMER.with(|timer| timer.stop());
                    win.set_toast_visible(false);
                    win.invoke_close_archive();
                    win.set_person_image(Image::default());
                    win.set_preview_frame(Image::default());
                    win.set_has_frame(false);
                    let _ = win.hide();
                    if was_standalone {
                        closed_flag.store(true, Ordering::Release);
                    }
                }
                CloseRequestResponse::HideWindow
            }
        });
    }

    {
        let tx = cmd_tx.clone();
        ui.on_identity_action(move |action, id| {
            let _ = tx.send(WorkerCommand::Identity(action.to_string(), id));
        });
    }
    // 绑定预览窗按钮回调
    {
        let tx = cmd_tx.clone();
        let data_dir = data_dir.clone();
        let toast = show_toast.clone();
        ui.on_roi_selected(move |x1, y1, x2, y2| {
            let roi = NormalizedRoi { x1, y1, x2, y2 }.clamped();
            let _ = roi.save(data_dir.as_deref());
            let _ = tx.send(WorkerCommand::SetRoi(roi));
            toast("警戒区已保存并生效".into());
        });
    }
    {
        let tx = cmd_tx.clone();
        let data_dir = data_dir.clone();
        let toast = show_toast.clone();
        ui.on_reset_roi(move || {
            let roi = NormalizedRoi::default();
            let _ = roi.save(data_dir.as_deref());
            let _ = tx.send(WorkerCommand::SetRoi(roi));
            toast("已重置为全屏警戒".into());
        });
    }
    {
        let tx = cmd_tx.clone();
        ui.on_toggle_pause(move || {
            let _ = tx.send(WorkerCommand::TogglePause);
        });
    }
    {
        let tx = cmd_tx.clone();
        ui.on_test_boss(move || {
            let _ = tx.send(WorkerCommand::ManualTrigger);
        });
    }
    {
        let tx = cmd_tx.clone();
        ui.on_restore_scene(move || {
            let _ = tx.send(WorkerCommand::RestoreScene);
        });
    }
    {
        let vis = Arc::clone(&preview_visible);
        let closed_flag = Arc::clone(&standalone_closed);
        let ui_weak = ui.as_weak();
        ui.on_hide_preview(move || {
            vis.store(false, Ordering::Release);
            if let Some(win) = ui_weak.upgrade() {
                let was_standalone = !win.get_embedded();
                TOAST_TIMER.with(|timer| timer.stop());
                win.set_toast_visible(false);
                win.invoke_close_archive();
                win.set_person_image(Image::default());
                win.set_preview_frame(Image::default());
                win.set_has_frame(false);
                win.set_hud_title(SharedString::default());
                win.set_hud_detail(SharedString::default());
                win.set_face_overlays(ModelRc::new(VecModel::from(Vec::<FaceOverlay>::new())));
                let _ = win.hide();
                if was_standalone {
                    closed_flag.store(true, Ordering::Release);
                }
            }
        });
    }

    // 独立实时预览窗口关闭时仅隐藏并清空帧缓存
    {
        let live_vis = Arc::clone(&live_preview_visible);
        let live_weak = live_ui.as_weak();
        let main_weak = ui.as_weak();
        live_ui.window().on_close_requested(move || {
            live_vis.store(false, Ordering::Release);
            if let Some(win) = live_weak.upgrade() {
                win.set_preview_frame(Image::default());
                win.set_has_frame(false);
                win.set_hud_title(SharedString::default());
                win.set_hud_detail(SharedString::default());
                win.set_face_overlays(ModelRc::new(VecModel::from(Vec::<FaceOverlay>::new())));
                let _ = win.hide();
            }
            if let Some(main) = main_weak.upgrade() {
                main.set_live_preview_open(false);
            }
            CloseRequestResponse::HideWindow
        });
    }
    {
        let live_weak = live_ui.as_weak();
        live_ui.on_toggle_pin(move |pinned| {
            if let Some(win) = live_weak.upgrade() {
                embed::set_always_on_top(&win, pinned);
            }
        });
    }
    {
        let tx = cmd_tx.clone();
        live_ui.on_toggle_pause(move || {
            let _ = tx.send(WorkerCommand::TogglePause);
        });
    }
    {
        let tx = cmd_tx.clone();
        live_ui.on_restore_scene(move || {
            let _ = tx.send(WorkerCommand::RestoreScene);
        });
    }
    {
        let live_vis = Arc::clone(&live_preview_visible);
        let live_weak = live_ui.as_weak();
        let main_weak = ui.as_weak();
        ui.on_toggle_live_preview(move || {
            let next = !live_vis.load(Ordering::Acquire);
            live_vis.store(next, Ordering::Release);
            if let Some(main) = main_weak.upgrade() {
                main.set_live_preview_open(next);
            }
            if let Some(win) = live_weak.upgrade() {
                if next {
                    lumi_sdk::apply_panel_surface!(win, false);
                    let _ = win.show();
                    embed::set_always_on_top(&win, win.get_pinned());
                } else {
                    win.set_preview_frame(Image::default());
                    win.set_has_frame(false);
                    let _ = win.hide();
                }
            }
        });
    }

    *ui_handles.lock().unwrap() = Some((ui.as_weak(), live_ui.as_weak()));
    lumi_sdk::apply_panel_surface!(live_ui, false);
    let _ = cmd_tx.send(WorkerCommand::Identity("refresh".into(), 0));

    if standalone {
        ui.show()
            .map_err(|e| io::Error::other(format!("显示预览窗失败: {e}")))?;
    } else if let Some(cmd) = first_launch {
        match cmd {
            UiLaunch::Embed(req) => {
                if lumi_sdk::surface::CURRENT.get(false).is_none() {
                    live_ui.set_dark_mode(req.dark_mode);
                    live_ui.set_accent_index(req.accent_index.clamp(0, 3));
                }
                ui.set_dark_mode(req.dark_mode);
                ui.set_accent_index(req.accent_index.clamp(0, 3));
                if req.visible && req.parent_hwnd != 0 {
                    preview_visible.store(true, Ordering::Release);
                    ui.set_panel_x(req.x);
                    ui.set_panel_y(req.y);
                    ui.set_embedded(true);
                    lumi_sdk::apply_panel_surface!(ui, true);
                    let vis = Arc::clone(&preview_visible);
                    EMBED_CTRL.with(|c| {
                        c.borrow().attach(&ui, req, move |win| {
                            win.set_embedded(false);
                            vis.store(false, Ordering::Release);
                        });
                    });
                }
            }
            UiLaunch::OpenStandalone | UiLaunch::OpenPanel => {
                preview_visible.store(true, Ordering::Release);
                ui.set_embedded(false);
                lumi_sdk::apply_panel_surface!(ui, false);
                let _ = ui.show();
            }
            UiLaunch::ToggleLivePreview => {
                live_preview_visible.store(true, Ordering::Release);
                ui.set_live_preview_open(true);
                lumi_sdk::apply_panel_surface!(live_ui, false);
                let _ = live_ui.show();
                embed::set_always_on_top(&live_ui, live_ui.get_pinned());
            }
            UiLaunch::Shutdown => {}
        }
    }

    // 运行 Slint 主事件循环
    let _ = slint::run_event_loop_until_quit();

    shutdown_flag.store(true, Ordering::Release);
    let _ = cmd_tx.send(WorkerCommand::Shutdown);
    let _ = worker_handle.join();
    if let Some(handle) = rpc_handle {
        let _ = handle.join();
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_rpc_loop(
    mut client: Client,
    slot_rx: Receiver<SlotPushPayload>,
    cmd_tx: Sender<WorkerCommand>,
    ui_handles: UiHandles,
    latest_dark: Arc<Mutex<Option<bool>>>,
    launch_tx: Sender<UiLaunch>,
    (preview_visible, live_preview_visible, standalone_closed): (
        Arc<AtomicBool>,
        Arc<AtomicBool>,
        Arc<AtomicBool>,
    ),
    shutdown_flag: Arc<AtomicBool>,
) {
    let mut revision = client.snapshot.config.revision;
    let mut previous_slots: BTreeMap<SlotAddress, SlotUpdate> = BTreeMap::new();
    let mut last_notice_at: Option<Instant> = None;

    while !shutdown_flag.load(Ordering::Acquire) {
        // 消费工作线程最新状态并同步至 Lumi 灵动岛与面板
        let mut latest_payload: Option<SlotPushPayload> = None;
        while let Ok(payload) = slot_rx.try_recv() {
            latest_payload = Some(payload);
        }
        if let Some(payload) = latest_payload {
            let mut next_slots: BTreeMap<SlotAddress, SlotUpdate> = BTreeMap::new();

            let mood_addr = SlotAddress {
                slot_id: "mood".into(),
                item_id: "moyu".into(),
            };
            next_slots.insert(
                mood_addr.clone(),
                SlotUpdate {
                    address: mood_addr,
                    content: SlotContent::Status {
                        title: "摸鱼搭子".into(),
                        detail: preview(&payload.mood_detail, 48),
                    },
                    reaction: Some(payload.reaction),
                },
            );

            let panel_addr = SlotAddress {
                slot_id: "panel".into(),
                item_id: "status".into(),
            };
            next_slots.insert(
                panel_addr.clone(),
                SlotUpdate {
                    address: panel_addr,
                    content: SlotContent::Status {
                        title: preview(&payload.panel_title, 40),
                        detail: preview(&payload.panel_detail, 72),
                    },
                    reaction: None,
                },
            );

            if let Some((title, detail)) = payload.notice {
                let can_notify =
                    last_notice_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(6));
                if can_notify {
                    last_notice_at = Some(Instant::now());
                    let alert_addr = SlotAddress {
                        slot_id: "alert".into(),
                        item_id: "event".into(),
                    };
                    next_slots.insert(
                        alert_addr.clone(),
                        SlotUpdate {
                            address: alert_addr,
                            content: SlotContent::Notice {
                                title: preview(&title, 36),
                                detail: preview(&detail, 64),
                            },
                            reaction: None,
                        },
                    );
                }
            }

            if push_slot_diff(&mut client, &mut previous_slots, next_slots).is_err() {
                break;
            }
        }

        if standalone_closed.swap(false, Ordering::AcqRel) {
            let _ = client.notify(rpc::PANEL_STANDALONE_CLOSED, serde_json::json!({}));
        }

        let frame = match client.receive(Duration::from_millis(60)) {
            Err(err) if err.kind() == io::ErrorKind::TimedOut => continue,
            Ok(msg) => msg,
            Err(_) => {
                let _ = launch_tx.send(UiLaunch::Shutdown);
                if ui_handles.lock().unwrap().is_some() {
                    let _ = slint::quit_event_loop();
                }
                break;
            }
        };

        let Message::Call(call) = frame else { continue };
        let req_id = call.id;

        let result: io::Result<()> = match call.method.as_str() {
            rpc::PING => Ok(()),
            rpc::SHUTDOWN => {
                if let Some(id) = req_id {
                    let _ = client.reply(id, Value::Null);
                }
                let _ = launch_tx.send(UiLaunch::Shutdown);
                if let Some((ui_w, live_w)) = ui_handles.lock().unwrap().clone() {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(live) = live_w.upgrade() {
                            let _ = live.hide();
                        }
                        if let Some(win) = ui_w.upgrade() {
                            EMBED_CTRL.with(|c| c.borrow().detach(&win));
                        }
                        let _ = slint::quit_event_loop();
                    });
                }
                shutdown_flag.store(true, Ordering::Release);
                let _ = cmd_tx.send(WorkerCommand::Shutdown);
                return;
            }
            rpc::PANEL_EMBED => {
                if let Ok(req) = serde_json::from_value::<rpc::PanelEmbed>(call.params) {
                    if let Some((ui_w, live_w)) = ui_handles.lock().unwrap().clone() {
                        let vis = Arc::clone(&preview_visible);
                        let _ = slint::invoke_from_event_loop(move || {
                            if lumi_sdk::surface::CURRENT.get(false).is_none()
                                && let Some(live) = live_w.upgrade()
                            {
                                live.set_dark_mode(req.dark_mode);
                                live.set_accent_index(req.accent_index.clamp(0, 3));
                            }
                            if let Some(win) = ui_w.upgrade() {
                                if req.visible && req.parent_hwnd != 0 {
                                    win.set_dark_mode(req.dark_mode);
                                    win.set_accent_index(req.accent_index.clamp(0, 3));
                                    vis.store(true, Ordering::Release);
                                    win.set_panel_x(req.x);
                                    win.set_panel_y(req.y);
                                    win.set_embedded(true);
                                    lumi_sdk::apply_panel_surface!(win, true);
                                    EMBED_CTRL.with(|c| {
                                        c.borrow().attach(&win, req, move |win| {
                                            win.set_embedded(false);
                                            vis.store(false, Ordering::Release);
                                        });
                                    });
                                } else {
                                    vis.store(false, Ordering::Release);
                                    TOAST_TIMER.with(|timer| timer.stop());
                                    win.set_toast_visible(false);
                                    win.invoke_close_archive();
                                    win.set_person_image(Image::default());
                                    win.set_preview_frame(Image::default());
                                    win.set_has_frame(false);
                                    win.set_embedded(false);
                                    EMBED_CTRL.with(|c| c.borrow().detach(&win));
                                }
                            }
                        });
                    } else if req.visible && req.parent_hwnd != 0 {
                        let _ = launch_tx.send(UiLaunch::Embed(req));
                    }
                }
                Ok(())
            }
            rpc::PANEL_OPEN_STANDALONE => {
                if let Some((ui_weak, _)) = ui_handles.lock().unwrap().clone() {
                    preview_visible.store(true, Ordering::Release);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = ui_weak.upgrade() {
                            EMBED_CTRL.with(|c| c.borrow().detach(&win));
                            win.set_embedded(false);
                            lumi_sdk::apply_panel_surface!(win, false);
                            let _ = win.show();
                        }
                    });
                } else {
                    let _ = launch_tx.send(UiLaunch::OpenStandalone);
                }
                Ok(())
            }
            lumi_sdk::surface::CHANGED => {
                let changes = lumi_sdk::surface::CURRENT.accept(call.params);
                if (changes.embedded || changes.standalone)
                    && let Some((panel, live)) = ui_handles.lock().unwrap().clone()
                {
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(win) = panel.upgrade().filter(|w| changes.affects(w.get_embedded())) {
                            lumi_sdk::apply_panel_surface!(win, win.get_embedded());
                        }
                        if let Some(win) = live.upgrade().filter(|_| changes.standalone) {
                            lumi_sdk::apply_panel_surface!(win, false);
                        }
                    });
                }
                Ok(())
            }
            rpc::THEME_CHANGED => {
                if let Ok(theme) = serde_json::from_value::<ThemeChangedPayload>(call.params) {
                    *latest_dark.lock().unwrap() = Some(!theme.light);
                    if let Some((ui_w, live_w)) = ui_handles.lock().unwrap().clone() {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(live) = live_w.upgrade() {
                                live.set_dark_mode(!theme.light);
                            }
                            if let Some(win) = ui_w.upgrade() {
                                win.set_dark_mode(!theme.light);
                            }
                        });
                    }
                }
                Ok(())
            }
            rpc::CONFIG_APPLY => serde_json::from_value::<PluginConfig>(call.params)
                .map_err(io::Error::from)
                .and_then(|payload| {
                    if payload.revision > revision {
                        let cfg = MoyuConfig::from_plugin_config(&payload)?;
                        revision = payload.revision;
                        let _ = cmd_tx.send(WorkerCommand::UpdateConfig(cfg));
                    }
                    Ok(())
                }),
            rpc::HOTKEY_TRIGGERED => {
                if let Ok(hk) = serde_json::from_value::<rpc::HotkeyTriggered>(call.params) {
                    match hk.id.as_str() {
                        "boss" => { let _ = cmd_tx.send(WorkerCommand::ManualTrigger); }
                        "restore" => { let _ = cmd_tx.send(WorkerCommand::RestoreScene); }
                        "pause" => { let _ = cmd_tx.send(WorkerCommand::TogglePause); }
                        _ => {}
                    }
                }
                Ok(())
            }
            ACTION_INVOKE => serde_json::from_value::<SlotAction>(call.params)
                .map_err(io::Error::from)
                .map(|action| match action.action.as_str() {
                    "open_panel" | "open_preview" => {
                        if let Some((ui_weak, _)) = ui_handles.lock().unwrap().clone() {
                            preview_visible.store(true, Ordering::Release);
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = ui_weak.upgrade() {
                                    let brought_host = EMBED_CTRL.with(|c| c.borrow().bring_host_to_front());
                                    if !brought_host {
                                        win.set_embedded(false);
                                        EMBED_CTRL.with(|c| c.borrow().detach(&win));
                                        lumi_sdk::apply_panel_surface!(win, false);
                                        let _ = win.show();
                                    }
                                }
                            });
                        } else {
                            let _ = launch_tx.send(UiLaunch::OpenPanel);
                        }
                    }
                    "toggle_live_preview" => {
                        if let Some((main_w, live_w)) = ui_handles.lock().unwrap().clone() {
                            let next = !live_preview_visible.load(Ordering::Acquire);
                            live_preview_visible.store(next, Ordering::Release);
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(main) = main_w.upgrade() {
                                    main.set_live_preview_open(next);
                                }
                                if let Some(win) = live_w.upgrade() {
                                    if next {
                                        lumi_sdk::apply_panel_surface!(win, false);
                                        let _ = win.show();
                                        embed::set_always_on_top(&win, win.get_pinned());
                                    } else {
                                        win.set_preview_frame(Image::default());
                                        win.set_has_frame(false);
                                        let _ = win.hide();
                                    }
                                }
                            });
                        } else {
                            let _ = launch_tx.send(UiLaunch::ToggleLivePreview);
                        }
                    }
                    "toggle_pause" => {
                        let _ = cmd_tx.send(WorkerCommand::TogglePause);
                    }
                    "restore_scene" => {
                        let _ = cmd_tx.send(WorkerCommand::RestoreScene);
                    }
                    "test_boss" => {
                        let _ = cmd_tx.send(WorkerCommand::ManualTrigger);
                    }
                    _ => {}
                }),
            _ => Ok(()),
        };

        if let Some(id) = req_id {
            let reply_res = match result {
                Ok(()) => client.reply(id, Value::Null),
                Err(err) => client.reject(id, -32602, &err.to_string()),
            };
            if reply_res.is_err() {
                break;
            }
        }
    }

    shutdown_flag.store(true, Ordering::Release);
    let _ = cmd_tx.send(WorkerCommand::Shutdown);
    let _ = slint::quit_event_loop();
}

fn push_slot_diff(
    client: &mut Client,
    previous: &mut BTreeMap<SlotAddress, SlotUpdate>,
    next: BTreeMap<SlotAddress, SlotUpdate>,
) -> io::Result<()> {
    for addr in previous.keys().filter(|k| !next.contains_key(*k)) {
        client.notify(SLOT_REMOVE, serde_json::to_value(addr)?)?;
    }
    for (addr, item) in &next {
        if previous.get(addr) != Some(item) {
            client.notify(SLOT_UPSERT, serde_json::to_value(item)?)?;
        }
    }
    *previous = next;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn run_guard_worker(
    data_dir: Option<PathBuf>,
    mut cfg: MoyuConfig,
    mut roi: NormalizedRoi,
    cmd_rx: Receiver<WorkerCommand>,
    slot_tx: Sender<SlotPushPayload>,
    ui_handles: UiHandles,
    preview_visible: Arc<AtomicBool>,
    live_preview_visible: Arc<AtomicBool>,
    shutdown_flag: Arc<AtomicBool>,
    use_local_hotkeys: bool,
    show_toast: impl Fn(String) + Send + 'static,
) {
    let mut identity = identity::Identity::new(data_dir);
    let mut detector = CascadeDetector::new();
    let mut sm = MoyuStateMachine::new();
    let mut executor = BossActionExecutor::new(PREVIEW_WINDOW_TITLE);
    let mut camera = CameraCapture::new(cfg.camera_index, cfg.identity_enabled);
    // 托管模式下由 Lumi 宿主统一注册与派发快捷键；独立运行时保留本地监听兜底。
    let mut hotkeys: Option<GlobalHotkeyGuard> =
        (use_local_hotkeys && cfg.enable_global_hotkeys).then(GlobalHotkeyGuard::start);

    let mut moyu_running_cached = false;
    let mut last_moyu_check = Instant::now() - Duration::from_secs(5);
    let mut retry_at = Instant::now();
    let mut retry_delay = Duration::from_secs(2);
    let mut last_slot_sent = Instant::now() - Duration::from_secs(5);
    let mut last_reaction = AmbientReaction::Watching;
    let mut last_state = GuardState::Watching;
    let mut priority = priority::Priority::default();
    let mut yielding = None;
    let mut camera_busy = false;
    let mut unavailable = false;
    let mut last_summary = String::new();
    let ui_busy = Arc::new(Mutex::new(false));
    let identity_ready =
        |c: &MoyuConfig, backend: &str| c.identity_enabled && backend == "ONNX人脸";
    push_archive_snapshot(
        &ui_handles,
        identity.archive_snapshot(),
        identity_ready(&cfg, detector.backend_name),
        cfg.archive_enabled,
    );
    let mut last_archive_rev = identity.archive_rev();
    let mut last_diagnostic = String::new();

    while !shutdown_flag.load(Ordering::Acquire) {
        let loop_start = Instant::now();
        let mut pending_notice: Option<(String, String)> = None;

        // 1. 处理来自宿主/UI 的控制命令
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                WorkerCommand::Identity(action, id) => {
                    let result = identity.action(
                        &action,
                        id,
                        cfg.enabled && cfg.identity_enabled && sm.state != GuardState::Paused,
                    );
                    let msg = result.unwrap_or_else(|e| e);
                    if !msg.is_empty() {
                        show_toast(msg.into());
                    }
                    push_archive_snapshot(
                        &ui_handles,
                        identity.archive_snapshot(),
                        identity_ready(&cfg, detector.backend_name),
                        cfg.archive_enabled,
                    );
                    last_archive_rev = identity.archive_rev();
                    if action != "next" && action != "refresh" {
                        detector.reset_motion();
                        sm.interrupted();
                    }
                }
                WorkerCommand::UpdateConfig(next_cfg) => {
                    identity.suspend(!next_cfg.identity_enabled || !next_cfg.archive_enabled);
                    push_archive_snapshot(
                        &ui_handles,
                        identity.archive_snapshot(),
                        identity_ready(&next_cfg, detector.backend_name),
                        next_cfg.archive_enabled,
                    );
                    last_archive_rev = identity.archive_rev();
                    unavailable = false;
                    detector.reset_motion();
                    sm.interrupted();
                    if next_cfg.camera_index != cfg.camera_index
                        || next_cfg.identity_enabled != cfg.identity_enabled
                    {
                        camera.configure(next_cfg.camera_index, next_cfg.identity_enabled);
                    }
                    if use_local_hotkeys
                        && next_cfg.enable_global_hotkeys != cfg.enable_global_hotkeys
                    {
                        if next_cfg.enable_global_hotkeys {
                            hotkeys = Some(GlobalHotkeyGuard::start());
                        } else {
                            hotkeys = None;
                        }
                    }
                    cfg = next_cfg;
                    if !cfg.enabled {
                        camera.release();
                    }
                }
                WorkerCommand::SetRoi(next_roi) => {
                    roi = next_roi.clamped();
                    detector.reset_motion();
                    if roi.is_full_frame() && sm.state == GuardState::Paused {
                        let _ = sm.toggle_pause();
                        camera_busy = false;
                    }
                }
                WorkerCommand::TogglePause => {
                    let ev = sm.toggle_pause();
                    if matches!(ev, GuardEvent::Paused) {
                        camera.release();
                        camera_busy = false;
                        show_toast("已暂停望风并释放摄像头".into());
                    } else {
                        camera_busy = false;
                        show_toast("已恢复望风放哨".into());
                    }
                }
                WorkerCommand::ManualTrigger => {
                    let _ = sm.manual_trigger(loop_start, "手动老板键");
                    last_summary = execute_trigger(&mut executor, &cfg);
                    show_toast(format!("手动切屏：{last_summary}"));
                }
                WorkerCommand::RestoreScene => {
                    let _ = sm.restore(loop_start);
                    camera_busy = false;
                    last_summary = execute_restore(&mut executor, &cfg);
                    show_toast(last_summary.clone());
                }
                WorkerCommand::Shutdown => {
                    shutdown_flag.store(true, Ordering::Release);
                    break;
                }
            }
        }
        if shutdown_flag.load(Ordering::Acquire) {
            break;
        }

        // 2. 处理全局快捷键
        if let Some(hk) = hotkeys.as_ref() {
            for cmd in hk.try_poll() {
                match cmd {
                    HotkeyCommand::Boss => {
                        let _ = sm.manual_trigger(loop_start, "全局热键 Ctrl+Shift+B");
                        last_summary = execute_trigger(&mut executor, &cfg);
                        show_toast(format!("老板键已触发：{last_summary}"));
                    }
                    HotkeyCommand::Restore => {
                        let _ = sm.restore(loop_start);
                        camera_busy = false;
                        last_summary = execute_restore(&mut executor, &cfg);
                        show_toast(last_summary.clone());
                        pending_notice = Some(("摸鱼搭子 · 已恢复".into(), last_summary.clone()));
                    }
                    HotkeyCommand::TogglePause => {
                        let ev = sm.toggle_pause();
                        if matches!(ev, GuardEvent::Paused) {
                            camera.release();
                            camera_busy = false;
                            show_toast("已暂停放哨（释放摄像头）".into());
                        } else {
                            camera_busy = false;
                            show_toast("已恢复放哨".into());
                        }
                    }
                }
            }
        }

        if !preview_visible.load(Ordering::Acquire) {
            identity.cancel();
        }
        // 3. 禁用或暂停时释放摄像头、低频休眠（仅彻底关闭时清空待标记临时人物，暂停时保留以便在档案中心标记）
        if !cfg.enabled || sm.state == GuardState::Paused {
            if yielding.take().is_some() {
                unavailable = false;
            }
            identity.suspend(!cfg.enabled);
            if identity.archive_rev() != last_archive_rev {
                last_archive_rev = identity.archive_rev();
                push_archive_snapshot(
                    &ui_handles,
                    identity.archive_snapshot(),
                    identity_ready(&cfg, detector.backend_name),
                    cfg.archive_enabled,
                );
            }
            detector.reset_motion();
            sm.interrupted();
            if !unavailable {
                unavailable = true;
                show_unavailable(
                    &ui_handles,
                    sm.state == GuardState::Paused,
                    if cfg.enabled {
                        "已暂停"
                    } else {
                        "已关闭"
                    },
                );
            }
            if camera.is_open() {
                camera.release();
            }
            let reaction = sm.resolve_reaction(&cfg, false, false, false, loop_start);
            if reaction != last_reaction
                || sm.state != last_state
                || last_slot_sent.elapsed() >= Duration::from_secs(2)
            {
                let _ = slot_tx.send(build_slot_payload(
                    &cfg,
                    sm.state,
                    reaction,
                    0,
                    0,
                    false,
                    detector.backend_name,
                    &last_summary,
                    pending_notice,
                ));
                last_reaction = reaction;
                last_state = sm.state;
                last_slot_sent = loop_start;
            }
            thread::sleep(Duration::from_millis(120));
            continue;
        }

        // 4. 定期缓存摸鱼软件运行态（用于表情 Slacking 及“仅摸鱼时触发”）
        if last_moyu_check.elapsed() >= Duration::from_millis(400) {
            moyu_running_cached = executor.has_moyu_window_running(&cfg);
            last_moyu_check = loop_start;
        }

        // 5. 先检查系统与其他应用是否优先使用摄像头，避让期间不重试打开。
        let reason = priority.reason(loop_start);
        if reason != yielding || (reason.is_some() && !unavailable) {
            yielding = reason;
            if let Some(msg) = reason {
                camera.release();
                identity.suspend(false);
                detector.reset_motion();
                sm.interrupted();
                unavailable = true;
                show_unavailable(&ui_handles, false, msg);
            } else {
                camera_busy = false;
            }
        }
        let frame = if yielding.is_some() {
            camera_busy = true;
            None
        } else if camera_busy && loop_start < retry_at {
            None
        } else {
            match camera.read_frame() {
                Ok(None) => None,
                Ok(Some(f)) => {
                    retry_delay = Duration::from_secs(2);
                    unavailable = false;
                    camera_busy = false;
                    Some(f)
                }
                Err(_) => {
                    retry_at = Instant::now() + retry_delay;
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(30));
                    if !camera_busy || !unavailable {
                        show_unavailable(
                            &ui_handles,
                            false,
                            "共享摄像头不可用 · 稍后自动重试",
                        );
                    }
                    unavailable = true;
                    identity.reset();
                    detector.reset_motion();
                    sm.interrupted();
                    camera_busy = true;
                    None
                }
            }
        };

        let (mut raw_threat, mut analysis_opt) = (false, None);
        if let Some(mut captured) = frame {
            let analysis = detector.analyze(
                &captured.rgb,
                captured.width,
                captured.height,
                roi,
                cfg.score_threshold,
                MOTION_THRESHOLD,
                if sm.hit_streak > 0 || identity.burst(loop_start) {
                    Duration::ZERO
                } else if cfg.identity_enabled {
                    Duration::from_millis(200)
                } else {
                    FORCE_L2_INTERVAL
                },
                loop_start,
            );
            let enrolling_before = identity.enrolling();
            let decision =
                if cfg.identity_enabled && analysis.fresh && detector.backend_name == "ONNX人脸" {
                    identity.evaluate(&captured, &analysis, cfg.archive_enabled, loop_start)
                } else {
                    None
                };
            if enrolling_before && !identity.enrolling() && !identity.status.is_empty() {
                show_toast(identity.status.clone());
            }
            let identity_active = decision.is_some();
            let (threat, reason) =
                decision.unwrap_or_else(|| evaluate_threat(&cfg, roi, &analysis));
            raw_threat = (analysis.fresh && threat) || identity.warning || identity.ready;
            let effective_threat = threat && (!cfg.only_when_moyu_running || moyu_running_cached);

            // 仅本人独处才允许身份模式自动恢复，空画面和丢帧都不能证明安全。
            let ev = if (identity_active || enrolling_before)
                && sm.state == GuardState::Triggered
                && !identity.alone_confirmed()
            {
                sm.interrupted();
                GuardEvent::None
            } else if analysis.fresh {
                // 已确认高危人物或非身份模式沿用快触发；未知目标增加最短持续时间防抖。
                let urgent = !identity_active || identity.danger;
                if identity_active && let Some((hits, since)) = identity.evidence {
                    sm.limit_streak(hits, since);
                }
                sm.update_with_urgency(effective_threat, urgent, &reason, &cfg, loop_start)
            } else {
                if analysis.infer_ms > 0. {
                    identity.reset();
                    sm.interrupted();
                }
                GuardEvent::None
            };
            if cfg.dry_run
                && identity_active
                && analysis.fresh
                && (last_diagnostic != identity.status || matches!(ev, GuardEvent::Trigger { .. }))
            {
                // 仅演习模式输出变化原因，无图像、特征向量或人物编号。
                eprintln!(
                    "望风演习 {} · {} · 命中 {} · 触发 {}",
                    identity.status,
                    identity.diagnostic,
                    sm.hit_streak,
                    matches!(ev, GuardEvent::Trigger { .. })
                );
                last_diagnostic.clone_from(&identity.status);
            }
            match ev {
                GuardEvent::Trigger { .. } => {
                    last_summary = execute_trigger(&mut executor, &cfg);
                    show_toast(format!("来人切屏：{last_summary}"));
                    if cfg.dry_run {
                        pending_notice = Some((
                            "摸鱼搭子 · 演习命中".into(),
                            format!("检测到目标（{reason}）"),
                        ));
                    }
                }
                GuardEvent::Restored { .. } => {
                    last_summary = execute_restore(&mut executor, &cfg);
                    show_toast(last_summary.clone());
                }
                _ => {}
            }

            // 仅当主面板预览或独立实时预览窗打开时才绘制叠加框并推送 RGB 缓冲到 Slint
            let show_main = preview_visible.load(Ordering::Acquire);
            let show_live = live_preview_visible.load(Ordering::Acquire);
            if show_main || show_live {
                let can_push = ui_busy
                    .try_lock()
                    .map(|mut busy| {
                        if *busy {
                            false
                        } else {
                            *busy = true;
                            true
                        }
                    })
                    .unwrap_or(false);

                if can_push {
                    let enabled = cfg.identity_enabled && detector.backend_name == "ONNX人脸";
                    let archive_enabled = cfg.archive_enabled;
                    let mut live_tags = identity.live_tags(&analysis, enabled);
                    if enabled {
                        live_tags.extend(identity.body_tags(loop_start));
                    }
                    draw_boxes_rgb(
                        &mut captured.rgb,
                        captured.width,
                        captured.height,
                        roi,
                        &analysis,
                        &live_tags,
                        sm.state == GuardState::Triggered,
                    );
                    let reaction = sm.resolve_reaction(
                        &cfg,
                        raw_threat,
                        moyu_running_cached,
                        camera_busy,
                        loop_start,
                    );
                    let (face_key, face_desc) = reaction_cn_label(reaction);
                    let accent = reaction_accent(reaction);
                    let status_title = format!(
                        "{}{}",
                        sm.state.label(),
                        if cfg.dry_run { " [演习]" } else { "" }
                    );
                    let status_detail = format!(
                        "引擎：{} | 处置：{} | 人数：{}（警戒区：{}） | 耗时：{:.1}ms{}",
                        analysis.backend_name,
                        cfg.action_label(),
                        analysis.total_count(),
                        analysis.roi_count(),
                        analysis.infer_ms,
                        if cfg.only_when_moyu_running {
                            if moyu_running_cached {
                                " | 摸鱼软件运行中"
                            } else {
                                " | 未摸鱼（免打扰）"
                            }
                        } else {
                            ""
                        }
                    );
                    let live_detail = format!(
                        "{} · {}人（区:{}） · {:.0}ms",
                        analysis.backend_name,
                        analysis.total_count(),
                        analysis.roi_count(),
                        analysis.infer_ms,
                    );
                    let (mut info, id, label, photo) = identity.view();
                    if !cfg.identity_enabled {
                        info = "身份守护未开启 · 可在参数配置中启用".into();
                    }
                    if cfg.identity_enabled && detector.backend_name != "ONNX人脸" {
                        info = "人脸检测不可用，已降级为运动检测".into();
                    }
                    let hud_title = if enabled {
                        info.clone()
                    } else if analysis.roi_count() > 0 {
                        format!("警戒区检测到 {} 人", analysis.roi_count())
                    } else if analysis.total_count() > 0 {
                        format!("画面检测到 {} 人", analysis.total_count())
                    } else {
                        status_title.clone()
                    };
                    let hud_detail = if enabled && !identity.diagnostic.is_empty() {
                        identity.diagnostic.clone()
                    } else {
                        live_detail.clone()
                    };
                    let archive_update = if identity.archive_rev() != last_archive_rev {
                        last_archive_rev = identity.archive_rev();
                        Some(identity.archive_snapshot())
                    } else {
                        None
                    };
                    let is_paused = sm.state == GuardState::Paused;
                    let is_triggered = sm.state == GuardState::Triggered;
                    let Some((ui_weak, live_weak)) = ui_handles.lock().unwrap().clone() else {
                        if let Ok(mut busy) = ui_busy.lock() {
                            *busy = false;
                        }
                        continue;
                    };
                    let ui_busy_clone = Arc::clone(&ui_busy);

                    let _ = slint::invoke_from_event_loop(move || {
                        let buf = SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                            &captured.rgb,
                            captured.width,
                            captured.height,
                        );
                        let frame_img = Image::from_rgb8(buf);
                        let overlays: Vec<FaceOverlay> = live_tags
                            .into_iter()
                            .map(|t| FaceOverlay {
                                x: t.x1,
                                y: t.y1,
                                w: (t.x2 - t.x1).max(0.0),
                                h: (t.y2 - t.y1).max(0.0),
                                label: SharedString::from(t.label),
                                kind: t.kind,
                            })
                            .collect();
                        if show_main && let Some(win) = ui_weak.upgrade() {
                            win.set_identity_info(info.into());
                            win.set_identity_enabled(enabled);
                            win.set_archive_enabled(archive_enabled);
                            win.set_person_id(id);
                            win.set_person_text(label.into());
                            win.set_person_image(if photo.is_empty() {
                                Image::default()
                            } else {
                                Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                                    &photo, 112, 112,
                                ))
                            });
                            if let Some(snap) = archive_update {
                                apply_archive_snapshot(&win, snap);
                            }
                            win.set_preview_frame(frame_img.clone());
                            win.set_has_frame(true);
                            win.set_hud_title(SharedString::from(hud_title.as_str()));
                            win.set_hud_detail(SharedString::from(hud_detail.as_str()));
                            win.set_face_overlays(ModelRc::new(VecModel::from(overlays.clone())));
                            win.set_status_title(SharedString::from(status_title.as_str()));
                            win.set_status_detail(SharedString::from(status_detail));
                            win.set_face_key(SharedString::from(face_key));
                            win.set_face_desc(SharedString::from(face_desc));
                            win.set_face_accent(accent);
                            win.set_is_paused(is_paused);
                            win.set_is_triggered(is_triggered);
                        }
                        if show_live && let Some(live) = live_weak.upgrade() {
                            live.set_preview_frame(frame_img);
                            live.set_has_frame(true);
                            live.set_hud_title(SharedString::from(hud_title));
                            live.set_hud_detail(SharedString::from(hud_detail));
                            live.set_face_overlays(ModelRc::new(VecModel::from(overlays)));
                            live.set_status_title(SharedString::from(status_title));
                            live.set_status_detail(SharedString::from(live_detail));
                            live.set_face_accent(accent);
                            live.set_is_paused(is_paused);
                            live.set_is_triggered(is_triggered);
                        }
                        if let Ok(mut busy) = ui_busy_clone.lock() {
                            *busy = false;
                        }
                    });
                }
            }
            analysis_opt = Some(analysis);
        }

        // 6. 向 Lumi 宿主推送小表情与面板状态
        let reaction = sm.resolve_reaction(
            &cfg,
            raw_threat,
            moyu_running_cached,
            camera_busy,
            loop_start,
        );
        if reaction != last_reaction
            || sm.state != last_state
            || pending_notice.is_some()
            || last_slot_sent.elapsed() >= Duration::from_secs(2)
        {
            let (total, in_roi) = analysis_opt
                .as_ref()
                .map(|a| (a.total_count(), a.roi_count()))
                .unwrap_or((0, 0));
            let _ = slot_tx.send(build_slot_payload(
                &cfg,
                sm.state,
                reaction,
                total,
                in_roi,
                camera_busy,
                if identity.ready {
                    "有待标记人物"
                } else {
                    detector.backend_name
                },
                &last_summary,
                pending_notice,
            ));
            last_reaction = reaction;
            last_state = sm.state;
            last_slot_sent = loop_start;
        }

        // 7. 动态帧率节流：静止 5 FPS、预览 15 FPS、快速运动及核验期间最高 30 FPS
        let active = sm.hit_streak > 0
            || preview_visible.load(Ordering::Acquire)
            || live_preview_visible.load(Ordering::Acquire)
            || analysis_opt
                .as_ref()
                .is_some_and(|a| a.motion_ratio >= MOTION_THRESHOLD);
        let budget = if (analysis_opt.is_none() && !camera_busy)
            || identity.burst(loop_start)
            || sm.hit_streak > 0
        {
            Duration::from_millis(33)
        } else if active {
            Duration::from_millis(66)
        } else {
            Duration::from_millis(200)
        };
        if let Some(remain) = budget.checked_sub(loop_start.elapsed()) {
            thread::sleep(remain);
        }
    }

    // 退出前兜底：释放摄像头与全局热键，并还原所有被无痕隐藏的窗口和静音状态
    drop(hotkeys);
    camera.release();
    if !cfg.dry_run {
        let _ = executor.restore(false);
    }
}

fn push_archive_snapshot(
    handles: &UiHandles,
    snap: ArchiveSnapshot,
    identity_enabled: bool,
    archive_enabled: bool,
) {
    let Some((ui, _)) = handles.lock().unwrap().clone() else {
        return;
    };
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = ui.upgrade() {
            win.set_identity_enabled(identity_enabled);
            win.set_archive_enabled(archive_enabled);
            apply_archive_snapshot(&win, snap);
        }
    });
}

fn apply_archive_snapshot(win: &MoyuPreviewWindow, snap: ArchiveSnapshot) {
    win.set_owner_enrolled(snap.owner_enrolled);
    win.set_owner_anchor_count(snap.anchor_count as i32);
    win.set_owner_pool_count(snap.pool_count as i32);
    win.set_owner_has_photo(!snap.owner_photo.is_empty());
    win.set_owner_photo(if snap.owner_photo.is_empty() {
        Image::default()
    } else {
        Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
            &snap.owner_photo,
            112,
            112,
        ))
    });
    let items: Vec<ArchivePersonItem> = snap
        .people
        .into_iter()
        .map(|p| {
            let risk_key = match p.risk {
                Risk::Danger => "danger",
                Risk::Alert => "alert",
                Risk::Safe => "safe",
                Risk::Pending => "pending",
            };
            let has_photo = !p.photo.is_empty();
            let subtitle = if has_photo {
                if p.risk == Risk::Pending {
                    "本次会话抓拍 · 可立即标记分级"
                } else {
                    "已核对当次画面 · 可修改分级或删除"
                }
            } else {
                "已加密归档 · 等待再次入镜核对后可修改分级"
            };
            let photo = if has_photo {
                Image::from_rgb8(SharedPixelBuffer::<Rgb8Pixel>::clone_from_slice(
                    &p.photo, 112, 112,
                ))
            } else {
                Image::default()
            };
            ArchivePersonItem {
                id: p.id,
                name: SharedString::from(format!("人物 #{}", p.id)),
                risk_key: SharedString::from(risk_key),
                risk_label: SharedString::from(p.risk.name()),
                subtitle: SharedString::from(subtitle),
                has_photo,
                photo,
            }
        })
        .collect();
    win.set_archive_people(ModelRc::from(Rc::new(VecModel::from(items))));
}

fn show_unavailable(
    handles: &UiHandles,
    paused: bool,
    status: &'static str,
) {
    let Some((ui, live_ui)) = handles.lock().unwrap().clone() else {
        return;
    };
    let (face_key, face_desc) = reaction_cn_label(AmbientReaction::Sleepy);
    let accent = reaction_accent(AmbientReaction::Sleepy);
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = ui.upgrade() {
            win.set_is_paused(paused);
            win.set_is_triggered(false);
            win.set_status_title(status.into());
            win.set_status_detail("未采集画面".into());
            win.set_hud_title(SharedString::default());
            win.set_hud_detail(SharedString::default());
            win.set_face_overlays(ModelRc::new(VecModel::from(Vec::<FaceOverlay>::new())));
            win.set_face_key(SharedString::from(face_key));
            win.set_face_desc(SharedString::from(face_desc));
            win.set_face_accent(accent);
            win.set_identity_info(status.into());
            win.set_has_frame(false);
            win.set_preview_frame(Image::default());
            win.set_person_image(Image::default());
        }
        if let Some(live) = live_ui.upgrade() {
            live.set_is_paused(paused);
            live.set_is_triggered(false);
            live.set_status_title(status.into());
            live.set_status_detail("未采集画面".into());
            live.set_hud_title(SharedString::default());
            live.set_hud_detail(SharedString::default());
            live.set_face_overlays(ModelRc::new(VecModel::from(Vec::<FaceOverlay>::new())));
            live.set_face_accent(accent);
            live.set_has_frame(false);
            live.set_preview_frame(Image::default());
        }
    });
}
fn evaluate_threat(
    cfg: &MoyuConfig,
    roi: NormalizedRoi,
    analysis: &FrameAnalysis,
) -> (bool, String) {
    let total = analysis.total_count();
    let in_roi = analysis.roi_count();
    match cfg.trigger_rule.as_str() {
        "any_person" if total >= 1 => (true, format!("检测到目标({total}人)")),
        "count_only" if total >= cfg.max_allowed_people => (true, format!("同屏{total}人")),
        "roi_or_count" => {
            if !roi.is_full_frame() && in_roi >= 1 {
                (true, format!("警戒区闯入({in_roi}人)"))
            } else if total >= cfg.max_allowed_people {
                (true, format!("同屏{total}人"))
            } else {
                (false, String::new())
            }
        }
        _ => (false, String::new()),
    }
}

fn execute_trigger(executor: &mut BossActionExecutor, cfg: &MoyuConfig) -> String {
    if cfg.dry_run {
        return "演习模式（未实际切屏或静音）".into();
    }
    let res = executor.trigger(cfg);
    let target = res.switched_to.unwrap_or_else(|| "未匹配工作窗口".into());
    format!(
        "切至 {target}（隐藏:{} / 关闭:{} / 静音:{}）",
        res.hidden_count,
        res.closed_count,
        if res.muted { "是" } else { "否" }
    )
}

fn execute_restore(executor: &mut BossActionExecutor, cfg: &MoyuConfig) -> String {
    if cfg.dry_run {
        return "演习模式已重置监控".into();
    }
    let res = executor.restore(cfg.reopen_closed_on_restore);
    format!(
        "已恢复原样（还原窗口:{} / 重开:{} / 恢复声音:{}）",
        res.restored_windows,
        res.reopened_apps,
        if res.audio_restored { "是" } else { "否" }
    )
}

#[allow(clippy::too_many_arguments)]
fn build_slot_payload(
    cfg: &MoyuConfig,
    state: GuardState,
    reaction: AmbientReaction,
    total: u32,
    in_roi: u32,
    camera_busy: bool,
    backend: &str,
    last_summary: &str,
    notice: Option<(String, String)>,
) -> SlotPushPayload {
    let (_, mood_desc) = reaction_cn_label(reaction);
    let panel_title = if !cfg.enabled {
        "摸鱼搭子 · 已关闭".into()
    } else if camera_busy {
        "摸鱼搭子 · 摄像头避让中".into()
    } else {
        format!("摸鱼搭子 · {}", state.label())
    };
    let panel_detail = if !cfg.enabled {
        "在扩展中心开启后开始本地望风".into()
    } else if camera_busy {
        "等待系统解锁或摄像头空闲，随后自动恢复".into()
    } else if state == GuardState::Triggered && !last_summary.is_empty() {
        format!("{last_summary} · 可用「恢复原样」还原")
    } else {
        format!(
            "{} · {} · {}人(区:{})",
            backend,
            cfg.action_label(),
            total,
            in_roi
        )
    };
    SlotPushPayload {
        panel_title,
        panel_detail,
        mood_detail: mood_desc.into(),
        reaction,
        notice,
    }
}

fn reaction_accent(reaction: AmbientReaction) -> Color {
    match reaction {
        AmbientReaction::Watching => Color::from_rgb_u8(56, 189, 248),
        AmbientReaction::Slacking => Color::from_rgb_u8(129, 140, 248),
        AmbientReaction::Wary => Color::from_rgb_u8(251, 191, 36),
        AmbientReaction::Boss => Color::from_rgb_u8(248, 113, 113),
        AmbientReaction::Working => Color::from_rgb_u8(74, 222, 128),
        AmbientReaction::Relieved => Color::from_rgb_u8(167, 139, 250),
        _ => Color::from_rgb_u8(156, 163, 175),
    }
}

/// 在 RGB24 帧缓冲上直接绘制 ROI 警戒区矩形与人脸检测框（零 OpenCV 依赖）。
fn draw_boxes_rgb(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    roi: NormalizedRoi,
    analysis: &FrameAnalysis,
    live_tags: &[LiveFaceTag],
    triggered: bool,
) {
    let (rx1, ry1, rx2, ry2) = roi.to_pixels(width, height);
    let roi_color = if triggered {
        [248, 80, 80]
    } else {
        [56, 189, 248]
    };
    draw_rect_rgb(rgb, width, height, rx1, ry1, rx2, ry2, roi_color, 2);

    if !live_tags.is_empty() {
        for tag in live_tags {
            let x1 = ((tag.x1 * width as f32) as u32).min(width.saturating_sub(1));
            let y1 = ((tag.y1 * height as f32) as u32).min(height.saturating_sub(1));
            let x2 = ((tag.x2 * width as f32) as u32).clamp(x1 + 1, width);
            let y2 = ((tag.y2 * height as f32) as u32).clamp(y1 + 1, height);
            let color = match tag.kind {
                1 => [74, 222, 128],
                2 => [251, 191, 36],
                3 => [255, 86, 86],
                _ => [56, 189, 248],
            };
            draw_rect_rgb(rgb, width, height, x1, y1, x2, y2, color, 2);
        }
        return;
    }

    for det in &analysis.detections {
        let x1 = ((det.x1 * width as f32) as u32).min(width.saturating_sub(1));
        let y1 = ((det.y1 * height as f32) as u32).min(height.saturating_sub(1));
        let x2 = ((det.x2 * width as f32) as u32).clamp(x1 + 1, width);
        let y2 = ((det.y2 * height as f32) as u32).clamp(y1 + 1, height);
        let color = if det.in_roi {
            [255, 86, 86]
        } else {
            [74, 222, 128]
        };
        draw_rect_rgb(rgb, width, height, x1, y1, x2, y2, color, 2);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_rect_rgb(
    rgb: &mut [u8],
    width: u32,
    height: u32,
    x1: u32,
    y1: u32,
    x2: u32,
    y2: u32,
    color: [u8; 3],
    thickness: u32,
) {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return;
    }
    let x1 = (x1 as usize).min(w - 1);
    let y1 = (y1 as usize).min(h - 1);
    let x2 = (x2 as usize).min(w - 1);
    let y2 = (y2 as usize).min(h - 1);
    let t = thickness.max(1) as usize;

    let mut set_px = |x: usize, y: usize| {
        let idx = (y * w + x) * 3;
        if idx + 2 < rgb.len() {
            rgb[idx] = color[0];
            rgb[idx + 1] = color[1];
            rgb[idx + 2] = color[2];
        }
    };

    for dy in 0..t {
        let top = (y1 + dy).min(h - 1);
        let bot = y2.saturating_sub(dy);
        for x in x1..=x2 {
            set_px(x, top);
            set_px(x, bot);
        }
    }
    for dx in 0..t {
        let left = (x1 + dx).min(w - 1);
        let right = x2.saturating_sub(dx);
        for y in y1..=y2 {
            set_px(left, y);
            set_px(right, y);
        }
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;
    use slint::platform::{
        Platform, WindowAdapter,
        software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
    };
    use std::rc::Rc;
    struct PreviewPlatform(Rc<MinimalSoftwareWindow>);
    impl Platform for PreviewPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }
    #[test]
    fn archive_renders_at_minimum_and_default_sizes() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(PreviewPlatform(window.clone()))).unwrap();
        let ui = MoyuPreviewWindow::new().unwrap();
        ui.set_identity_enabled(true);
        ui.set_identity_info("已识别本人 · 有待标记人物".into());
        ui.set_person_id(11);
        ui.set_person_text("人物 11 · 待标记  11/48".into());
        ui.set_managing(true);
        ui.show().unwrap();
        for (w, h) in [(760, 540), (960, 670)] {
            window.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            assert!(pixels.windows(2).any(|p| p[0] != p[1]));
        }
        ui.invoke_close_archive();
        assert!(!ui.get_managing());
        ui.hide().unwrap();
    }
    #[test]
    fn defaults_and_config_apply() {
        let manifest: Value = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        let sdk = serde_json::from_value::<lumi_sdk::Manifest>(manifest.clone()).unwrap();
        sdk.validate().unwrap();
        let mut config = PluginConfig {
            schema_version: 1,
            revision: 1,
            values: Default::default(),
        };
        for key in ["identity_enabled", "archive_enabled"] {
            assert!(
                manifest["settings_schema"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|v| v["key"] == key && v["default"] == false)
            );
            config.values.insert(key.to_owned(), Value::Bool(true));
        }
        assert!(!MoyuConfig::default().identity_enabled);
        config.values = sdk.config_values(config.values).unwrap();
        let cfg = MoyuConfig::from_plugin_config(&config).unwrap();
        assert!(cfg.identity_enabled && cfg.archive_enabled);
    }
}
