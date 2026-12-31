#![windows_subsystem = "windows"]

mod capture;
mod config;
mod ipc;
mod models;
mod native_view;
mod ocr;
mod ocr_rapid;
mod storage_paths;
mod translate;

use capture::CapturedFrame;
use config::{OfflineModelId, OnlineEngine, ScreenshotStyle};
use ipc::{HostEvent, IpcCommand, SharedHostState, SurfaceStyle};
use native_view::{DownloadStatus, NativePanelAction, NativePanelSnapshot};
use slint::{
    ComponentHandle, Image, ModelRc, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;
use translate::ai::AiTaskKind;
use translate::TranslationRouter;

slint::include_modules!();

thread_local! {
    static UI_RUNTIME: RefCell<Option<Rc<UiRuntime>>> = const { RefCell::new(None) };
}

fn with_ui_runtime(f: impl FnOnce(&Rc<UiRuntime>)) {
    UI_RUNTIME.with(|cell| {
        if let Some(rt) = cell.borrow().as_ref() {
            f(rt);
        }
    });
}

/// 后台翻译与离线模型工作线程命令
enum WorkerCommand {
    Translate {
        target: String,
        text: String,
        src_is_zh: bool,
        engine: OnlineEngine,
    },
    DownloadModel(OfflineModelId),
    DownloadRapidOcr,
    CancelDownload,
    DeleteModel(OfflineModelId),
    DeleteRapidOcr,
    ToggleModel {
        id: OfflineModelId,
        enabled: bool,
    },
    ToggleRapidOcr(bool),
    UnloadOfflineNow,
    OcrFinished,
    NativeMount(bool),
    RefreshNativePanel,
    Shutdown,
}

/// 纯 Rust 共享运行态（支持 Headless Phase 1 直接驱动 native-panel，零 Slint/GPU 占用）
struct NativeCoordinator {
    mounted: bool,
    snapshot: NativePanelSnapshot,
    active_cancel: Option<Arc<AtomicBool>>,
}

impl NativeCoordinator {
    fn new(active_offline: OfflineModelId) -> Self {
        Self {
            mounted: false,
            snapshot: NativePanelSnapshot {
                active_offline,
                ..Default::default()
            },
            active_cancel: None,
        }
    }

    fn push_if_mounted(
        &mut self,
        shared: &Arc<RwLock<SharedHostState>>,
        ipc_tx: &Sender<IpcCommand>,
        toast: Option<&str>,
    ) {
        if let Some(msg) = toast {
            self.snapshot.toast_seq = self.snapshot.toast_seq.saturating_add(1);
            self.snapshot.toast_message = Some(msg.to_string());
        }
        if !self.mounted {
            return;
        }
        self.snapshot.revision = self.snapshot.revision.saturating_add(1);
        let (cfg, dirs) = shared
            .read()
            .map(|g| (g.config.clone(), g.dirs.clone()))
            .unwrap_or_default();
        let view = native_view::build_panel_view(&self.snapshot, &cfg, dirs.as_ref());
        let _ = ipc_tx.send(IpcCommand::RenderNativePanel(view));
    }
}

struct UiRuntime {
    standalone: RefCell<Option<StandaloneWindow>>,
    overlay: RefCell<Option<OverlayWindow>>,
    pinned: RefCell<Option<PinnedWindow>>,
    toast_win: RefCell<Option<ToastWindow>>,
    capturing: std::cell::Cell<bool>,
    restore_panel: std::cell::Cell<bool>,
    last_frame: RefCell<Option<CapturedFrame>>,
    last_crop: RefCell<Option<CapturedFrame>>,
    active_engine: RefCell<OnlineEngine>,
    snap_src_is_zh: RefCell<bool>,
    ai_stream_bufs: RefCell<HashMap<String, String>>,
    toast_timer: Timer,
    overlay_toast_timer: Timer,
    panel_revision: std::cell::Cell<u64>,
    debounce_timer: Timer,
    reply_debounce_timer: Timer,
    shared: Arc<RwLock<SharedHostState>>,
    ipc_tx: Sender<IpcCommand>,
    worker_tx: Sender<WorkerCommand>,
    native_coord: Arc<Mutex<NativeCoordinator>>,
    rapid_ocr: Arc<Mutex<ocr_rapid::RapidOcrManager>>,
}

fn create_runtime(
    shared: Arc<RwLock<SharedHostState>>,
    ipc_tx: Sender<IpcCommand>,
    worker_tx: Sender<WorkerCommand>,
    native_coord: Arc<Mutex<NativeCoordinator>>,
    rapid_ocr: Arc<Mutex<ocr_rapid::RapidOcrManager>>,
) -> Rc<UiRuntime> {
    Rc::new(UiRuntime {
        standalone: RefCell::new(None),
        overlay: RefCell::new(None),
        pinned: RefCell::new(None),
        toast_win: RefCell::new(None),
        capturing: Default::default(),
        restore_panel: Default::default(),
        last_frame: RefCell::new(None),
        last_crop: RefCell::new(None),
        active_engine: RefCell::new(
            shared
                .read()
                .map(|g| g.config.default_engine)
                .unwrap_or_default(),
        ),
        snap_src_is_zh: RefCell::new(false),
        ai_stream_bufs: RefCell::new(HashMap::new()),
        toast_timer: Timer::default(),
        overlay_toast_timer: Timer::default(),
        panel_revision: Default::default(),
        debounce_timer: Timer::default(),
        reply_debounce_timer: Timer::default(),
        shared: shared.clone(),
        ipc_tx,
        worker_tx,
        native_coord,
        rapid_ocr,
    })
}

fn main() -> io::Result<()> {
    capture::enable_per_monitor_dpi_awareness();
    let shared = Arc::new(RwLock::new(SharedHostState::default()));
    let (event_tx, event_rx) = mpsc::channel::<HostEvent>();
    let (ipc_tx, ipc_handle) = ipc::spawn_ipc_thread(shared.clone(), event_tx)?;

    let (worker_tx, worker_rx) = mpsc::channel::<WorkerCommand>();
    let initial_offline = shared
        .read()
        .map(|g| g.active_offline)
        .unwrap_or(OfflineModelId::None);
    let native_coord = Arc::new(Mutex::new(NativeCoordinator::new(initial_offline)));
    let rapid_ocr = Arc::new(Mutex::new(ocr_rapid::RapidOcrManager::new()));
    let ui_started = Arc::new(AtomicBool::new(false));

    // 启动纯 Rust 后台工作线程（Headless 状态即可响应 native-panel 模型下载、切换与删除）
    let worker_shared = shared.clone();
    let worker_ipc_tx = ipc_tx.clone();
    let worker_coord = native_coord.clone();
    let worker_rapid_ocr = rapid_ocr.clone();
    let worker_ui_started = ui_started.clone();
    let worker_handle = std::thread::Builder::new()
        .name("translate-worker".into())
        .spawn(move || {
            run_worker_loop(
                worker_shared,
                worker_rx,
                worker_ipc_tx,
                worker_coord,
                worker_rapid_ocr,
                worker_ui_started,
            );
        })?;

    // =========================================================================
    // Phase 1: Strict Lazy UI — 静默常驻等待首条独立窗/截图唤起指令
    // 在此阶段，打开设置中心「译影 → 管理面板」全程保持纯 Headless（零 Slint / 零 GPU）
    // =========================================================================
    let first_ui_event = loop {
        match event_rx.recv() {
            Ok(HostEvent::Shutdown) | Err(_) => {
                let _ = worker_tx.send(WorkerCommand::Shutdown);
                let _ = worker_handle.join();
                let _ = ipc_handle.join();
                return Ok(());
            }
            Ok(HostEvent::ConfigUpdated(_)) => {
                let _ = worker_tx.send(WorkerCommand::RefreshNativePanel);
                continue;
            }
            Ok(HostEvent::SurfaceUpdated(_)) => continue,
            Ok(HostEvent::NativePanelMount(active)) => {
                let _ = worker_tx.send(WorkerCommand::NativeMount(active));
                continue;
            }
            Ok(HostEvent::NativePanelEvent(act)) => {
                if act == NativePanelAction::OpenStandalone {
                    break HostEvent::OpenStandalone;
                }
                dispatch_native_action(&worker_tx, act);
                continue;
            }
            Ok(ev @ (HostEvent::OpenStandalone | HostEvent::HotkeySnap | HostEvent::HotkeyQuickTranslate)) => {
                break ev;
            }
            Ok(_) => continue,
        }
    };

    // =========================================================================
    // Phase 2: 首次需要展示独立浮窗或截图选区时，进入 Slint 事件循环
    // =========================================================================
    let runtime = create_runtime(shared, ipc_tx, worker_tx.clone(), native_coord, rapid_ocr);

    UI_RUNTIME.with(|cell| {
        *cell.borrow_mut() = Some(runtime.clone());
    });
    ui_started.store(true, Ordering::Relaxed);

    let _ipc_pump = std::thread::Builder::new()
        .name("ui-event-pump".into())
        .spawn(move || {
            while let Ok(ev) = event_rx.recv() {
                let is_shutdown = matches!(ev, HostEvent::Shutdown);
                let _ = slint::invoke_from_event_loop(move || {
                    with_ui_runtime(|rt| handle_host_event(rt, ev));
                });
                if is_shutdown {
                    break;
                }
            }
        });

    // 首次由快捷键直接截图时也要等事件循环就绪，才能接收后台截图结果。
    Timer::single_shot(Duration::ZERO, move || handle_host_event(&runtime, first_ui_event));

    let _ = slint::run_event_loop_until_quit();

    ui_started.store(false, Ordering::Relaxed);
    UI_RUNTIME.with(|cell| {
        *cell.borrow_mut() = None;
    });
    let _ = worker_tx.send(WorkerCommand::Shutdown);
    let _ = worker_handle.join();
    let _ = ipc_handle.join();
    Ok(())
}

fn dispatch_native_action(worker_tx: &Sender<WorkerCommand>, act: NativePanelAction) {
    match act {
        NativePanelAction::Refresh => {
            let _ = worker_tx.send(WorkerCommand::RefreshNativePanel);
        }
        NativePanelAction::UnloadOfflineMemory => {
            let _ = worker_tx.send(WorkerCommand::UnloadOfflineNow);
        }
        NativePanelAction::DownloadModel(id) => {
            let _ = worker_tx.send(WorkerCommand::DownloadModel(id));
        }
        NativePanelAction::DownloadRapidOcr => {
            let _ = worker_tx.send(WorkerCommand::DownloadRapidOcr);
        }
        NativePanelAction::CancelDownload => {
            let _ = worker_tx.send(WorkerCommand::CancelDownload);
        }
        NativePanelAction::DeleteModel(id) => {
            let _ = worker_tx.send(WorkerCommand::DeleteModel(id));
        }
        NativePanelAction::DeleteRapidOcr => {
            let _ = worker_tx.send(WorkerCommand::DeleteRapidOcr);
        }
        NativePanelAction::ToggleModel { id, enabled } => {
            let _ = worker_tx.send(WorkerCommand::ToggleModel { id, enabled });
        }
        NativePanelAction::ToggleRapidOcr(enabled) => {
            let _ = worker_tx.send(WorkerCommand::ToggleRapidOcr(enabled));
        }
        NativePanelAction::OpenStandalone => {}
    }
}

fn notify_ui_models_changed(ui_started: &Arc<AtomicBool>, toast: Option<String>) {
    if !ui_started.load(Ordering::Relaxed) {
        return;
    }
    let _ = slint::invoke_from_event_loop(move || {
        with_ui_runtime(|rt| {
            refresh_model_list(rt);
            if let Some(msg) = toast {
                show_standalone_toast(rt, &msg);
            }
        });
    });
}

// 零表示已回收，不能用零超时反复唤醒。
fn next_model_wakeup(trans: Option<Duration>, ocr: Option<Duration>) -> Option<Duration> {
    trans.into_iter().chain(ocr).filter(|d| !d.is_zero()).min()
}

fn run_worker_loop(
    shared: Arc<RwLock<SharedHostState>>,
    rx: Receiver<WorkerCommand>,
    ipc_tx: Sender<IpcCommand>,
    coord: Arc<Mutex<NativeCoordinator>>,
    rapid_ocr: Arc<Mutex<ocr_rapid::RapidOcrManager>>,
    ui_started: Arc<AtomicBool>,
) {
    // 等待 IPC 线程完成 dirs 初始化
    let mut dirs = shared.read().ok().and_then(|g| g.dirs.clone());
    if dirs.is_none() {
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(50));
            dirs = shared.read().ok().and_then(|g| g.dirs.clone());
            if dirs.is_some() {
                break;
            }
        }
    }

    if let Some(ref d) = dirs {
        let active = models::load_active_model(d);
        let rapid_enabled = models::load_rapid_ocr_enabled(d);
        if let Ok(mut g) = shared.write() {
            g.active_offline = active;
            g.rapid_ocr_enabled = rapid_enabled;
        }
        if let Ok(mut c) = coord.lock() {
            c.snapshot.active_offline = active;
            c.snapshot.rapid_ocr_enabled = rapid_enabled;
        }
    }

    let mut router = TranslationRouter::new(dirs.as_ref());

    loop {
        // 每条命令前核对真实闲置时间。面板刷新不能延长模型寿命，空载时无限等待。
        let limit = Duration::from_secs(
            shared.read().map(|g| g.config.offline_idle_secs).unwrap_or(90),
        );
        let trans = router.offline_idle_remaining(limit);
        if trans == Some(Duration::ZERO) {
            router.unload_offline_now();
        }
        // 识别线程持锁期间不阻塞翻译。识别结束后由 OcrFinished 唤醒并重新计算。
        let ocr = rapid_ocr.try_lock().ok().and_then(|mut manager| {
            let remaining = manager.idle_remaining(limit);
            if remaining == Some(Duration::ZERO) {
                manager.unload_now();
            }
            remaining
        });
        if trans == Some(Duration::ZERO) || ocr == Some(Duration::ZERO) {
            if let Ok(mut c) = coord.lock() {
                if trans == Some(Duration::ZERO) {
                    c.snapshot.offline_loaded = false;
                }
                if ocr == Some(Duration::ZERO) {
                    c.snapshot.rapid_ocr_loaded = false;
                }
                c.push_if_mounted(&shared, &ipc_tx, None);
            }
            notify_ui_models_changed(&ui_started, None);
        }

        let cmd = match next_model_wakeup(trans, ocr) {
            Some(wait) => match rx.recv_timeout(wait) {
                Ok(cmd) => cmd,
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            },
            None => match rx.recv() {
                Ok(cmd) => cmd,
                Err(_) => break,
            },
        };

        match cmd {
            WorkerCommand::OcrFinished => {
                let loaded = rapid_ocr.try_lock().ok().map(|m| m.is_loaded());
                if let Some(loaded) = loaded {
                    if let Ok(mut c) = coord.lock() {
                        if c.snapshot.rapid_ocr_loaded != loaded {
                            c.snapshot.rapid_ocr_loaded = loaded;
                            c.push_if_mounted(&shared, &ipc_tx, None);
                            notify_ui_models_changed(&ui_started, None);
                        }
                    }
                }
            }
            WorkerCommand::Shutdown => {
                if let Ok(c) = coord.lock() {
                    if let Some(ref flag) = c.active_cancel {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
                router.unload_offline_now();
                if let Ok(mut m) = rapid_ocr.lock() {
                    m.unload_now();
                }
                break;
            }
            WorkerCommand::NativeMount(active) => {
                if let Ok(mut c) = coord.lock() {
                    c.mounted = active;
                    c.snapshot.offline_loaded = router.is_offline_loaded();
                    c.snapshot.rapid_ocr_loaded =
                        rapid_ocr.lock().map(|m| m.is_loaded()).unwrap_or(false);
                    if active {
                        c.push_if_mounted(&shared, &ipc_tx, None);
                    }
                }
            }
            WorkerCommand::RefreshNativePanel => {
                if let Some(ref d) = dirs {
                    let active = models::load_active_model(d);
                    let rapid_enabled = models::load_rapid_ocr_enabled(d);
                    if let Ok(mut g) = shared.write() {
                        g.active_offline = active;
                        g.rapid_ocr_enabled = rapid_enabled;
                    }
                    if let Ok(mut c) = coord.lock() {
                        c.snapshot.active_offline = active;
                        c.snapshot.rapid_ocr_enabled = rapid_enabled;
                        c.snapshot.offline_loaded = router.is_offline_loaded();
                        c.snapshot.rapid_ocr_loaded =
                            rapid_ocr.lock().map(|m| m.is_loaded()).unwrap_or(false);
                        c.push_if_mounted(&shared, &ipc_tx, Some("已刷新模型状态"));
                    }
                }
                notify_ui_models_changed(&ui_started, None);
            }
            WorkerCommand::UnloadOfflineNow => {
                router.unload_offline_now();
                if let Ok(mut m) = rapid_ocr.lock() {
                    m.unload_now();
                }
                if let Ok(mut c) = coord.lock() {
                    c.snapshot.offline_loaded = false;
                    c.snapshot.rapid_ocr_loaded = false;
                    c.push_if_mounted(&shared, &ipc_tx, Some("已手动释放离线模型内存"));
                }
                notify_ui_models_changed(&ui_started, Some("已手动释放离线模型内存".into()));
            }
            WorkerCommand::ToggleRapidOcr(enabled) => {
                let Some(ref d) = dirs else { continue };
                match models::save_rapid_ocr_enabled(d, enabled) {
                    Ok(()) => {
                        if let Ok(mut g) = shared.write() {
                            g.rapid_ocr_enabled = enabled;
                        }
                        if !enabled {
                            if let Ok(mut m) = rapid_ocr.lock() {
                                m.unload_now();
                            }
                        }
                        let msg = if enabled {
                            "已启用 RapidOCR PP-OCRv4 高精度 OCR".to_string()
                        } else {
                            "已切回 Windows 原生 OCR".to_string()
                        };
                        if let Ok(mut c) = coord.lock() {
                            c.snapshot.rapid_ocr_enabled = enabled;
                            c.snapshot.rapid_ocr_loaded =
                                rapid_ocr.lock().map(|m| m.is_loaded()).unwrap_or(false);
                            c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                        }
                        notify_ui_models_changed(&ui_started, Some(msg));
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        if let Ok(mut c) = coord.lock() {
                            c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                        }
                        notify_ui_models_changed(&ui_started, Some(msg));
                    }
                }
            }
            WorkerCommand::DeleteRapidOcr => {
                if let Ok(mut m) = rapid_ocr.lock() {
                    m.unload_now();
                }
                let res = dirs
                    .as_ref()
                    .map(models::delete_rapid_ocr)
                    .unwrap_or(Ok(()));
                if let Ok(mut g) = shared.write() {
                    g.rapid_ocr_enabled = false;
                }
                let msg = if res.is_ok() {
                    "已删除 RapidOCR 高精 OCR 模型".to_string()
                } else {
                    "删除 OCR 模型失败".to_string()
                };
                if let Ok(mut c) = coord.lock() {
                    c.snapshot.rapid_ocr_enabled = false;
                    c.snapshot.rapid_ocr_loaded = false;
                    c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                }
                notify_ui_models_changed(&ui_started, Some(msg));
            }
            WorkerCommand::DownloadRapidOcr => {
                let Some(d) = dirs.clone() else { continue };
                if models::is_rapid_ocr_installed(&d) {
                    continue;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                {
                    let Ok(mut c) = coord.lock() else { continue };
                    if c.snapshot.downloading.is_some() || c.snapshot.downloading_rapid_ocr.is_some() {
                        c.push_if_mounted(&shared, &ipc_tx, Some("已有模型正在下载中"));
                        continue;
                    }
                    c.active_cancel = Some(cancel.clone());
                    c.snapshot.downloading_rapid_ocr = Some(0.01);
                    c.push_if_mounted(&shared, &ipc_tx, Some("开始下载 RapidOCR PP-OCRv4..."));
                }
                notify_ui_models_changed(&ui_started, None);

                let dl_shared = shared.clone();
                let dl_ipc = ipc_tx.clone();
                let dl_coord = coord.clone();
                let dl_ui = ui_started.clone();
                let _ = std::thread::Builder::new()
                    .name("ocr-model-downloader".into())
                    .spawn(move || {
                        let mut last_bucket: i32 = -1;
                        let res = models::download_rapid_ocr(&d, cancel, |pct| {
                            let bucket = (pct * 20.0) as i32;
                            if bucket != last_bucket {
                                last_bucket = bucket;
                                if let Ok(mut c) = dl_coord.lock() {
                                    c.snapshot.downloading_rapid_ocr = Some(pct);
                                    c.push_if_mounted(&dl_shared, &dl_ipc, None);
                                }
                                notify_ui_models_changed(&dl_ui, None);
                            }
                        });
                        let msg = match res {
                            Ok(()) => {
                                let _ = models::save_rapid_ocr_enabled(&d, true);
                                if let Ok(mut g) = dl_shared.write() {
                                    g.rapid_ocr_enabled = true;
                                }
                                if let Ok(mut c) = dl_coord.lock() {
                                    c.snapshot.rapid_ocr_enabled = true;
                                }
                                "RapidOCR PP-OCRv4 校验通过并已启用".to_string()
                            }
                            Err(e) => format!("OCR 模型下载未完成：{e}"),
                        };
                        if let Ok(mut c) = dl_coord.lock() {
                            c.snapshot.downloading_rapid_ocr = None;
                            c.active_cancel = None;
                            c.push_if_mounted(&dl_shared, &dl_ipc, Some(&msg));
                        }
                        notify_ui_models_changed(&dl_ui, Some(msg));
                    });
            }
            WorkerCommand::CancelDownload => {
                if let Ok(c) = coord.lock() {
                    if let Some(ref flag) = c.active_cancel {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
            }
            WorkerCommand::ToggleModel { id, enabled } => {
                let Some(ref d) = dirs else { continue };
                let target = if enabled { id } else { OfflineModelId::None };
                match models::save_active_model(d, target) {
                    Ok(()) => {
                        if let Ok(mut g) = shared.write() {
                            g.active_offline = target;
                        }
                        if target == OfflineModelId::None {
                            router.unload_offline_now();
                        }
                        let msg = if target == OfflineModelId::None {
                            "已关闭离线兜底模型".to_string()
                        } else {
                            format!("已启用 {} 作为断网离线兜底", target.display_name())
                        };
                        if let Ok(mut c) = coord.lock() {
                            c.snapshot.active_offline = target;
                            c.snapshot.offline_loaded = router.is_offline_loaded();
                            c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                        }
                        notify_ui_models_changed(&ui_started, Some(msg));
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        if let Ok(mut c) = coord.lock() {
                            c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                        }
                        notify_ui_models_changed(&ui_started, Some(msg));
                    }
                }
            }
            WorkerCommand::DeleteModel(id) => {
                router.unload_offline_now();
                let res = dirs
                    .as_ref()
                    .map(|d| models::delete_model(d, id))
                    .unwrap_or(Ok(()));
                let next_active = dirs
                    .as_ref()
                    .map(models::load_active_model)
                    .unwrap_or(OfflineModelId::None);
                if let Ok(mut g) = shared.write() {
                    g.active_offline = next_active;
                }
                let _ = ipc_tx.send(IpcCommand::Options(None, None));
                let msg = if res.is_ok() {
                    "已删除本地离线模型".to_string()
                } else {
                    "删除模型失败".to_string()
                };
                if let Ok(mut c) = coord.lock() {
                    c.snapshot.active_offline = next_active;
                    c.snapshot.offline_loaded = false;
                    c.push_if_mounted(&shared, &ipc_tx, Some(&msg));
                }
                notify_ui_models_changed(&ui_started, Some(msg));
            }
            WorkerCommand::DownloadModel(id) => {
                let Some(d) = dirs.clone() else { continue };
                if models::is_installed(&d, id) {
                    let _ = ipc_tx.send(IpcCommand::Options(None, None));
                    continue;
                }
                let cancel = Arc::new(AtomicBool::new(false));
                {
                    let Ok(mut c) = coord.lock() else { continue };
                    if c.snapshot.downloading.is_some() || c.snapshot.downloading_rapid_ocr.is_some() {
                        c.push_if_mounted(&shared, &ipc_tx, Some("已有模型正在下载中"));
                        continue;
                    }
                    c.active_cancel = Some(cancel.clone());
                    c.snapshot.downloading = Some(DownloadStatus {
                        model_id: id,
                        progress: 0.01,
                    });
                    c.push_if_mounted(&shared, &ipc_tx, Some("开始下载离线模型..."));
                }
                notify_ui_models_changed(&ui_started, None);

                let _ = ipc_tx.send(IpcCommand::Options(Some(id), None));
                // 在独立线程执行下载，避免阻塞取消指令与翻译请求
                let dl_shared = shared.clone();
                let dl_ipc = ipc_tx.clone();
                let dl_coord = coord.clone();
                let dl_ui = ui_started.clone();
                let _ = std::thread::Builder::new()
                    .name("model-downloader".into())
                    .spawn(move || {
                        let mut last_bucket: i32 = -1;
                        let res = models::download_and_install(&d, id, cancel, |pct| {
                            let bucket = (pct * 20.0) as i32; // 每 5% 节流推送一次
                            if bucket != last_bucket {
                                last_bucket = bucket;
                                if let Ok(mut c) = dl_coord.lock() {
                                    c.snapshot.downloading = Some(DownloadStatus {
                                        model_id: id,
                                        progress: pct,
                                    });
                                    c.push_if_mounted(&dl_shared, &dl_ipc, None);
                                }
                                notify_ui_models_changed(&dl_ui, None);
                            }
                        });

                        let _ = dl_ipc.send(IpcCommand::Options(None, res.is_err().then_some(id)));
                        let msg = match res {
                            Ok(()) => {
                                // 若当前尚未启用任何离线模型，下载完成后自动启用
                                let cur = models::load_active_model(&d);
                                let next = if cur == OfflineModelId::None {
                                    let _ = models::save_active_model(&d, id);
                                    id
                                } else {
                                    cur
                                };
                                if let Ok(mut g) = dl_shared.write() {
                                    g.active_offline = next;
                                }
                                if let Ok(mut c) = dl_coord.lock() {
                                    c.snapshot.active_offline = next;
                                }
                                format!("{} 校验通过并已就绪", id.display_name())
                            }
                            Err(e) => format!("模型下载未完成：{e}"),
                        };

                        if let Ok(mut c) = dl_coord.lock() {
                            c.snapshot.downloading = None;
                            c.active_cancel = None;
                            c.push_if_mounted(&dl_shared, &dl_ipc, Some(&msg));
                        }
                        notify_ui_models_changed(&dl_ui, Some(msg));
                    });
            }
            WorkerCommand::Translate {
                target,
                text,
                src_is_zh,
                engine,
            } => {
                let (cfg, active_offline) = shared
                    .read()
                    .map(|g| (g.config.clone(), g.active_offline))
                    .unwrap_or_default();
                let active_offline = if dirs.as_ref().is_some_and(|d| models::is_installed(d, cfg.preferred_offline)) {
                    cfg.preferred_offline
                } else { active_offline };
                let res = router.translate(
                    dirs.as_ref(),
                    &cfg,
                    active_offline,
                    engine,
                    &text,
                    src_is_zh,
                );
                let is_loaded = router.is_offline_loaded();
                if let Ok(mut c) = coord.lock() {
                    if c.snapshot.offline_loaded != is_loaded {
                        c.snapshot.offline_loaded = is_loaded;
                        c.push_if_mounted(&shared, &ipc_tx, None);
                    }
                }

                if res.need_ai_fallback {
                    let _ = ipc_tx.send(IpcCommand::StartAiStream {
                        target_tag: target.clone(),
                        kind: AiTaskKind::RefineTranslation,
                        source_text: text,
                        src_is_zh,
                        context_text: None,
                    });
                }

                if ui_started.load(Ordering::Relaxed) {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_ui_runtime(|rt| {
                            apply_route_result(rt, &target, res);
                            refresh_model_list(rt);
                        });
                    });
                }
            }
        }
    }
}

fn handle_host_event(rt: &Rc<UiRuntime>, ev: HostEvent) {
    match ev {
        HostEvent::Shutdown => {
            rt.overlay_toast_timer.stop();
            if let Some(ref tw) = *rt.toast_win.borrow() {
                let _ = tw.hide();
            }
            release_overlay_resources(rt);
            let _ = slint::quit_event_loop();
        }
        HostEvent::ConfigUpdated(cfg) => {
            *rt.active_engine.borrow_mut() = cfg.default_engine;
            if let Some(ref win) = *rt.standalone.borrow() {
                win.set_engine_chip(cfg.default_engine.display_label().into());
            }
            let _ = rt.worker_tx.send(WorkerCommand::RefreshNativePanel);
        }
        HostEvent::SurfaceUpdated(style) => {
            apply_surface_to_all(rt, style);
        }
        HostEvent::NativePanelMount(active) => {
            let _ = rt.worker_tx.send(WorkerCommand::NativeMount(active));
        }
        HostEvent::NativePanelEvent(act) => {
            if act == NativePanelAction::OpenStandalone {
                open_standalone(rt, false, None);
            } else {
                dispatch_native_action(&rt.worker_tx, act);
            }
        }
        HostEvent::OpenStandalone | HostEvent::HotkeyQuickTranslate => {
            open_standalone(rt, false, None);
        }
        HostEvent::HotkeySnap => {
            open_screenshot_overlay(rt);
        }
        HostEvent::AiDelta { target_tag, text } => {
            if current_target(&target_tag, rt.panel_revision.get()).is_none() {
                return;
            }
            let mut bufs = rt.ai_stream_bufs.borrow_mut();
            let entry = bufs.entry(target_tag.clone()).or_default();
            entry.push_str(&text);
            let preview = entry.clone();
            drop(bufs);
            apply_ai_text(rt, &target_tag, &preview, false);
        }
        HostEvent::AiFinished {
            target_tag,
            full_text,
        } => {
            rt.ai_stream_bufs.borrow_mut().remove(&target_tag);
            apply_ai_text(rt, &target_tag, &full_text, true);
        }
        HostEvent::AiError {
            target_tag,
            unauthorized,
            message,
        } => {
            rt.ai_stream_bufs.borrow_mut().remove(&target_tag);
            let Some(target) = current_target(&target_tag, rt.panel_revision.get()) else {
                return;
            };
            if let Some(ref win) = *rt.standalone.borrow() {
                if target == "panel" {
                    win.set_translating(false);
                    win.set_target_text("".into());
                }
                if unauthorized {
                    win.set_ai_unauth_banner(true);
                }
                win.set_status_text(message.clone().into());
                win.set_status_level(1);
            }
            if target_tag.starts_with("snap") {
                if let Some(ref ov) = *rt.overlay.borrow() {
                    ov.set_status_text(message.into());
                }
            }
        }
    }
}

fn apply_surface_to_all(rt: &UiRuntime, style: SurfaceStyle) {
    if let Some(ref w) = *rt.standalone.borrow() {
        w.invoke_apply_surface(style.material, style.tone, style.dark);
    }
    if let Some(ref w) = *rt.overlay.borrow() {
        w.invoke_apply_surface(style.material, style.tone, style.dark);
    }
    if let Some(ref w) = *rt.pinned.borrow() {
        w.invoke_apply_surface(style.material, style.tone, style.dark);
    }
}

fn ensure_standalone(rt: &Rc<UiRuntime>) -> StandaloneWindow {
    if let Some(ref existing) = *rt.standalone.borrow() {
        return existing.clone_strong();
    }
    let win = StandaloneWindow::new().expect("create StandaloneWindow");
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION,
        };
        let mut enabled = 1i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into this local.
        if unsafe {
            SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&mut enabled as *mut i32).cast()),
                Default::default(),
            )
        }
        .is_ok()
        {
            win.set_motion(enabled != 0);
        }
    }
    if let Ok(guard) = rt.shared.read() {
        win.invoke_apply_surface(guard.surface.material, guard.surface.tone, guard.surface.dark);
        win.set_engine_chip(guard.config.default_engine.display_label().into());
    }

    let weak = win.as_weak();
    win.on_request_drag(move |dx, dy| {
        let Some(win) = weak.upgrade() else { return };
        let window = win.window();
        let pos = window.position();
        let scale = window.scale_factor();
        window.set_position(slint::PhysicalPosition::new(
            pos.x + (dx * scale).round() as i32,
            pos.y + (dy * scale).round() as i32,
        ));
    });

    let ipc_close = rt.ipc_tx.clone();
    win.window().on_close_requested(move || {
        let _ = ipc_close.send(IpcCommand::StandaloneClosed);
        slint::CloseRequestResponse::HideWindow
    });

    let win_weak = win.as_weak();
    let ipc_close2 = rt.ipc_tx.clone();
    win.on_request_close(move || {
        if let Some(w) = win_weak.upgrade() {
            let _ = w.hide();
        }
        let _ = ipc_close2.send(IpcCommand::StandaloneClosed);
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_switch_mode(move |snap| {
        if let Some(rt) = rt_weak.upgrade().filter(|_| snap) {
            open_screenshot_overlay(&rt);
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_source_edited(move |val| {
        if let Some(rt) = rt_weak.upgrade() {
            schedule_panel_translate(&rt, val.to_string());
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_swap_languages(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                let next = !w.get_zh_to_en();
                w.set_zh_to_en(next);
                let src = w.get_source_text();
                let dst = w.get_target_text();
                if !dst.is_empty() {
                    w.set_source_text(dst);
                    w.set_target_text(src);
                }
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_select_engine(move |id| {
        if let Some(rt) = rt_weak.upgrade() {
            let eng = OnlineEngine::from_id(id.as_str());
            *rt.active_engine.borrow_mut() = eng;
            if let Some(ref w) = *rt.standalone.borrow() {
                w.set_engine_chip(eng.display_label().into());
                let txt = w.get_source_text().to_string();
                if !txt.trim().is_empty() {
                    schedule_panel_translate(&rt, txt);
                }
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_trigger_ai_refine(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                let src = w.get_source_text().to_string();
                if src.trim().is_empty() {
                    return;
                }
                let target_tag = reset_panel_request(&rt, w);
                w.set_translating(true);
                w.set_status_text("AI 精译".into());
                w.set_status_level(2);
                if rt.ipc_tx.send(IpcCommand::StartAiStream {
                    target_tag,
                    kind: AiTaskKind::RefineTranslation,
                    source_text: src,
                    src_is_zh: w.get_zh_to_en(),
                    context_text: None,
                }).is_err() {
                    w.set_translating(false);
                    w.set_status_level(1);
                    w.set_status_text("AI 服务不可用".into());
                }
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_toggle_reply(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                w.set_reply_open(!w.get_reply_open());
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_reply_edited(move |val| {
        if let Some(rt) = rt_weak.upgrade() {
            schedule_reply_translate(&rt, "panel_reply", val.to_string());
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_trigger_ai_polish_reply(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                let draft = w.get_reply_input().to_string();
                if draft.trim().is_empty() {
                    show_standalone_toast(&rt, "请先输入你想回复的内容");
                    return;
                }
                w.set_status_text("✨ ai.stream 润色回复中...".into());
                w.set_status_level(2);
                rt.ai_stream_bufs.borrow_mut().remove("panel_reply");
                let _ = rt.ipc_tx.send(IpcCommand::StartAiStream {
                    target_tag: "panel_reply".into(),
                    kind: AiTaskKind::PolishReply,
                    source_text: draft,
                    src_is_zh: !w.get_zh_to_en(),
                    context_text: Some(w.get_source_text().to_string()),
                });
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_copy_source(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                let _ = capture::copy_text_to_clipboard(w.get_source_text().as_str());
                show_standalone_toast(&rt, "已复制原文");
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_copy_primary(move || {
        if let Some(rt) = rt_weak.upgrade() {
            if let Some(ref w) = *rt.standalone.borrow() {
                let (txt, msg) = if w.get_mode_ocr() && !w.get_ocr_expand_trans() {
                    (w.get_source_text().to_string(), "已复制 OCR 原文")
                } else if w.get_reply_open() {
                    (w.get_reply_output().to_string(), "已复制回复译文")
                } else {
                    (w.get_target_text().to_string(), "已复制译文")
                };
                if !txt.trim().is_empty() {
                    let _ = capture::copy_text_to_clipboard(&txt);
                    show_standalone_toast(&rt, msg);
                }
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_toggle_offline_model(move |slug| {
        if let Some(rt) = rt_weak.upgrade() {
            if slug.as_str() == models::RAPID_OCR_SLUG {
                let current = rt
                    .shared
                    .read()
                    .map(|g| g.rapid_ocr_enabled)
                    .unwrap_or(false);
                let _ = rt
                    .worker_tx
                    .send(WorkerCommand::ToggleRapidOcr(!current));
                return;
            }
            let Some(id) = OfflineModelId::from_slug(slug.as_str()) else {
                return;
            };
            let current = rt
                .shared
                .read()
                .map(|g| g.active_offline)
                .unwrap_or(OfflineModelId::None);
            let enable = current != id;
            let _ = rt
                .worker_tx
                .send(WorkerCommand::ToggleModel { id, enabled: enable });
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_download_model(move |slug| {
        if let Some(rt) = rt_weak.upgrade() {
            if slug.as_str() == models::RAPID_OCR_SLUG {
                let _ = rt.worker_tx.send(WorkerCommand::DownloadRapidOcr);
                return;
            }
            if let Some(id) = OfflineModelId::from_slug(slug.as_str()) {
                let _ = rt.worker_tx.send(WorkerCommand::DownloadModel(id));
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_cancel_download(move || {
        if let Some(rt) = rt_weak.upgrade() {
            let _ = rt.worker_tx.send(WorkerCommand::CancelDownload);
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_delete_model(move |slug| {
        if let Some(rt) = rt_weak.upgrade() {
            if slug.as_str() == models::RAPID_OCR_SLUG {
                let _ = rt.worker_tx.send(WorkerCommand::DeleteRapidOcr);
                return;
            }
            if let Some(id) = OfflineModelId::from_slug(slug.as_str()) {
                let _ = rt.worker_tx.send(WorkerCommand::DeleteModel(id));
            }
        }
    });

    let rt_weak = Rc::downgrade(rt);
    win.on_unload_offline_now(move || {
        if let Some(rt) = rt_weak.upgrade() {
            let _ = rt.worker_tx.send(WorkerCommand::UnloadOfflineNow);
        }
    });

    *rt.standalone.borrow_mut() = Some(win.clone_strong());
    refresh_model_list(rt);
    win
}

fn open_standalone(rt: &Rc<UiRuntime>, mode_ocr: bool, initial_text: Option<String>) {
    let win = ensure_standalone(rt);
    win.set_mode_ocr(mode_ocr);
    win.set_ocr_expand_trans(false);
    if let Some(txt) = initial_text {
        let is_zh = ocr::contains_cjk(&txt);
        win.set_zh_to_en(is_zh);
        win.set_source_text(txt.clone().into());
        if !mode_ocr {
            schedule_panel_translate(rt, txt);
        } else {
            reset_panel_request(rt, &win);
            win.set_status_text("OCR 提取完成 · 可直接复制或按需翻译".into());
            win.set_status_level(0);
        }
    }
    refresh_model_list(rt);
    let _ = win.show();
}

fn open_screenshot_overlay(rt: &Rc<UiRuntime>) {
    if rt.overlay.borrow().as_ref().is_some_and(|w| w.window().is_visible())
        || rt.capturing.replace(true)
    {
        return;
    }
    // 先隐藏浮窗并等待桌面合成，避免把译影本身截入图片。
    let visible = rt.standalone.borrow().as_ref().is_some_and(|w| w.window().is_visible());
    rt.restore_panel.set(visible);
    if visible {
        let _ = ensure_standalone(rt).hide();
    }
    let result = std::thread::Builder::new().name("snap-capture".into()).spawn(move || {
        if visible {
            std::thread::sleep(Duration::from_millis(80));
        }
        let frame = capture::capture_virtual_screen();
        let _ = slint::invoke_from_event_loop(move || with_ui_runtime(|rt| {
            rt.capturing.set(false);
            match frame {
                Ok(frame) => show_overlay(rt, frame),
                Err(_) => capture_failed(rt),
            }
        }));
    });
    if result.is_err() {
        rt.capturing.set(false);
        capture_failed(rt);
    }
}

fn capture_failed(rt: &Rc<UiRuntime>) {
    release_overlay_resources(rt);
    let win = ensure_standalone(rt);
    win.set_status_level(1);
    win.set_status_text("截图失败，请重试".into());
    let _ = win.show();
}

fn set_overlay_bounds_for_rect(
    ov: &OverlayWindow,
    frame: &CapturedFrame,
    mon: Option<capture::ScreenRect>,
    ov_w: Option<i32>,
    ov_h: Option<i32>,
) {
    if let Some(m) = mon.filter(|m| m.width > 0 && m.height > 0 && frame.width > 0 && frame.height > 0) {
        let rel_x = (m.x - frame.origin_x).clamp(0, frame.width as i32);
        let rel_y = (m.y - frame.origin_y).clamp(0, frame.height as i32);
        let rel_w = m.width.min(frame.width as i32 - rel_x);
        let rel_h = m.height.min(frame.height as i32 - rel_y);
        let (sx, sy) = match (ov_w, ov_h) {
            (Some(w), Some(h)) if w > 0 && h > 0 => (w as f32 / frame.width as f32, h as f32 / frame.height as f32),
            _ => {
                let scale = ov.window().scale_factor().max(1.0);
                (1.0 / scale, 1.0 / scale)
            }
        };
        ov.set_bound_x(rel_x as f32 * sx);
        ov.set_bound_y(rel_y as f32 * sy);
        ov.set_bound_w(rel_w as f32 * sx);
        ov.set_bound_h(rel_h as f32 * sy);
    } else {
        ov.set_bound_x(0.0);
        ov.set_bound_y(0.0);
        ov.set_bound_w(0.0);
        ov.set_bound_h(0.0);
    }
}

/// 遮罩绘制的是整张桌面截图，系统的窗口缩放会让它和真实桌面短暂错位。
/// 属性只属于当前遮罩 HWND，不改变其他窗口和 Windows 的全局动画设置。
#[cfg(windows)]
fn disable_overlay_transitions(overlay: &OverlayWindow) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows::Win32::{
        Foundation::{BOOL, HWND},
        Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED},
    };

    let provider = overlay.window().window_handle();
    let Ok(handle) = provider.window_handle() else {
        return false;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return false;
    };
    let disabled = BOOL(1);
    // 在窗口所属线程内同步调用，句柄和 BOOL 在调用期间均有效。
    unsafe {
        DwmSetWindowAttribute(
            HWND(raw.hwnd.get() as *mut _),
            DWMWA_TRANSITIONS_FORCEDISABLED,
            std::ptr::from_ref(&disabled).cast(),
            std::mem::size_of::<BOOL>() as u32,
        )
        .is_ok()
    }
}

fn show_overlay(rt: &Rc<UiRuntime>, frame: CapturedFrame) {
    let origin = slint::PhysicalPosition::new(frame.origin_x, frame.origin_y);
    let size = slint::PhysicalSize::new(frame.width, frame.height);
    let mut pixel_buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(frame.width, frame.height);
    pixel_buf.make_mut_bytes().copy_from_slice(&frame.rgba);
    let img = Image::from_rgba8(pixel_buf);
    *rt.last_frame.borrow_mut() = Some(frame);

    let cached = rt.overlay.borrow().as_ref().map(ComponentHandle::clone_strong);
    let ov = if let Some(existing) = cached {
        existing
    } else {
        let Ok(created) = OverlayWindow::new() else {
            return capture_failed(rt);
        };
        if let Ok(guard) = rt.shared.read() {
            created.invoke_apply_surface(guard.surface.material, guard.surface.tone, guard.surface.dark);
        }

        let rt_weak = Rc::downgrade(rt);
        created.window().on_close_requested(move || {
            if let Some(rt) = rt_weak.upgrade() {
                release_overlay_resources(&rt);
            }
            slint::CloseRequestResponse::HideWindow
        });
        let rt_weak = Rc::downgrade(rt);
        created.on_cancel(move || {
            if let Some(rt) = rt_weak.upgrade() {
                release_overlay_resources(&rt);
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_selection_finished(move |x, y, w, h, ov_w, ov_h| {
            if let Some(rt) = rt_weak.upgrade() {
                // 按选区在覆盖窗逻辑尺寸中的比例映射到冻结物理帧，避免跨屏混合 DPI 漂移。
                let mut sel_mon = None;
                let cropped = rt.last_frame.borrow().as_ref().and_then(|f| {
                    let (px, py, pw, ph) = if ov_w > 0 && ov_h > 0 {
                        let sx = f.width as f32 / ov_w as f32;
                        let sy = f.height as f32 / ov_h as f32;
                        let x0 = (x as f32 * sx).round() as i32;
                        let y0 = (y as f32 * sy).round() as i32;
                        let x1 = ((x + w) as f32 * sx).round() as i32;
                        let y1 = ((y + h) as f32 * sy).round() as i32;
                        (x0, y0, x1 - x0, y1 - y0)
                    } else {
                        let scale = rt
                            .overlay
                            .borrow()
                            .as_ref()
                            .map_or(1.0, |ov| ov.window().scale_factor());
                        let p = |v: i32| (v as f32 * scale).round() as i32;
                        (p(x), p(y), p(x + w) - p(x), p(y + h) - p(y))
                    };
                    let cx = f.origin_x + px + pw / 2;
                    let cy = f.origin_y + py + ph / 2;
                    sel_mon = capture::monitor_rect_for_point(cx, cy);
                    f.crop(px, py, pw.max(1) as u32, ph.max(1) as u32)
                });
                if let (Some(ref ov), Some(ref f)) = (rt.overlay.borrow().as_ref(), rt.last_frame.borrow().as_ref()) {
                    set_overlay_bounds_for_rect(ov, f, sel_mon, Some(ov_w), Some(ov_h));
                }
                *rt.last_crop.borrow_mut() = cropped;
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_action_ocr(move || {
            if let Some(rt) = rt_weak.upgrade() {
                let Some(crop) = rt.last_crop.borrow().clone() else {
                    show_desktop_toast(&rt, "请先框选区域", true);
                    return;
                };
                rt.restore_panel.set(false);
                release_overlay_resources(&rt);
                let win = ensure_standalone(&rt);
                win.set_mode_ocr(true);
                win.set_ocr_expand_trans(false);
                reset_panel_request(&rt, &win);
                win.set_source_text("".into());
                win.set_status_text("正在识别文字...".into());
                win.set_status_level(2);
                refresh_model_list(&rt);
                let _ = win.show();

                let (dirs, rapid_enabled) = rt
                    .shared
                    .read()
                    .map(|g| (g.dirs.clone(), g.rapid_ocr_enabled))
                    .unwrap_or((None, false));
                let rapid_ocr = rt.rapid_ocr.clone();
                let worker = rt.worker_tx.clone();
                let _ = std::thread::Builder::new()
                    .name("snap-ocr".into())
                    .spawn(move || {
                        let res = ocr::recognize_auto(&crop, dirs.as_ref(), rapid_enabled, &rapid_ocr);
                        if rapid_enabled {
                            let _ = worker.send(WorkerCommand::OcrFinished);
                        }
                        let _ = slint::invoke_from_event_loop(move || {
                            with_ui_runtime(|rt| {
                                let Some(ref w) = *rt.standalone.borrow() else {
                                    return;
                                };
                                match res {
                                    Ok(outcome) if !outcome.text.trim().is_empty() => {
                                        let is_zh = ocr::contains_cjk(&outcome.text);
                                        w.set_zh_to_en(is_zh);
                                        w.set_source_text(outcome.text.into());
                                        w.set_status_text(
                                            format!(
                                                "{} · {}ms · 可直接复制或按需翻译",
                                                outcome.engine_label, outcome.latency_ms
                                            )
                                            .into(),
                                        );
                                        w.set_status_level(0);
                                    }
                                    Ok(_) => {
                                        w.set_status_text(
                                            "未识别到文字，请扩大选区或确保文字清晰".into(),
                                        );
                                        w.set_status_level(1);
                                    }
                                    Err(e) => {
                                        w.set_status_text(format!("OCR 识别失败：{e}").into());
                                        w.set_status_level(1);
                                    }
                                }
                            });
                        });
                    });
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_action_translate(move || {
            if let Some(rt) = rt_weak.upgrade() {
                run_snap_translate(&rt);
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_action_pin(move || {
            if let Some(rt) = rt_weak.upgrade() {
                if let Some(crop) = rt.last_crop.borrow().clone() {
                    open_pinned_window(&rt, crop);
                }
                release_overlay_resources(&rt);
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_action_copy_image(move || {
            if let Some(rt) = rt_weak.upgrade() {
                let copy_res = rt
                    .last_crop
                    .borrow()
                    .as_ref()
                    .map(capture::copy_image_to_clipboard);
                release_overlay_resources(&rt);
                match copy_res {
                    Some(Ok(())) => show_desktop_toast(&rt, "已复制截图到剪贴板", false),
                    Some(Err(e)) => show_desktop_toast(&rt, &format!("复制截图失败：{e}"), true),
                    None => {}
                }
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_action_save_image(move || {
            if let Some(rt) = rt_weak.upgrade() {
                let Some(crop) = rt.last_crop.borrow().clone() else {
                    return;
                };
                release_overlay_resources(&rt);
                spawn_save_screenshot(crop);
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_switch_display_mode(move |inplace| {
            if let Some(rt) = rt_weak.upgrade() {
                if let Some(ref w) = *rt.overlay.borrow() {
                    let too_small = w.get_sel_h() < 48.0_f32;
                    let use_inplace = inplace && !too_small;
                    w.set_show_inplace(use_inplace);
                    w.set_show_popup(!use_inplace);
                }
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_retranslate_edited_ocr(move |txt| {
            if let Some(rt) = rt_weak.upgrade() {
                let src_is_zh = ocr::contains_cjk(txt.as_str());
                *rt.snap_src_is_zh.borrow_mut() = src_is_zh;
                if let Some(ref ov) = *rt.overlay.borrow() {
                    ov.set_lang_badge(if src_is_zh { "ZH → EN" } else { "EN → ZH" }.into());
                    if txt.trim().is_empty() {
                        ov.set_translated_text("".into());
                        ov.set_status_text("请输入要翻译的文本".into());
                        return;
                    }
                    ov.set_translated_text("翻译中...".into());
                    ov.set_status_text("正在重新翻译...".into());
                }
                let _ = rt.worker_tx.send(WorkerCommand::Translate {
                    target: "snap".into(),
                    text: txt.to_string(),
                    src_is_zh,
                    engine: *rt.active_engine.borrow(),
                });
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_open_in_standalone(move || {
            if let Some(rt) = rt_weak.upgrade() {
                let text = rt
                    .overlay
                    .borrow()
                    .as_ref()
                    .map(|w| w.get_ocr_text().to_string())
                    .unwrap_or_default();
                release_overlay_resources(&rt);
                open_standalone(&rt, false, Some(text));
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_trigger_ai_refine(move || {
            if let Some(rt) = rt_weak.upgrade() {
                if let Some(ref w) = *rt.overlay.borrow() {
                    let src = w.get_ocr_text().to_string();
                    if src.trim().is_empty() {
                        return;
                    }
                    w.set_status_text("✨ ai.stream 精译流式输出中...".into());
                    rt.ai_stream_bufs.borrow_mut().remove("snap");
                    let _ = rt.ipc_tx.send(IpcCommand::StartAiStream {
                        target_tag: "snap".into(),
                        kind: AiTaskKind::RefineTranslation,
                        source_text: src,
                        src_is_zh: *rt.snap_src_is_zh.borrow(),
                        context_text: None,
                    });
                }
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_reply_edited(move |val| {
            if let Some(rt) = rt_weak.upgrade() {
                schedule_reply_translate(&rt, "snap_reply", val.to_string());
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_trigger_ai_polish_reply(move || {
            if let Some(rt) = rt_weak.upgrade() {
                if let Some(ref w) = *rt.overlay.borrow() {
                    let draft = w.get_reply_input().to_string();
                    if draft.trim().is_empty() {
                        return;
                    }
                    w.set_status_text("✨ ai.stream 润色回复中...".into());
                    rt.ai_stream_bufs.borrow_mut().remove("snap_reply");
                    let _ = rt.ipc_tx.send(IpcCommand::StartAiStream {
                        target_tag: "snap_reply".into(),
                        kind: AiTaskKind::PolishReply,
                        source_text: draft,
                        src_is_zh: !*rt.snap_src_is_zh.borrow(),
                        context_text: Some(w.get_ocr_text().to_string()),
                    });
                }
            }
        });

        let rt_weak = Rc::downgrade(rt);
        created.on_copy_primary(move || {
            if let Some(rt) = rt_weak.upgrade() {
                if let Some(ref w) = *rt.overlay.borrow() {
                    let txt = if w.get_reply_open() {
                        w.get_reply_output().to_string()
                    } else {
                        w.get_translated_text().to_string()
                    };
                    if !txt.trim().is_empty() {
                        let _ = capture::copy_text_to_clipboard(&txt);
                    }
                }
                release_overlay_resources(&rt);
            }
        });

        *rt.overlay.borrow_mut() = Some(created.clone_strong());
        created
    };

    ov.set_screen_image(img);
    ov.set_has_selection(false);
    ov.set_show_toolbar(false);
    ov.set_show_popup(false);
    ov.set_show_inplace(false);
    ov.set_reply_open(false);
    ov.window().set_position(origin);
    ov.window().set_size(size);
    // 每次显示都重新获取句柄，兼容隐藏后重建窗口和首次 show 才创建 HWND 的后端。
    #[cfg(windows)]
    let configured = disable_overlay_transitions(&ov);
    if ov.show().is_err() {
        return capture_failed(rt);
    }
    #[cfg(windows)]
    if !configured {
        disable_overlay_transitions(&ov);
    }
    ov.window().set_position(origin);
    ov.window().set_size(size);
    if let Some(ref f) = *rt.last_frame.borrow() {
        set_overlay_bounds_for_rect(&ov, f, capture::monitor_rect_at_cursor(), None, None);
    }
    ov.invoke_focus_keys();
}

fn spawn_save_screenshot(crop: CapturedFrame) {
    let _ = std::thread::Builder::new()
        .name("snap-save".into())
        .spawn(move || {
            let default_dir = std::env::var_os("USERPROFILE")
                .map(std::path::PathBuf::from)
                .map(|p| {
                    let pics = p.join("Pictures");
                    if pics.is_dir() {
                        pics
                    } else {
                        p.join("Desktop")
                    }
                })
                .unwrap_or_else(|| std::path::PathBuf::from("."));

            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let default_name = format!("Lumi_Snap_{ts}.png");

            let selected = rfd::FileDialog::new()
                .set_title("保存截图")
                .set_file_name(&default_name)
                .add_filter("PNG 图片", &["png"])
                .set_directory(&default_dir)
                .save_file();

            let Some(mut path) = selected else {
                return;
            };
            if path.extension().is_none() {
                path.set_extension("png");
            }

            let res = image::save_buffer_with_format(
                &path,
                &crop.rgba,
                crop.width,
                crop.height,
                image::ColorType::Rgba8,
                image::ImageFormat::Png,
            );
            let (msg, is_error) = match res {
                Ok(()) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "PNG".into());
                    (format!("已保存：{name}"), false)
                }
                Err(e) => (format!("保存失败：{e}"), true),
            };
            let _ = slint::invoke_from_event_loop(move || {
                with_ui_runtime(|rt| show_desktop_toast(rt, &msg, is_error));
            });
        });
}

fn show_desktop_toast(rt: &Rc<UiRuntime>, msg: &str, is_error: bool) {
    let cached = rt
        .toast_win
        .borrow()
        .as_ref()
        .map(ComponentHandle::clone_strong);
    let win = if let Some(existing) = cached {
        existing
    } else {
        let Ok(created) = ToastWindow::new() else {
            return;
        };
        *rt.toast_win.borrow_mut() = Some(created.clone_strong());
        created
    };

    win.set_message(msg.into());
    win.set_is_error(is_error);

    let scale = win.window().scale_factor().max(1.0);
    let est_logical_w = (msg.chars().count() as f32 * 13.0 + 68.0).clamp(180.0, 420.0);
    let w_px = (est_logical_w * scale).round() as i32;
    let h_px = (38.0 * scale).round() as i32;

    if let Some(mon) = capture::monitor_rect_at_cursor() {
        let x = mon.x + (mon.width - w_px) / 2;
        let y = mon.y + mon.height - h_px - (72.0 * scale).round() as i32;
        win.window().set_position(slint::PhysicalPosition::new(x, y));
    }
    win.window()
        .set_size(slint::PhysicalSize::new(w_px as u32, h_px as u32));
    let _ = win.show();

    let weak = win.as_weak();
    rt.overlay_toast_timer
        .start(TimerMode::SingleShot, Duration::from_millis(1800), move || {
            if let Some(tw) = weak.upgrade() {
                let _ = tw.hide();
            }
        });
}

fn release_overlay_resources(rt: &UiRuntime) {
    rt.reply_debounce_timer.stop();
    if let Some(ref ov) = *rt.overlay.borrow() {
        // 先隐藏再清空画面，避免退出时显示已撤销选区的中间帧。
        let _ = ov.hide();
        ov.set_has_selection(false);
        ov.set_show_toolbar(false);
        ov.set_show_popup(false);
        ov.set_show_inplace(false);
        ov.set_show_ocr_editor(false);
        ov.set_reply_open(false);
        ov.set_screen_image(Image::default());
    }
    if rt.restore_panel.replace(false) {
        if let Some(win) = rt.standalone.borrow().as_ref() {
            let _ = win.show();
        }
    }
    *rt.last_frame.borrow_mut() = None;
    *rt.last_crop.borrow_mut() = None;
    let _ = rt.ipc_tx.send(IpcCommand::CancelAiStreams);
}

fn run_snap_translate(rt: &UiRuntime) {
    let Some(crop) = rt.last_crop.borrow().clone() else {
        return;
    };
    if let Some(ref ov) = *rt.overlay.borrow() {
        ov.set_show_toolbar(false);
        ov.set_ocr_text("".into());
        ov.set_translated_text("正在识别文字...".into());
        ov.set_status_text("WinRT OCR 识别中...".into());

        let prefer_inplace = rt
            .shared
            .read()
            .map(|g| g.config.screenshot_style == ScreenshotStyle::Inplace)
            .unwrap_or(false);
        let use_inplace = prefer_inplace && ov.get_sel_h() >= 48.0_f32;
        ov.set_show_inplace(use_inplace);
        ov.set_show_popup(!use_inplace);
    }

    let (dirs, rapid_enabled) = rt
        .shared
        .read()
        .map(|g| (g.dirs.clone(), g.rapid_ocr_enabled))
        .unwrap_or((None, false));
    let rapid_ocr = rt.rapid_ocr.clone();
    let worker = rt.worker_tx.clone();
    let _ = std::thread::Builder::new()
        .name("snap-ocr-translate".into())
        .spawn(move || {
            let res = ocr::recognize_auto(&crop, dirs.as_ref(), rapid_enabled, &rapid_ocr);
            if rapid_enabled {
                let _ = worker.send(WorkerCommand::OcrFinished);
            }
            let _ = slint::invoke_from_event_loop(move || {
                with_ui_runtime(|rt| {
                    let is_visible = rt
                        .overlay
                        .borrow()
                        .as_ref()
                        .is_some_and(|w| w.window().is_visible());
                    if !is_visible {
                        return;
                    }
                    let outcome = match res {
                        Ok(o) => o,
                        Err(e) => {
                            if let Some(ref ov) = *rt.overlay.borrow() {
                                ov.set_show_inplace(false);
                                ov.set_show_popup(true);
                                ov.set_translated_text("".into());
                                ov.set_status_text(format!("OCR 识别失败：{e}").into());
                            }
                            return;
                        }
                    };
                    if outcome.text.trim().is_empty() {
                        if let Some(ref ov) = *rt.overlay.borrow() {
                            ov.set_show_inplace(false);
                            ov.set_show_popup(true);
                            ov.set_ocr_text("".into());
                            ov.set_translated_text("".into());
                            ov.set_status_text("未识别到文字，可点击编辑图标手动输入".into());
                        }
                        return;
                    }
                    let src_is_zh = ocr::contains_cjk(&outcome.text);
                    *rt.snap_src_is_zh.borrow_mut() = src_is_zh;
                    if let Some(ref ov) = *rt.overlay.borrow() {
                        ov.set_ocr_text(outcome.text.clone().into());
                        ov.set_translated_text("翻译中...".into());
                        ov.set_lang_badge(if src_is_zh { "ZH → EN" } else { "EN → ZH" }.into());
                        ov.set_status_text(
                            format!("{} · {}ms · 翻译中...", outcome.engine_label, outcome.latency_ms)
                                .into(),
                        );
                    }
                    let _ = rt.worker_tx.send(WorkerCommand::Translate {
                        target: "snap".into(),
                        text: outcome.text,
                        src_is_zh,
                        engine: *rt.active_engine.borrow(),
                    });
                });
            });
        });
}

fn open_pinned_window(rt: &Rc<UiRuntime>, crop: CapturedFrame) {
    let mut buf = SharedPixelBuffer::<slint::Rgba8Pixel>::new(crop.width, crop.height);
    buf.make_mut_bytes().copy_from_slice(&crop.rgba);
    let img = Image::from_rgba8(buf);

    let cached = rt.pinned.borrow().as_ref().map(ComponentHandle::clone_strong);
    let win = if let Some(existing) = cached {
        existing
    } else {
        let created = PinnedWindow::new().expect("create PinnedWindow");
        if let Ok(guard) = rt.shared.read() {
            created.invoke_apply_surface(
                guard.surface.material,
                guard.surface.tone,
                guard.surface.dark,
            );
        }
        let weak = created.as_weak();
        created.on_request_drag(move |dx, dy| {
            let Some(win) = weak.upgrade() else { return };
            let window = win.window();
            let pos = window.position();
            let scale = window.scale_factor();
            window.set_position(slint::PhysicalPosition::new(
                pos.x + (dx * scale).round() as i32,
                pos.y + (dy * scale).round() as i32,
            ));
        });
        let w_weak = created.as_weak();
        created.on_request_close(move || {
            if let Some(w) = w_weak.upgrade() {
                w.set_pinned_image(Image::default());
                let _ = w.hide();
            }
        });
        *rt.pinned.borrow_mut() = Some(created.clone_strong());
        created
    };
    let scale = win.window().scale_factor().max(1.0);
    let titlebar_px = (28.0 * scale).round() as u32;
    let win_w = crop.width.max(180);
    let win_h = crop.height.max(60) + titlebar_px;
    win.set_size_label(format!("{} × {}", crop.width, crop.height).into());
    win.set_pinned_image(img);
    win.window()
        .set_position(slint::PhysicalPosition::new(crop.origin_x, crop.origin_y));
    win.window()
        .set_size(slint::PhysicalSize::new(win_w, win_h));
    let _ = win.show();
    win.window()
        .set_position(slint::PhysicalPosition::new(crop.origin_x, crop.origin_y));
    win.window()
        .set_size(slint::PhysicalSize::new(win_w, win_h));
}

// The tag stays inside the plugin and follows both the router and any AI fallback.
fn reset_panel_request(rt: &UiRuntime, w: &StandaloneWindow) -> String {
    rt.debounce_timer.stop();
    let revision = rt.panel_revision.get().wrapping_add(1);
    rt.panel_revision.set(revision);
    rt.ai_stream_bufs
        .borrow_mut()
        .retain(|tag, _| !tag.starts_with("panel:"));
    w.set_pending(false);
    w.set_translating(false);
    w.set_target_text("".into());
    w.set_status_level(0);
    format!("panel:{revision}")
}

fn current_target(tag: &str, revision: u64) -> Option<&str> {
    match tag.strip_prefix("panel:") {
        Some(id) => (id.parse::<u64>().ok() == Some(revision)).then_some("panel"),
        None => Some(tag),
    }
}

fn schedule_panel_translate(rt: &Rc<UiRuntime>, text: String) {
    let delay = rt
        .shared
        .read()
        .map(|g| g.config.debounce_ms)
        .unwrap_or(350);
    let panel = rt.standalone.borrow();
    let Some(w) = panel.as_ref() else { return };
    let target = reset_panel_request(rt, w);
    if text.trim().is_empty() {
        w.set_status_text("输入后自动翻译".into());
        return;
    }

    let is_zh = ocr::contains_cjk(&text);
    w.set_zh_to_en(is_zh);
    w.set_pending(true);
    w.set_status_text("等待输入完成".into());
    let weak = w.as_weak();
    let worker_tx = rt.worker_tx.clone();
    let engine = *rt.active_engine.borrow();
    rt.debounce_timer
        .start(TimerMode::SingleShot, Duration::from_millis(delay), move || {
            let Some(w) = weak.upgrade() else { return };
            w.set_pending(false);
            w.set_translating(true);
            w.set_status_text(engine.display_label().into());
            if worker_tx
                .send(WorkerCommand::Translate {
                    target: target.clone(),
                    text: text.clone(),
                    src_is_zh: is_zh,
                    engine,
                })
                .is_err()
            {
                w.set_translating(false);
                w.set_status_level(1);
                w.set_status_text("翻译服务不可用".into());
            }
        });
}

fn schedule_reply_translate(rt: &Rc<UiRuntime>, target: &'static str, text: String) {
    let delay = rt
        .shared
        .read()
        .map(|g| g.config.debounce_ms)
        .unwrap_or(350);
    let incoming_is_zh = if target == "snap_reply" {
        *rt.snap_src_is_zh.borrow()
    } else {
        rt.standalone
            .borrow()
            .as_ref()
            .map(|w| w.get_zh_to_en())
            .unwrap_or(false)
    };
    let reply_src_is_zh = !incoming_is_zh;
    let worker_tx = rt.worker_tx.clone();
    let engine = *rt.active_engine.borrow();

    rt.reply_debounce_timer
        .start(TimerMode::SingleShot, Duration::from_millis(delay), move || {
            let _ = worker_tx.send(WorkerCommand::Translate {
                target: target.into(),
                text: text.clone(),
                src_is_zh: reply_src_is_zh,
                engine,
            });
        });
}

fn apply_route_result(rt: &UiRuntime, target: &str, res: translate::RouteResult) {
    let Some(current) = current_target(target, rt.panel_revision.get()) else {
        return;
    };
    match current {
        "panel" => {
            if let Some(ref w) = *rt.standalone.borrow() {
                if res.need_ai_fallback {
                    // The host may already have delivered the first chunk or an error.
                    if !w.get_translating() || !w.get_target_text().is_empty() {
                        return;
                    }
                    w.set_status_level(2);
                    w.set_status_text("已切换至 AI 翻译".into());
                    return;
                }
                w.set_translating(false);
                if !res.text.is_empty() {
                    w.set_target_text(res.text.into());
                }
                w.set_status_text(res.status_line.into());
                w.set_status_level(res.status_level);
            }
        }
        "panel_reply" => {
            if let Some(ref w) = *rt.standalone.borrow() {
                w.set_reply_output(res.text.into());
                w.set_status_text(res.status_line.into());
                w.set_status_level(res.status_level);
            }
        }
        "snap" => {
            let auto_copy = rt
                .shared
                .read()
                .map(|g| g.config.auto_copy)
                .unwrap_or(false);
            if auto_copy && !res.text.is_empty() {
                let _ = capture::copy_text_to_clipboard(&res.text);
            }
            if let Some(ref w) = *rt.overlay.borrow() {
                w.set_translated_text(res.text.into());
                w.set_status_text(res.status_line.into());
            }
        }
        "snap_reply" => {
            if let Some(ref w) = *rt.overlay.borrow() {
                w.set_reply_output(res.text.into());
                w.set_status_text(res.status_line.into());
            }
        }
        _ => {}
    }
}

fn apply_ai_text(rt: &UiRuntime, target: &str, text: &str, finished: bool) {
    let status = if finished {
        "AI 翻译完成"
    } else {
        "AI 正在生成译文"
    };
    let Some(current) = current_target(target, rt.panel_revision.get()) else {
        return;
    };
    match current {
        "panel" => {
            if let Some(ref w) = *rt.standalone.borrow() {
                w.set_translating(!finished);
                w.set_target_text(text.into());
                w.set_status_text(status.into());
                w.set_status_level(if finished { 0 } else { 2 });
            }
        }
        "panel_reply" => {
            if let Some(ref w) = *rt.standalone.borrow() {
                w.set_reply_output(text.into());
                w.set_status_text(status.into());
                w.set_status_level(if finished { 0 } else { 2 });
            }
        }
        "snap" => {
            if let Some(ref w) = *rt.overlay.borrow() {
                w.set_translated_text(text.into());
                w.set_status_text(status.into());
            }
        }
        "snap_reply" => {
            if let Some(ref w) = *rt.overlay.borrow() {
                w.set_reply_output(text.into());
                w.set_status_text(status.into());
            }
        }
        _ => {}
    }
}

fn show_standalone_toast(rt: &UiRuntime, msg: &str) {
    let Some(ref w) = *rt.standalone.borrow() else {
        return;
    };
    w.set_toast_text(msg.into());
    w.set_toast_visible(true);
    let weak = w.as_weak();
    rt.toast_timer
        .start(TimerMode::SingleShot, Duration::from_millis(2200), move || {
            if let Some(win) = weak.upgrade() {
                win.set_toast_visible(false);
            }
        });
}

fn refresh_model_list(rt: &UiRuntime) {
    let Some(ref w) = *rt.standalone.borrow() else {
        return;
    };
    let (dirs, active_offline, rapid_enabled) = rt
        .shared
        .read()
        .map(|g| (g.dirs.clone(), g.active_offline, g.rapid_ocr_enabled))
        .unwrap_or((None, OfflineModelId::None, false));
    let (loaded, rapid_loaded, downloading, dl_rapid) = rt
        .native_coord
        .lock()
        .map(|c| {
            (
                c.snapshot.offline_loaded,
                c.snapshot.rapid_ocr_loaded,
                c.snapshot.downloading.clone(),
                c.snapshot.downloading_rapid_ocr,
            )
        })
        .unwrap_or((false, false, None, None));

    let rapid_installed = dirs
        .as_ref()
        .map(models::is_rapid_ocr_installed)
        .unwrap_or(false);
    let mut items = Vec::with_capacity(models::MODEL_SPECS.len() + 1);
    items.push(OfflineModelItem {
        id: SharedString::from(models::RAPID_OCR_SLUG),
        title: SharedString::from(models::RAPID_OCR_TITLE),
        size_label: SharedString::from(models::RAPID_OCR_SIZE_LABEL),
        tier_label: SharedString::from(models::RAPID_OCR_TIER_LABEL),
        installed: rapid_installed,
        active: rapid_installed && rapid_enabled,
        downloading: dl_rapid.is_some(),
        progress: dl_rapid.unwrap_or(0.0),
        loaded: rapid_loaded && rapid_enabled,
    });
    for spec in models::MODEL_SPECS {
        let installed = dirs
            .as_ref()
            .map(|d| models::is_installed(d, spec.id))
            .unwrap_or(false);
        let dl_pct = downloading
            .as_ref()
            .filter(|d| d.model_id == spec.id)
            .map(|d| d.progress);
        items.push(OfflineModelItem {
            id: SharedString::from(spec.slug),
            title: SharedString::from(spec.title),
            size_label: SharedString::from(spec.size_label),
            tier_label: SharedString::from(spec.tier_label),
            installed,
            active: installed && active_offline == spec.id,
            downloading: dl_pct.is_some(),
            progress: dl_pct.unwrap_or(0.0),
            loaded: loaded && active_offline == spec.id,
        });
    }
    w.set_offline_models(ModelRc::new(VecModel::from(items)));
    w.set_offline_idle_hint(
        if loaded || rapid_loaded {
            "离线模型运行中（闲置自动释放）"
        } else {
            "离线模型未加载 (0 MB)"
        }
        .into(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_worker_only_waits_for_resident_models() {
        let short = Duration::from_secs(3);
        let long = Duration::from_secs(90);
        assert_eq!(next_model_wakeup(None, None), None);
        assert_eq!(next_model_wakeup(Some(Duration::ZERO), None), None);
        assert_eq!(next_model_wakeup(Some(long), Some(short)), Some(short));
        assert_eq!(next_model_wakeup(Some(short), Some(long)), Some(short));
        assert_eq!(next_model_wakeup(Some(Duration::ZERO), Some(long)), Some(long));
        assert_eq!(next_model_wakeup(Some(long), None), Some(long));
    }

    #[test]
    fn unloaded_worker_handles_ocr_completion_panel_and_shutdown() {
        let temp = tempfile::tempdir().unwrap();
        let shared = SharedHostState {
            dirs: Some(storage_paths::PluginDirs {
                data_dir: temp.path().join("data"),
                cache_dir: temp.path().join("cache"),
                models_dir: temp.path().join("models"),
            }),
            ..Default::default()
        };
        let (tx, rx) = mpsc::channel();
        let (ipc_tx, ipc_rx) = mpsc::channel();
        let worker = std::thread::spawn(move || {
            run_worker_loop(
                Arc::new(RwLock::new(shared)),
                rx,
                ipc_tx,
                Arc::new(Mutex::new(NativeCoordinator::new(OfflineModelId::None))),
                Arc::new(Mutex::new(ocr_rapid::RapidOcrManager::new())),
                Arc::new(AtomicBool::new(false)),
            );
        });
        // 即使 OCR 未加载或回退至系统识别，工作线程仍可处理下一条消息。
        tx.send(WorkerCommand::OcrFinished).unwrap();
        tx.send(WorkerCommand::NativeMount(true)).unwrap();
        assert!(matches!(
            ipc_rx.recv_timeout(Duration::from_secs(3)),
            Ok(IpcCommand::RenderNativePanel(_))
        ));
        tx.send(WorkerCommand::Shutdown).unwrap();
        assert!(matches!(
            ipc_rx.recv_timeout(Duration::from_secs(3)),
            Err(mpsc::RecvTimeoutError::Disconnected)
        ));
        worker.join().unwrap();
    }

    #[test]
    fn overlay_can_reopen_and_crop_scaled_selection() {
        use slint::platform::{
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
            Platform, WindowAdapter, WindowEvent,
        };
        struct TestPlatform;
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer))
            }
        }
        slint::platform::set_platform(Box::new(TestPlatform)).unwrap();
        let rt = create_runtime(
            Default::default(),
            mpsc::channel().0,
            mpsc::channel().0,
            Arc::new(Mutex::new(NativeCoordinator::new(OfflineModelId::None))),
            Arc::new(Mutex::new(ocr_rapid::RapidOcrManager::new())),
        );
        for _ in 0..2 {
            show_overlay(&rt, CapturedFrame {
                origin_x: -300, origin_y: 0, width: 600, height: 400,
                rgba: vec![255; 600 * 400 * 4],
            });
            let ov = rt.overlay.borrow().as_ref().unwrap().clone_strong();
            assert!(ov.window().is_visible());
            ov.window().dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 1.5 });
            ov.invoke_selection_finished(10, 20, 80, 40, 400, 267);
            let crop = rt.last_crop.borrow().clone().unwrap();
            assert_eq!((crop.width, crop.height), (120, 60));
            ov.invoke_cancel();
            assert!(!ov.window().is_visible());
            assert!(rt.last_frame.borrow().is_none() && rt.last_crop.borrow().is_none());
        }
    }

    #[test]
    fn standalone_capture_tab_hit_target() {
        use slint::platform::{
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
            Platform, WindowAdapter, WindowEvent,
        };
        struct TestPlatform(Rc<MinimalSoftwareWindow>);
        impl Platform for TestPlatform {
            fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
                Ok(self.0.clone())
            }
        }
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
        let win = StandaloneWindow::new().unwrap();
        let clicked = Rc::new(std::cell::Cell::new(false));
        let observed = clicked.clone();
        win.on_switch_mode(move |snap| observed.set(snap));
        win.show().unwrap();
        window.set_size(slint::PhysicalSize::new(560, 356));
        let mut pixels = vec![slint::Rgb8Pixel::default(); 560 * 356];
        window.draw_if_needed(|renderer| { renderer.render(&mut pixels, 560); });
        if let Some(path) = std::env::var_os("LUMI_SNAP_TEST_FRAME") {
            let bytes: Vec<u8> = pixels.iter().flat_map(|p| [p.r, p.g, p.b]).collect();
            std::fs::write(path, bytes).unwrap();
        }
        let position = slint::LogicalPosition::new(132.0, 24.0);
        let button = slint::platform::PointerEventButton::Left;
        window.dispatch_event(WindowEvent::PointerPressed { position, button });
        window.dispatch_event(WindowEvent::PointerReleased { position, button });
        assert!(clicked.get());
        assert!(!win.get_mode_ocr());
    }

    #[test]
    fn panel_revision_rejects_stale_results_without_affecting_other_views() {
        assert_eq!(current_target("panel:7", 7), Some("panel"));
        assert_eq!(current_target("panel:7", 8), None);
        assert_eq!(current_target("panel_reply", 8), Some("panel_reply"));
        assert_eq!(current_target("snap", 8), Some("snap"));
    }

    #[test]
    fn manifest_is_valid_and_parses_default_config() {
        let manifest: lumi_sdk::Manifest =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
        let values = manifest.config_values(Default::default()).unwrap();
        let cfg = config::SnapTranslateConfig::from_config_map(values).unwrap();
        assert_eq!(cfg.default_engine, OnlineEngine::Google);
        assert_eq!(cfg.debounce_ms, 350);
        assert!(!cfg.ai_fallback_enabled);
    }
}
