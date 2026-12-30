#![windows_subsystem = "windows"]

mod config;
mod embed;
mod firewall;
mod github;
mod monitor;
mod native_view;
mod storage;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use lumi_sdk::{
    Client, PluginConfig,
    data_plugin::preview,
    rpc::{self, Message},
    slots::{ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT, SlotAction, SlotAddress, SlotContent, SlotUpdate},
};
use serde::Deserialize;
use serde_json::{Value, json};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::config::NetGuardConfig;
use lumi_sdk::panel::EmbedController;
use crate::firewall::FirewallOp;
use crate::monitor::{
    BlockedLogStore, BlockedRequestRecord, MonitorController, format_local_time, load_logs,
    normalize_exe_path, save_logs,
};
use crate::storage::{
    ManagedApp, RuleState, RuleStore, load_store, make_app_id, make_rule_name, now_epoch_secs,
    save_store,
};

slint::include_modules!();

#[derive(Debug, Clone, Deserialize)]
struct AnchorPayload {
    bounds: [i32; 4],
    #[allow(dead_code)]
    dpi: Option<u32>,
    #[allow(dead_code)]
    edge: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct ThemeChangedPayload {
    light: bool,
}

enum HostNotify {
    Overlay(rpc::PanelOverlay),
    RenderPanel(rpc::PanelView),
    RefreshSlots,
    StandaloneClosed,
    PushNotice { title: String, detail: String },
}

enum UiLaunch {
    OpenStandalone(Option<AnchorPayload>),
    Embed(rpc::PanelEmbed),
    OpenPanel(Option<AnchorPayload>),
    Shutdown,
}

type UiSlot = Arc<Mutex<Option<slint::Weak<NetGuardWindow>>>>;

// Rust 2021 的 if let 会让临时锁跨越整个分支。同步列表会再次读取同一个槽，
// 因此必须在刷新和调度 UI 前释放锁，尤其是关闭后复用现有窗口时。
fn current_window(slot: &UiSlot) -> Option<slint::Weak<NetGuardWindow>> {
    slot.lock().unwrap().clone()
}

struct SharedState {
    data_dir: Option<PathBuf>,
    config: NetGuardConfig,
    store: RuleStore,
    logs: BlockedLogStore,
    monitor: MonitorController,
    log_filter_app_id: String,
    last_alert_at: HashMap<String, u64>,
    anchor: Option<AnchorPayload>,
    native: native_view::NativePanelState,
}

thread_local! {
    static TOAST_TIMER: Timer = Timer::default();
    static EMBED_CTRL: RefCell<EmbedController> = RefCell::new(EmbedController::default());
}

fn load_bundled_font() {
    if let Ok(exe) = std::env::current_exe() {
        let mut cursor = exe.parent();
        for _ in 0..5 {
            let Some(dir) = cursor else { break };
            let candidate = dir.join("assets/fonts/ChillRoundM.otf");
            if candidate.is_file() {
                if let Ok(bytes) = std::fs::read(candidate) {
                    let blob = slint::fontique_012::fontique::Blob::new(std::sync::Arc::new(bytes));
                    let mut collection = slint::fontique_012::shared_collection();
                    let _ = collection.register_fonts(blob, None);
                }
                break;
            }
            cursor = dir.parent();
        }
    }
}

fn main() -> io::Result<()> {
    load_bundled_font();
    // 若以 UAC 提权助手模式启动，执行对应任务后直接退出
    if let Some(code) = firewall::maybe_run_elevated_helper() {
        std::process::exit(code);
    }
    if let Some(code) = monitor::maybe_run_monitor_helper() {
        std::process::exit(code);
    }

    let mut client = Client::from_host_args("netguard")?;
    let data_dir = client.snapshot.data_dir.clone();
    if let Some(dir) = data_dir.clone() {
        lumi_sdk::storage::initialize(dir)?;
    }

    let initial_config = NetGuardConfig::from_plugin_config(&client.snapshot.config)
        .unwrap_or_default();
    let initial_store = load_store(data_dir.as_ref());
    let initial_logs = load_logs(data_dir.as_ref());
    let initial_revision = client.snapshot.config.revision;

    let ready_id = client.ready()?;
    client.receive(Duration::from_secs(3))?.result(ready_id)?;

    let shared = Arc::new(Mutex::new(SharedState {
        data_dir,
        config: initial_config.clone(),
        store: initial_store,
        logs: initial_logs,
        monitor: MonitorController::default(),
        log_filter_app_id: String::new(),
        last_alert_at: HashMap::new(),
        anchor: None,
        native: native_view::NativePanelState::default(),
    }));

    let ui_slot: UiSlot = Arc::new(Mutex::new(None));
    let latest_dark = Arc::new(Mutex::new(None::<bool>));
    let (notify_tx, notify_rx) = mpsc::channel::<HostNotify>();
    let (launch_tx, launch_rx) = mpsc::channel::<UiLaunch>();

    // 若宿主原生面板当前活跃，则构建并推送最新视图快照。
    let push_native_view = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        move || {
            let mut g = shared.lock().unwrap();
            if g.native.active {
                let view = native_view::build_panel_view(&mut g, now_epoch_secs());
                let _ = notify_tx.send(HostNotify::RenderPanel(view));
            }
        }
    };

    // 可重置单次定时器：2.4 秒后自动隐藏 Toast（未创建 Slint 窗口时仅更新原生面板视图）
    let show_toast = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let push_native = push_native_view.clone();
        move |msg: String| {
            {
                let mut g = shared.lock().unwrap();
                g.native.toast_seq = g.native.toast_seq.saturating_add(1);
                g.native.toast_message = msg.clone();
            }
            push_native();
            if let Some(ui_weak) = ui_slot.lock().unwrap().clone() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = ui_weak.upgrade() {
                        win.set_toast_text(SharedString::from(msg));
                        win.set_toast_visible(true);
                        let w2 = win.as_weak();
                        TOAST_TIMER.with(|t| {
                            t.start(TimerMode::SingleShot, Duration::from_millis(2400), move || {
                                if let Some(w) = w2.upgrade() {
                                    w.set_toast_visible(false);
                                }
                            });
                        });
                    }
                });
            }
        }
    };

    let set_busy_state = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let push_native = push_native_view.clone();
        move |busy: bool| {
            {
                let mut g = shared.lock().unwrap();
                g.native.busy = busy;
            }
            push_native();
            if let Some(ui_weak) = ui_slot.lock().unwrap().clone() {
                set_busy(&ui_weak, busy);
            }
        }
    };

    // 刷新 UI 列表与拦截日志辅助闭包（未创建 Slint 窗口时跳过 Slint 事件循环调用）
    let sync_ui_list = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let push_native = push_native_view.clone();
        move || {
            push_native();
            let Some(ui_weak) = ui_slot.lock().unwrap().clone() else {
                return;
            };
            let (items, log_items, allow_mins, mon_active, total_blocked, filter_name) = {
                let guard = shared.lock().unwrap();
                let now = now_epoch_secs();
                let list: Vec<AppRuleItem> = guard
                    .store
                    .apps
                    .iter()
                    .map(|app| to_ui_item(app, now, guard.logs.count_for_app(&app.id)))
                    .collect();
                let filter_id = guard.log_filter_app_id.as_str();
                let logs: Vec<BlockedLogItem> = guard
                    .logs
                    .records
                    .iter()
                    .filter(|r| filter_id.is_empty() || r.app_id == filter_id)
                    .take(200)
                    .map(to_ui_log_item)
                    .collect();
                let filter_label = if filter_id.is_empty() {
                    String::new()
                } else {
                    guard
                        .store
                        .apps
                        .iter()
                        .find(|a| a.id == filter_id)
                        .map(|a| a.name.clone())
                        .unwrap_or_else(|| filter_id.to_string())
                };
                (
                    list,
                    logs,
                    guard.config.default_allow_minutes as i32,
                    guard.monitor.is_active(),
                    guard.logs.total_count() as i32,
                    filter_label,
                )
            };
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(win) = ui_weak.upgrade() {
                    win.set_default_allow_minutes(allow_mins);
                    win.set_rules(ModelRc::new(VecModel::from(items)));
                    win.set_blocked_logs(ModelRc::new(VecModel::from(log_items)));
                    win.set_monitoring_active(mon_active);
                    win.set_total_blocked_count(total_blocked);
                    win.set_log_filter_name(SharedString::from(filter_name));
                }
            });
        }
    };

    // 统一业务动作闭包：原生面板（纯 Headless）与 Slint 窗口共享，无需提前初始化 Slint
    let do_browse_exe = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let push_native = push_native_view.clone();
        move || {
            let ui_slot = Arc::clone(&ui_slot);
            let shared = Arc::clone(&shared);
            let push_native = push_native.clone();
            thread::spawn(move || {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("可执行文件", &["exe"])
                    .pick_file()
                {
                    let p = path.display().to_string();
                    {
                        let mut g = shared.lock().unwrap();
                        g.native.patch_seq = g.native.patch_seq.saturating_add(1);
                        g.native.patch_values.clear();
                        g.native.patch_values.insert("exe_path".into(), p.clone());
                    }
                    push_native();
                    if let Some(ui_weak) = ui_slot.lock().unwrap().clone() {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ui_weak.upgrade() {
                                win.set_input_exe_path(SharedString::from(p));
                            }
                        });
                    }
                }
            });
        }
    };

    let do_add_rule = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move |exe_path: String, repo: String, version: String| {
            let exe = exe_path.trim().trim_matches('"').to_string();
            let repo_str = repo.trim().to_string();
            let ver_str = version.trim().to_string();
            if exe.is_empty() {
                return;
            }
            let ui_slot = Arc::clone(&ui_slot);
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let path = PathBuf::from(&exe);
                let name = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("app.exe")
                    .to_string();
                let id = make_app_id(&exe);
                let (group, include_inbound) = {
                    let g = shared.lock().unwrap();
                    (g.config.rule_group_name.clone(), g.config.block_inbound_too)
                };
                let rule_name = make_rule_name(&group, &id);

                let op = FirewallOp::Block {
                    group,
                    rule_name: rule_name.clone(),
                    program: exe.clone(),
                    include_inbound,
                };

                match firewall::run_elevated(&op) {
                    Ok(_) => {
                        {
                            let mut g = shared.lock().unwrap();
                            let normalized_repo = github::normalize_repo(&repo_str).unwrap_or_default();
                            if let Some(existing) = g.store.apps.iter_mut().find(|a| a.id == id) {
                                existing.state = RuleState::Blocked;
                                existing.allow_started_at = None;
                                existing.allow_until = None;
                                if !normalized_repo.is_empty() {
                                    existing.github_repo = normalized_repo;
                                }
                                if !ver_str.is_empty() {
                                    existing.current_version = ver_str;
                                }
                            } else {
                                g.store.apps.push(ManagedApp {
                                    id,
                                    name: name.clone(),
                                    exe_path: exe,
                                    rule_name,
                                    state: RuleState::Blocked,
                                    allow_started_at: None,
                                    allow_until: None,
                                    github_repo: normalized_repo,
                                    current_version: ver_str,
                                    latest_version: String::new(),
                                    release_url: String::new(),
                                    last_checked_at: None,
                                });
                            }
                            let _ = save_store(g.data_dir.as_ref(), &g.store);
                        }
                        let _ = notify_tx.send(HostNotify::RefreshSlots);
                        {
                            let mut g = shared.lock().unwrap();
                            g.native.patch_seq = g.native.patch_seq.saturating_add(1);
                            g.native.patch_values.clear();
                            g.native.patch_values.insert("exe_path".into(), String::new());
                            g.native.patch_values.insert("github_repo".into(), String::new());
                            g.native.patch_values.insert("current_version".into(), String::new());
                        }
                        sync_ui();
                        if let Some(ui_weak) = ui_slot.lock().unwrap().clone() {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = ui_weak.upgrade() {
                                    win.set_input_exe_path(SharedString::new());
                                    win.set_input_github_repo(SharedString::new());
                                    win.set_input_current_version(SharedString::new());
                                }
                            });
                        }
                        toast(format!("已阻止 {name} 联网"));
                    }
                    Err(e) => toast(format!("断网失败: {e}")),
                }
                busy(false);
            });
        }
    };

    let do_temp_allow = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move |id: String| {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let target = {
                    let g = shared.lock().unwrap();
                    g.store.apps.iter().find(|a| a.id == id).map(|a| {
                        (
                            a.name.clone(),
                            a.rule_name.clone(),
                            g.config.rule_group_name.clone(),
                            g.config.default_allow_minutes,
                        )
                    })
                };
                if let Some((name, rule_name, group, mins)) = target {
                    let op = FirewallOp::TempAllow { group, rule_name };
                    match firewall::run_elevated(&op) {
                        Ok(_) => {
                            let now = now_epoch_secs();
                            {
                                let mut g = shared.lock().unwrap();
                                if let Some(app) = g.store.apps.iter_mut().find(|a| a.id == id) {
                                    app.state = RuleState::TempAllowed;
                                    app.allow_started_at = Some(now);
                                    app.allow_until = Some(now + (mins as u64) * 60);
                                }
                                let _ = save_store(g.data_dir.as_ref(), &g.store);
                            }
                            let _ = notify_tx.send(HostNotify::RefreshSlots);
                            sync_ui();
                            toast(format!("已临时放行 {name}（{mins} 分钟后自动重锁）"));
                        }
                        Err(e) => toast(format!("放行失败: {e}")),
                    }
                }
                busy(false);
            });
        }
    };

    let do_relock_rule = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move |id: String| {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let target = {
                    let g = shared.lock().unwrap();
                    g.store.apps.iter().find(|a| a.id == id).map(|a| {
                        (a.name.clone(), a.rule_name.clone(), g.config.rule_group_name.clone())
                    })
                };
                if let Some((name, rule_name, group)) = target {
                    let op = FirewallOp::Relock { group, rule_name };
                    match firewall::run_elevated(&op) {
                        Ok(_) => {
                            {
                                let mut g = shared.lock().unwrap();
                                if let Some(app) = g.store.apps.iter_mut().find(|a| a.id == id) {
                                    app.state = RuleState::Blocked;
                                    app.allow_started_at = None;
                                    app.allow_until = None;
                                }
                                let _ = save_store(g.data_dir.as_ref(), &g.store);
                            }
                            let _ = notify_tx.send(HostNotify::RefreshSlots);
                            sync_ui();
                            toast(format!("已重新锁定 {name}"));
                        }
                        Err(e) => toast(format!("重锁失败: {e}")),
                    }
                }
                busy(false);
            });
        }
    };

    let do_relock_all = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move || {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                match relock_all_active(&shared, &notify_tx) {
                    Ok(0) => toast("当前没有处于临时放行状态的程序".to_string()),
                    Ok(n) => {
                        sync_ui();
                        toast(format!("已全部重锁 {n} 个程序"));
                    }
                    Err(e) => toast(format!("批量重锁失败: {e}")),
                }
                busy(false);
            });
        }
    };

    let do_remove_rule = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move |id: String| {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let target = {
                    let g = shared.lock().unwrap();
                    g.store.apps.iter().find(|a| a.id == id).map(|a| {
                        (a.name.clone(), a.rule_name.clone(), g.config.rule_group_name.clone())
                    })
                };
                if let Some((name, rule_name, group)) = target {
                    let op = FirewallOp::Remove { group, rule_name };
                    match firewall::run_elevated(&op) {
                        Ok(_) => {
                            {
                                let mut g = shared.lock().unwrap();
                                g.store.apps.retain(|a| a.id != id);
                                let _ = save_store(g.data_dir.as_ref(), &g.store);
                            }
                            let _ = notify_tx.send(HostNotify::RefreshSlots);
                            sync_ui();
                            toast(format!("已移除 {name} 的防火墙托管规则"));
                        }
                        Err(e) => toast(format!("移除失败: {e}")),
                    }
                }
                busy(false);
            });
        }
    };

    let do_check_update = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move |id: String| {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let msg = check_single_github_update(&shared, &notify_tx, &id);
                sync_ui();
                toast(msg);
                busy(false);
            });
        }
    };

    let do_check_all_updates = {
        let shared = Arc::clone(&shared);
        let notify_tx = notify_tx.clone();
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move || {
            let shared = Arc::clone(&shared);
            let notify_tx = notify_tx.clone();
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let ids: Vec<String> = {
                    let g = shared.lock().unwrap();
                    g.store
                        .apps
                        .iter()
                        .filter(|a| !a.github_repo.is_empty())
                        .map(|a| a.id.clone())
                        .collect()
                };
                if ids.is_empty() {
                    toast("暂无绑定 GitHub 仓库的程序".to_string());
                } else {
                    for id in &ids {
                        let _ = check_single_github_update(&shared, &notify_tx, id);
                    }
                    sync_ui();
                    toast(format!("已完成 {} 个开源项目的更新检查", ids.len()));
                }
                busy(false);
            });
        }
    };

    let do_toggle_monitor = {
        let shared = Arc::clone(&shared);
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        let busy = set_busy_state.clone();
        move || {
            let shared = Arc::clone(&shared);
            let sync_ui = sync_ui.clone();
            let toast = toast.clone();
            let busy = busy.clone();

            busy(true);
            thread::spawn(move || {
                let is_active = shared.lock().unwrap().monitor.is_active();
                if is_active {
                    shared.lock().unwrap().monitor.stop();
                    sync_ui();
                    toast("已停止后台请求监控".to_string());
                } else {
                    // 提权启动放在独立 Controller 中，避免在等待 UAC 时长时间持有全局锁
                    let mut starter = MonitorController::default();
                    match starter.start() {
                        Ok(msg) => {
                            {
                                let mut g = shared.lock().unwrap();
                                g.monitor = starter;
                            }
                            sync_ui();
                            toast(format!("{msg}（仅记录静界已禁网程序）"));
                        }
                        Err(e) => {
                            sync_ui();
                            toast(format!("启动监控失败: {e}"));
                        }
                    }
                }
                busy(false);
            });
        }
    };

    let do_view_app_logs = {
        let ui_slot = Arc::clone(&ui_slot);
        let shared = Arc::clone(&shared);
        let sync_ui = sync_ui_list.clone();
        move |id: String| {
            {
                let mut g = shared.lock().unwrap();
                g.log_filter_app_id = id;
                g.native.tab = 1;
            }
            sync_ui();
            if let Some(ui_weak) = ui_slot.lock().unwrap().clone() {
                let _ = slint::invoke_from_event_loop(move || {
                    if let Some(win) = ui_weak.upgrade() {
                        win.set_active_tab(1);
                    }
                });
            }
        }
    };

    let do_clear_log_filter = {
        let shared = Arc::clone(&shared);
        let sync_ui = sync_ui_list.clone();
        move || {
            {
                let mut g = shared.lock().unwrap();
                g.log_filter_app_id.clear();
            }
            sync_ui();
        }
    };

    let do_clear_logs = {
        let shared = Arc::clone(&shared);
        let sync_ui = sync_ui_list.clone();
        let toast = show_toast.clone();
        move || {
            let cleared_scope = {
                let mut g = shared.lock().unwrap();
                let filter_id = g.log_filter_app_id.clone();
                if filter_id.is_empty() {
                    g.logs.clear();
                    let _ = save_logs(g.data_dir.as_ref(), &g.logs);
                    "已清空全部拦截记录".to_string()
                } else {
                    g.logs.clear_for_app(&filter_id);
                    let _ = save_logs(g.data_dir.as_ref(), &g.logs);
                    "已清空当前程序的拦截记录".to_string()
                }
            };
            sync_ui();
            toast(cleared_scope);
        }
    };

    // 启动时自动重锁已过期的临时放行
    {
        let shared_boot = Arc::clone(&shared);
        let notify_boot = notify_tx.clone();
        let sync_boot = sync_ui_list.clone();
        thread::spawn(move || {
            relock_expired_rules(&shared_boot, &notify_boot, false);
            sync_boot();
        });
    }

    // 后台 IPC 与定时调度线程（在创建 Slint 窗口前启动；原生面板模式全程 Headless）
    let ui_slot_ipc = Arc::clone(&ui_slot);
    let latest_dark_ipc = Arc::clone(&latest_dark);
    let shared_ipc = Arc::clone(&shared);
    let sync_ipc = sync_ui_list.clone();
    let notify_tx_ipc = notify_tx.clone();
    let launch_tx_ipc = launch_tx.clone();
    let act_browse = do_browse_exe.clone();
    let act_add = do_add_rule.clone();
    let act_temp = do_temp_allow.clone();
    let act_relock = do_relock_rule.clone();
    let act_relock_all = do_relock_all.clone();
    let act_remove = do_remove_rule.clone();
    let act_check = do_check_update.clone();
    let act_check_all = do_check_all_updates.clone();
    let act_monitor = do_toggle_monitor.clone();
    let act_view_logs = do_view_app_logs.clone();
    let act_clear_filter = do_clear_log_filter.clone();
    let act_clear_logs = do_clear_logs.clone();

    thread::spawn(move || {
        let mut revision = initial_revision;
        let mut last_tick = Instant::now();
        let mut temp_slot_active = false;

        // 首次上报管理入口插槽
        let _ = push_slots(&mut client, &shared_ipc, &mut temp_slot_active);

        loop {
            while let Ok(evt) = notify_rx.try_recv() {
                match evt {
                    HostNotify::Overlay(overlay) => {
                        let _ = client.notify(rpc::PANEL_OVERLAY, json!(overlay));
                    }
                    HostNotify::RenderPanel(view) => {
                        let _ = client.notify(rpc::PANEL_RENDER, json!(view));
                    }
                    HostNotify::RefreshSlots => {
                        let _ = push_slots(&mut client, &shared_ipc, &mut temp_slot_active);
                    }
                    HostNotify::StandaloneClosed => {
                        let _ = client.notify(rpc::PANEL_STANDALONE_CLOSED, json!({}));
                    }
                    HostNotify::PushNotice { title, detail } => {
                        let _ = client.notify(
                            SLOT_UPSERT,
                            json!(SlotUpdate {
                                address: SlotAddress {
                                    slot_id: "update_notice".into(),
                                    item_id: "main".into(),
                                },
                                content: SlotContent::Notice {
                                    title: preview(&title, 64),
                                    detail: preview(&detail, 192),
                                },
                                reaction: None,
                            }),
                        );
                    }
                }
            }

            // 每秒检查临时放行倒计时 & 拉取禁网程序拦截日志
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                let had_temp = {
                    let g = shared_ipc.lock().unwrap();
                    g.store.apps.iter().any(|a| a.state == RuleState::TempAllowed)
                };
                if had_temp {
                    let expired = relock_expired_rules(&shared_ipc, &notify_tx_ipc, true);
                    let _ = push_slots(&mut client, &shared_ipc, &mut temp_slot_active);
                    if expired || temp_slot_active {
                        sync_ipc();
                    }
                }

                if poll_blocked_requests(&shared_ipc, &notify_tx_ipc) {
                    sync_ipc();
                }
            }

            let frame = match client.receive(Duration::from_millis(60)) {
                Err(e) if matches!(e.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                    continue;
                }
                Ok(frame) => frame,
                Err(_) => {
                    let _ = launch_tx_ipc.send(UiLaunch::Shutdown);
                    if ui_slot_ipc.lock().unwrap().is_some() {
                        let _ = slint::quit_event_loop();
                    }
                    break;
                }
            };

            let Message::Call(msg) = frame else {
                continue;
            };

            match msg.method.as_str() {
                rpc::PING => {
                    if let Some(id) = msg.id {
                        let _ = client.reply(id, Value::Null);
                    }
                }
                rpc::SHUTDOWN => {
                    if let Ok(mut g) = shared_ipc.lock() {
                        g.monitor.stop();
                    }
                    if let Some(id) = msg.id {
                        let _ = client.reply(id, Value::Null);
                    }
                    let _ = launch_tx_ipc.send(UiLaunch::Shutdown);
                    if let Some(ui_w) = current_window(&ui_slot_ipc) {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ui_w.upgrade() {
                                EMBED_CTRL.with(|c| c.borrow().detach(&win));
                            }
                            let _ = slint::quit_event_loop();
                        });
                    }
                    break;
                }
                rpc::CONFIG_APPLY => {
                    let parsed: Result<PluginConfig, _> = serde_json::from_value(msg.params);
                    match parsed {
                        Ok(cfg) => {
                            if cfg.revision > revision {
                                match NetGuardConfig::from_plugin_config(&cfg) {
                                    Ok(new_cfg) => {
                                        revision = cfg.revision;
                                        {
                                            let mut g = shared_ipc.lock().unwrap();
                                            g.config = new_cfg;
                                        }
                                        sync_ipc();
                                        let _ = push_slots(&mut client, &shared_ipc, &mut temp_slot_active);
                                        if let Some(id) = msg.id {
                                            let _ = client.reply(id, Value::Null);
                                        }
                                    }
                                    Err(err) => {
                                        if let Some(id) = msg.id {
                                            let _ = client.reject(id, -32602, &err.to_string());
                                        }
                                    }
                                }
                            } else if let Some(id) = msg.id {
                                let _ = client.reply(id, Value::Null);
                            }
                        }
                        Err(err) => {
                            if let Some(id) = msg.id {
                                let _ = client.reject(id, -32602, &format!("invalid config: {err}"));
                            }
                        }
                    }
                }
                rpc::PANEL_MOUNT => {
                    if let Ok(req) = serde_json::from_value::<rpc::PanelMount>(msg.params) {
                        let view = {
                            let mut g = shared_ipc.lock().unwrap();
                            g.native.active = req.active;
                            req.active.then(|| native_view::build_panel_view(&mut g, now_epoch_secs()))
                        };
                        if let Some(view) = view {
                            let _ = client.notify(rpc::PANEL_RENDER, json!(view));
                        }
                    }
                }
                rpc::PANEL_EVENT => {
                    if let Ok(ev) = serde_json::from_value::<rpc::PanelEvent>(msg.params) {
                        if ev.valid() {
                            match ev.action.as_str() {
                                "tab_rules" | "tab_logs" => {
                                    let next_tab = if ev.action == "tab_logs" { 1 } else { 0 };
                                    let view = {
                                        let mut g = shared_ipc.lock().unwrap();
                                        g.native.tab = next_tab;
                                        g.native.active.then(|| native_view::build_panel_view(&mut g, now_epoch_secs()))
                                    };
                                    if let Some(view) = view {
                                        let _ = client.notify(rpc::PANEL_RENDER, json!(view));
                                    }
                                }
                                "open_release" => {
                                    let url = {
                                        let g = shared_ipc.lock().unwrap();
                                        g.store
                                            .apps
                                            .iter()
                                            .find(|a| a.id == ev.target_id)
                                            .map(|a| a.release_url.clone())
                                            .unwrap_or_default()
                                    };
                                    if url.starts_with("https://") || url.starts_with("http://") {
                                        let _ = open_url_in_browser(&url);
                                    }
                                }
                                "browse_exe" => act_browse(),
                                "add_rule" => {
                                    let exe = ev.inputs.get("exe_path").cloned().unwrap_or_default();
                                    let repo = ev.inputs.get("github_repo").cloned().unwrap_or_default();
                                    let ver = ev.inputs.get("current_version").cloned().unwrap_or_default();
                                    act_add(exe, repo, ver);
                                }
                                "temp_allow" => act_temp(ev.target_id),
                                "relock_rule" => act_relock(ev.target_id),
                                "relock_all" => act_relock_all(),
                                "remove_rule" => act_remove(ev.target_id),
                                "check_update" => act_check(ev.target_id),
                                "check_all_updates" => act_check_all(),
                                "toggle_monitor" => act_monitor(),
                                "view_app_logs" => act_view_logs(ev.target_id),
                                "clear_log_filter" => act_clear_filter(),
                                "clear_logs" => act_clear_logs(),
                                _ => {}
                            }
                        }
                    }
                }
                rpc::PANEL_OPEN_STANDALONE => {
                    let anchor = shared_ipc.lock().ok().and_then(|g| g.anchor.clone());
                    if let Some(ui_w) = current_window(&ui_slot_ipc) {
                        sync_ipc();
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = ui_w.upgrade() {
                                EMBED_CTRL.with(|c| c.borrow().detach(&win));
                                win.set_embedded(false);
                                if let Some(a) = anchor {
                                    position_near_anchor(&win, &a);
                                }
                                lumi_sdk::apply_panel_surface!(win, false);
                                let _ = win.show();
                            }
                        });
                    } else {
                        let _ = launch_tx_ipc.send(UiLaunch::OpenStandalone(anchor));
                    }
                }
                rpc::PANEL_EMBED => {
                    if let Ok(req) = serde_json::from_value::<rpc::PanelEmbed>(msg.params) {
                        if let Some(ui_w) = current_window(&ui_slot_ipc) {
                            sync_ipc();
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = ui_w.upgrade() {
                                    if req.visible && req.parent_hwnd != 0 {
                                        win.set_dark_mode(req.dark_mode);
                                        win.set_accent_index(req.accent_index.clamp(0, 3));
                                        win.set_embedded(true);
                                        lumi_sdk::apply_panel_surface!(win, true);
                                        EMBED_CTRL.with(|c| {
                                            c.borrow().attach(&win, req, move |win| win.set_embedded(false));
                                        });
                                    } else {
                                        win.set_embedded(false);
                                        EMBED_CTRL.with(|c| c.borrow().detach(&win));
                                    }
                                }
                            });
                        } else if req.visible && req.parent_hwnd != 0 {
                            let _ = launch_tx_ipc.send(UiLaunch::Embed(req));
                        }
                    }
                }
                rpc::SIDECAR_ANCHOR => {
                    let anchor: Option<AnchorPayload> = serde_json::from_value(msg.params).ok().flatten();
                    if let Ok(mut g) = shared_ipc.lock() {
                        g.anchor = anchor.clone();
                    }
                    if let Some(a) = anchor {
                        if let Some(ui_w) = current_window(&ui_slot_ipc) {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = ui_w.upgrade() {
                                    let is_emb = EMBED_CTRL.with(|c| c.borrow().is_embedded());
                                    if !is_emb && win.window().is_visible() {
                                        position_near_anchor(&win, &a);
                                    }
                                }
                            });
                        }
                    }
                }
                lumi_sdk::surface::CHANGED => {
                    let changes = lumi_sdk::surface::CURRENT.accept(msg.params);
                    if let Some(weak) = current_window(&ui_slot_ipc) {
                        let _ = slint::invoke_from_event_loop(move || {
                            if let Some(win) = weak.upgrade().filter(|w| changes.affects(w.get_embedded())) {
                                lumi_sdk::apply_panel_surface!(win, win.get_embedded());
                            }
                        });
                    }
                }
                rpc::THEME_CHANGED => {
                    if let Ok(theme) = serde_json::from_value::<ThemeChangedPayload>(msg.params) {
                        *latest_dark_ipc.lock().unwrap() = Some(!theme.light);
                        if let Some(ui_w) = current_window(&ui_slot_ipc) {
                            let _ = slint::invoke_from_event_loop(move || {
                                if let Some(win) = ui_w.upgrade() {
                                    win.set_dark_mode(!theme.light);
                                }
                            });
                        }
                    }
                }
                ACTION_INVOKE => {
                    let act: Result<SlotAction, _> = serde_json::from_value(msg.params);
                    match act {
                        Ok(action) => match action.action.as_str() {
                            "open_panel" => {
                                let anchor = shared_ipc.lock().ok().and_then(|g| g.anchor.clone());
                                if let Some(ui_w) = current_window(&ui_slot_ipc) {
                                    sync_ipc();
                                    let _ = slint::invoke_from_event_loop(move || {
                                        if let Some(win) = ui_w.upgrade() {
                                            let brought_host = EMBED_CTRL.with(|c| c.borrow().bring_host_to_front());
                                            if !brought_host {
                                                win.set_embedded(false);
                                                EMBED_CTRL.with(|c| c.borrow().detach(&win));
                                                if let Some(a) = anchor {
                                                    position_near_anchor(&win, &a);
                                                }
                                                lumi_sdk::apply_panel_surface!(win, false);
                                                let _ = win.show();
                                            }
                                        }
                                    });
                                } else {
                                    let _ = launch_tx_ipc.send(UiLaunch::OpenPanel(anchor));
                                }
                                if let Some(id) = msg.id {
                                    let _ = client.reply(id, Value::Null);
                                }
                            }
                            "relock_all" => {
                                let s = Arc::clone(&shared_ipc);
                                let tx = notify_tx_ipc.clone();
                                let sy = sync_ipc.clone();
                                thread::spawn(move || {
                                    let _ = relock_all_active(&s, &tx);
                                    sy();
                                });
                                if let Some(id) = msg.id {
                                    let _ = client.reply(id, Value::Null);
                                }
                            }
                            _ => {
                                if let Some(id) = msg.id {
                                    let _ = client.reject(id, -32602, "unknown action");
                                }
                            }
                        },
                        Err(err) => {
                            if let Some(id) = msg.id {
                                let _ = client.reject(id, -32602, &format!("invalid action: {err}"));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    });

    // 主线程在收到显式打开独立窗/嵌入面板指令前保持纯 Headless 阻塞，绝不创建 Slint 窗口。
    let first_launch = match launch_rx.recv() {
        Ok(UiLaunch::Shutdown) | Err(_) => return Ok(()),
        Ok(cmd) => cmd,
    };

    let ui = NetGuardWindow::new()
        .map_err(|e| io::Error::other(format!("创建窗口失败: {e}")))?;
    ui.set_default_allow_minutes(shared.lock().unwrap().config.default_allow_minutes as i32);
    if let Some(dark) = *latest_dark.lock().unwrap() {
        ui.set_dark_mode(dark);
    }

    // 拦截关闭事件仅隐藏窗口并通知宿主启动闲置回收倒计时
    {
        let ui_weak_close = ui.as_weak();
        let notify_close = notify_tx.clone();
        ui.window().on_close_requested(move || {
            if let Some(win) = ui_weak_close.upgrade() {
                let was_standalone = !win.get_embedded();
                EMBED_CTRL.with(|c| c.borrow().detach(&win));
                if was_standalone {
                    let _ = notify_close.send(HostNotify::StandaloneClosed);
                }
            }
            CloseRequestResponse::HideWindow
        });
    }

    // 自定义无边框标题栏拖动与关闭按钮
    {
        let ui_weak = ui.as_weak();
        ui.on_drag_window(move || {
            if let Some(win) = ui_weak.upgrade() {
                let is_emb = EMBED_CTRL.with(|c| c.borrow().is_embedded());
                if !is_emb {
                    embed::start_window_drag(&win);
                }
            }
        });
    }
    {
        let ui_weak = ui.as_weak();
        let notify_close = notify_tx.clone();
        ui.on_close_standalone(move || {
            if let Some(win) = ui_weak.upgrade() {
                let _ = win.hide();
                let _ = notify_close.send(HostNotify::StandaloneClosed);
            }
        });
    }

    // 仅嵌入时才上报，脱离窗口后仍发关闭通知，防止宿主一直等待。
    {
        let overlay_tx = notify_tx.clone();
        let panel = ui.as_weak();
        let busy_shared = Arc::clone(&shared);
        let busy_push_native = push_native_view.clone();
        let sequence = std::cell::Cell::new(0u64);
        let active_overlay = std::cell::Cell::new(None);
        ui.on_report_busy(move |busy| {
            {
                let mut g = busy_shared.lock().unwrap();
                g.native.busy = busy;
            }
            busy_push_native();
            if busy && panel.upgrade().is_some_and(|win| win.get_embedded()) {
                sequence.set(sequence.get() + 1);
                active_overlay.set(Some(sequence.get()));
                let _ = overlay_tx.send(HostNotify::Overlay(rpc::PanelOverlay {
                    token: sequence.get(),
                    kind: rpc::OverlayKind::Loading,
                    message: "正在处理应用规则…".into(),
                }));
            } else if !busy {
                let Some(token) = active_overlay.take() else { return };
                let _ = overlay_tx.send(HostNotify::Overlay(rpc::PanelOverlay {
                    token,
                    kind: rpc::OverlayKind::Close,
                    message: String::new(),
                }));
            }
        });
    }

    // 绑定 Slint UI 回调至共享业务动作
    ui.on_browse_exe(do_browse_exe);
    ui.on_add_rule(move |exe, repo, ver| do_add_rule(exe.into(), repo.into(), ver.into()));
    ui.on_temp_allow(move |id| do_temp_allow(id.into()));
    ui.on_relock_rule(move |id| do_relock_rule(id.into()));
    ui.on_relock_all(do_relock_all);
    ui.on_remove_rule(move |id| do_remove_rule(id.into()));
    ui.on_check_update(move |id| do_check_update(id.into()));
    ui.on_check_all_updates(do_check_all_updates);
    ui.on_open_release_url(move |url| {
        let u = url.to_string();
        if u.starts_with("https://") || u.starts_with("http://") {
            let _ = open_url_in_browser(&u);
        }
    });
    ui.on_toggle_monitor(do_toggle_monitor);
    ui.on_view_app_logs(move |id| do_view_app_logs(id.into()));
    ui.on_clear_log_filter(do_clear_log_filter);
    ui.on_clear_logs(do_clear_logs);

    *ui_slot.lock().unwrap() = Some(ui.as_weak());
    sync_ui_list();

    match first_launch {
        UiLaunch::OpenStandalone(anchor) | UiLaunch::OpenPanel(anchor) => {
            ui.set_embedded(false);
            if let Some(a) = anchor {
                position_near_anchor(&ui, &a);
            }
            lumi_sdk::apply_panel_surface!(ui, false);
            let _ = ui.show();
        }
        UiLaunch::Embed(req) => {
            ui.set_dark_mode(req.dark_mode);
            ui.set_accent_index(req.accent_index.clamp(0, 3));
            if req.visible && req.parent_hwnd != 0 {
                ui.set_embedded(true);
                lumi_sdk::apply_panel_surface!(ui, true);
                EMBED_CTRL.with(|c| {
                    c.borrow().attach(&ui, req, move |win| win.set_embedded(false));
                });
            }
        }
        UiLaunch::Shutdown => return Ok(()),
    }

    slint::run_event_loop_until_quit()
        .map_err(|e| io::Error::other(format!("事件循环异常: {e}")))
}

fn push_slots(
    client: &mut Client,
    shared: &Arc<Mutex<SharedState>>,
    temp_slot_active: &mut bool,
) -> io::Result<()> {
    let (total_count, blocked_count, active_temp) = {
        let g = shared.lock().unwrap();
        let now = now_epoch_secs();
        let total = g.store.apps.len();
        let blocked = g.store.apps.iter().filter(|a| a.state == RuleState::Blocked).count();
        let temp = g
            .store
            .apps
            .iter()
            .filter_map(|a| {
                let rem = a.remaining_seconds(now)?;
                let total_secs = a
                    .allow_until
                    .zip(a.allow_started_at)
                    .map(|(u, s)| u.saturating_sub(s).max(1))
                    .unwrap_or(300);
                Some((a.name.clone(), rem, total_secs))
            })
            .min_by_key(|(_, rem, _)| *rem);
        (total, blocked, temp)
    };

    // 1. 持续发布管理入口卡片（供设置中心侧边栏 & 灵动岛网格触发 open_panel）
    let detail = if total_count == 0 {
        "点击打开面板添加需要断网的开源软件".to_string()
    } else {
        format!("共托管 {total_count} 个程序 · 已断网 {blocked_count} 个")
    };
    client.notify(
        SLOT_UPSERT,
        json!(SlotUpdate {
            address: SlotAddress {
                slot_id: "manager_entry".into(),
                item_id: "main".into(),
            },
            content: SlotContent::Status {
                title: preview("静界", 64),
                detail: preview(&detail, 192),
            },
            reaction: None,
        }),
    )?;

    // 2. 若有正在临时放行的程序，推送进度条到灵动岛；否则撤回
    if let Some((name, rem, total_secs)) = active_temp {
        let frac = (rem as f32 / total_secs as f32).clamp(0.0, 1.0);
        let mm = rem / 60;
        let ss = rem % 60;
        client.notify(
            SLOT_UPSERT,
            json!(SlotUpdate {
                address: SlotAddress {
                    slot_id: "temp_allow".into(),
                    item_id: "main".into(),
                },
                content: SlotContent::Progress {
                    title: preview(&format!("放行中 · {name}"), 64),
                    detail: preview(&format!("剩余 {mm:02}:{ss:02} 后自动重锁"), 192),
                    fraction: frac,
                },
                reaction: None,
            }),
        )?;
        *temp_slot_active = true;
    } else if *temp_slot_active {
        client.notify(
            SLOT_REMOVE,
            json!(SlotAddress {
                slot_id: "temp_allow".into(),
                item_id: "main".into(),
            }),
        )?;
        *temp_slot_active = false;
    }

    Ok(())
}

fn relock_expired_rules(
    shared: &Arc<Mutex<SharedState>>,
    notify_tx: &Sender<HostNotify>,
    emit_notice: bool,
) -> bool {
    let now = now_epoch_secs();
    let (group, expired_rules, expired_names) = {
        let g = shared.lock().unwrap();
        if !emit_notice && !g.config.auto_relock_on_start {
            return false;
        }
        let mut rules = Vec::new();
        let mut names = Vec::new();
        for app in &g.store.apps {
            if app.state == RuleState::TempAllowed
                && app.allow_until.map(|u| now >= u).unwrap_or(true) {
                    rules.push(app.rule_name.clone());
                    names.push(app.name.clone());
                }
        }
        (g.config.rule_group_name.clone(), rules, names)
    };

    if expired_rules.is_empty() {
        return false;
    }

    let op = FirewallOp::BatchRelock {
        group,
        rule_names: expired_rules.clone(),
    };
    if firewall::run_elevated(&op).is_ok() {
        {
            let mut g = shared.lock().unwrap();
            for app in &mut g.store.apps {
                if expired_rules.contains(&app.rule_name) {
                    app.state = RuleState::Blocked;
                    app.allow_started_at = None;
                    app.allow_until = None;
                }
            }
            let _ = save_store(g.data_dir.as_ref(), &g.store);
        }
        let _ = notify_tx.send(HostNotify::RefreshSlots);
        if emit_notice {
            let _ = notify_tx.send(HostNotify::PushNotice {
                title: "临时放行已结束".to_string(),
                detail: format!("已自动重锁：{}", expired_names.join("、")),
            });
        }
        return true;
    }
    false
}

fn relock_all_active(
    shared: &Arc<Mutex<SharedState>>,
    notify_tx: &Sender<HostNotify>,
) -> Result<usize, String> {
    let (group, rules) = {
        let g = shared.lock().unwrap();
        let list: Vec<String> = g
            .store
            .apps
            .iter()
            .filter(|a| a.state == RuleState::TempAllowed)
            .map(|a| a.rule_name.clone())
            .collect();
        (g.config.rule_group_name.clone(), list)
    };
    if rules.is_empty() {
        return Ok(0);
    }
    let count = rules.len();
    firewall::run_elevated(&FirewallOp::BatchRelock {
        group,
        rule_names: rules.clone(),
    })?;
    {
        let mut g = shared.lock().unwrap();
        for app in &mut g.store.apps {
            if rules.contains(&app.rule_name) {
                app.state = RuleState::Blocked;
                app.allow_started_at = None;
                app.allow_until = None;
            }
        }
        let _ = save_store(g.data_dir.as_ref(), &g.store);
    }
    let _ = notify_tx.send(HostNotify::RefreshSlots);
    Ok(count)
}

fn check_single_github_update(
    shared: &Arc<Mutex<SharedState>>,
    notify_tx: &Sender<HostNotify>,
    app_id: &str,
) -> String {
    let target = {
        let g = shared.lock().unwrap();
        g.store
            .apps
            .iter()
            .find(|a| a.id == app_id)
            .map(|a| (a.name.clone(), a.github_repo.clone(), a.current_version.clone()))
    };
    let Some((name, repo, cur_ver)) = target else {
        return "未找到目标程序".to_string();
    };
    if repo.is_empty() {
        return format!("{name} 未绑定 GitHub 仓库");
    }

    match github::fetch_latest_release(&repo) {
        Ok(info) => {
            let has_new = if cur_ver.is_empty() {
                false
            } else {
                storage::is_newer_version(&cur_ver, &info.tag_name)
            };
            {
                let mut g = shared.lock().unwrap();
                if let Some(app) = g.store.apps.iter_mut().find(|a| a.id == app_id) {
                    app.latest_version = info.tag_name.clone();
                    app.release_url = info.html_url.clone();
                    app.last_checked_at = Some(now_epoch_secs());
                }
                let _ = save_store(g.data_dir.as_ref(), &g.store);
            }
            if has_new {
                let _ = notify_tx.send(HostNotify::PushNotice {
                    title: format!("发现新版本 · {name}"),
                    detail: format!("GitHub 最新版本 {}（当前 {}）", info.tag_name, cur_ver),
                });
                format!("{name} 有新版本：{}", info.tag_name)
            } else {
                format!("{name} 最新版本：{}", info.tag_name)
            }
        }
        Err(e) => format!("{name} 检查更新失败: {e}"),
    }
}

/// 轮询提权监控助手的新事件，仅记录静界当前已禁网的程序，并按冷却时间推送灵动岛告警
fn poll_blocked_requests(
    shared: &Arc<Mutex<SharedState>>,
    notify_tx: &Sender<HostNotify>,
) -> bool {
    let mut dirty = false;
    let mut alerts: Vec<(String, String)> = Vec::new();

    {
        let mut g = shared.lock().unwrap();
        if !g.monitor.is_active() {
            return false;
        }
        let (events, helper_died) = g.monitor.poll_new_events();
        if helper_died {
            dirty = true;
        }

        if !events.is_empty() {
            let blocked_index: HashMap<String, (String, String, String)> = g
                .store
                .apps
                .iter()
                .filter(|a| a.state == RuleState::Blocked)
                .map(|a| {
                    (
                        normalize_exe_path(&a.exe_path),
                        (a.id.clone(), a.name.clone(), a.exe_path.clone()),
                    )
                })
                .collect();

            let alert_enabled = g.config.alert_on_blocked_request;
            let mut matched_any = false;
            let now = now_epoch_secs();

            for evt in &events {
                let norm = normalize_exe_path(&evt.exe_path);
                let Some((app_id, app_name, canonical_exe)) = blocked_index.get(&norm) else {
                    continue;
                };
                let rec = g.logs.record_event(app_id, app_name, canonical_exe, evt);
                matched_any = true;

                if alert_enabled {
                    let last = g.last_alert_at.get(app_id).copied().unwrap_or(0);
                    if now.saturating_sub(last) >= 30 {
                        g.last_alert_at.insert(app_id.clone(), now);
                        let target = if rec.domain.is_empty() {
                            format!("{}:{}", rec.dest_ip, rec.dest_port)
                        } else {
                            format!("{} ({}:{})", rec.domain, rec.dest_ip, rec.dest_port)
                        };
                        alerts.push((
                            format!("拦截后台请求 · {}", rec.app_name),
                            format!("试图访问 {} [{} {}]", target, rec.protocol, rec.direction),
                        ));
                    }
                }
            }

            if matched_any {
                let _ = save_logs(g.data_dir.as_ref(), &g.logs);
                dirty = true;
            }
        }
    }

    for (title, detail) in alerts {
        let _ = notify_tx.send(HostNotify::PushNotice { title, detail });
    }

    dirty
}

fn to_ui_item(app: &ManagedApp, now: u64, blocked_count: u32) -> AppRuleItem {
    let (status_text, is_temp) = match app.state {
        RuleState::Blocked => ("已断网".to_string(), false),
        RuleState::TempAllowed => {
            let rem = app.remaining_seconds(now).unwrap_or(0);
            (format!("放行中 {:02}:{:02}", rem / 60, rem % 60), true)
        }
    };
    let version_text = match (app.current_version.is_empty(), app.latest_version.is_empty()) {
        (true, true) => "未检查版本".to_string(),
        (false, true) => format!("当前 {}", app.current_version),
        (true, false) => format!("最新 {}", app.latest_version),
        (false, false) => format!("当前 {} / 最新 {}", app.current_version, app.latest_version),
    };
    AppRuleItem {
        id: SharedString::from(&app.id),
        name: SharedString::from(&app.name),
        exe_path: SharedString::from(&app.exe_path),
        status_text: SharedString::from(status_text),
        is_temp_allowed: is_temp,
        github_repo: SharedString::from(&app.github_repo),
        version_text: SharedString::from(version_text),
        has_update: app.has_update(),
        release_url: SharedString::from(&app.release_url),
        blocked_count: blocked_count as i32,
    }
}

fn to_ui_log_item(rec: &BlockedRequestRecord) -> BlockedLogItem {
    let target_text = if rec.domain.is_empty() {
        format!("{}:{}", rec.dest_ip, rec.dest_port)
    } else {
        format!("{}  ({}:{})", rec.domain, rec.dest_ip, rec.dest_port)
    };
    BlockedLogItem {
        app_id: SharedString::from(&rec.app_id),
        app_name: SharedString::from(&rec.app_name),
        exe_path: SharedString::from(&rec.exe_path),
        target_text: SharedString::from(target_text),
        proto_text: SharedString::from(format!("{} {}", rec.protocol, rec.direction)),
        time_text: SharedString::from(format_local_time(rec.last_seen)),
        count: rec.count as i32,
    }
}

fn set_busy(ui_weak: &slint::Weak<NetGuardWindow>, busy: bool) {
    let ui_weak = ui_weak.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(win) = ui_weak.upgrade() {
            win.set_busy(busy);
        }
    });
}

fn position_near_anchor(win: &NetGuardWindow, anchor: &AnchorPayload) {
    let [left, _top, right, bottom] = anchor.bounds;
    let center_x = (left + right) / 2;
    let win_w = 720;
    let x = (center_x - win_w / 2).max(16);
    let y = (bottom + 12).max(16);
    win.window().set_position(slint::PhysicalPosition::new(x, y));
}

fn open_url_in_browser(url: &str) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(0x0800_0000)
            .spawn()?;
    }
    #[cfg(not(windows))]
    {
        let _ = url;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_snapshot_releases_slot_before_refresh() {
        let slot: UiSlot = Arc::new(Mutex::new(Some(slint::Weak::default())));
        if let Some(_window) = current_window(&slot) {
            assert!(slot.try_lock().is_ok(), "刷新列表前必须释放窗口槽");
        } else {
            panic!("窗口槽未返回已有句柄");
        }
    }

    #[test]
    fn manifest_is_valid_and_parses_default_config() {
        let manifest: lumi_sdk::Manifest =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        let values = manifest.config_values(Default::default()).unwrap();
        let cfg = PluginConfig {
            schema_version: 1,
            revision: 1,
            values,
        };
        let parsed = NetGuardConfig::from_plugin_config(&cfg).unwrap();
        assert_eq!(parsed.default_allow_minutes, 5);
        assert!(parsed.auto_check_github);
        assert_eq!(parsed.rule_group_name, "Lumi-NetGuard");
    }

    #[test]
    fn version_comparison_works() {
        assert!(storage::is_newer_version("1.2.0", "v1.2.1"));
        assert!(storage::is_newer_version("v0.9.8", "1.0.0"));
        assert!(!storage::is_newer_version("v1.4.3", "1.4.3"));
        assert!(!storage::is_newer_version("2.0.0", "1.9.9"));
    }

    #[test]
    fn github_repo_normalization_works() {
        assert_eq!(
            github::normalize_repo("https://github.com/a1755252380/Lumi/"),
            Some("a1755252380/Lumi".to_string())
        );
        assert_eq!(
            github::normalize_repo("owner/repo"),
            Some("owner/repo".to_string())
        );
    }
}
