#![windows_subsystem = "windows"]

mod backup;
mod config;
mod login;
#[cfg(all(test, windows))]
mod panel_test;
mod platform;
mod registry;
mod report;
mod scheduler;
mod worker;
use worker::{Edit, Request};

use std::io;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use lumi_sdk::{
    data_plugin::preview,
    rpc::{self, Message},
    slots::{SlotAddress, SlotContent, SlotUpdate, ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT},
    Client,
};

fn slot_addr(slot_id: &str, item_id: &str) -> SlotAddress {
    SlotAddress {
        slot_id: slot_id.to_owned(),
        item_id: item_id.to_owned(),
    }
}
use serde_json::{json, Value};
use slint::{
    CloseRequestResponse, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel,
};

use crate::config::{LoginMode, RiskTier, StartupQueueFile, StartupSettings};
use crate::scheduler::{SchedulerControl, SchedulerEvent};

slint::include_modules!();

enum UiCommand {
    ShowManager,
    ShowStandalone,
    Feedback(String),
    History(String, Vec<report::Run>),
    PreviewTest(String),
    ExecuteTest,
    Rules(String),
    EmbedPanel(rpc::PanelEmbed),
    OverlayResult(rpc::OverlayResult),
    Detail(String, String, i32, i32),
    ApplySettings(StartupSettings),
    SurfaceChanged(lumi_sdk::surface::Changes),
    ThemeChanged(bool),
    Login,
    ShellUnavailable,
    DesktopVisible,
    // None 专用于手动演练，绕过登录时机限制。
    StartQueue(Option<LoginMode>),
    Init,
    Updated(StartupQueueFile, String, String),
    BackupNow,
    SchedulerUpdate(SchedulerEvent),
    LoginFlowDone,
    Shutdown,
}

enum HostCommand {
    Overlay(rpc::PanelOverlay),
    StandaloneClosed,
    UpsertSlot(SlotUpdate),
    RemoveSlot(SlotAddress),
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
    let boot_splash_mode = std::env::args().any(|a| a == "--boot-splash");
    let settings = Arc::new(Mutex::new(StartupSettings::default()));
    let queue = Arc::new(Mutex::new(StartupQueueFile::default()));
    let control = SchedulerControl::default();

    let (ui_tx, ui_rx) = mpsc::channel::<UiCommand>();
    let (host_tx, host_rx) = mpsc::channel::<HostCommand>();

    // 1. 后台线程运行 Named Pipe IPC
    {
        let settings = settings.clone();
        let control = control.clone();
        let ui_tx = ui_tx.clone();
        std::thread::spawn(move || {
            if let Err(err) = run_ipc_loop(settings, control, ui_tx.clone(), host_rx) {
                eprintln!("plugin-startup ipc exited: {err}");
            }
            let _ = ui_tx.send(UiCommand::Shutdown);
        });
    }

    // 2. 延迟创建 Slint 管理面板窗口：开机调度与后台驻留期间不初始化 OpenGL/GPU 上下文，
    //    避免与驱动初始化并发时触发 AMD atio6axx.dll 崩溃，同时降低常驻资源占用。
    let toast_timer = Rc::new(Timer::default());
    let manager_slot: Rc<std::cell::RefCell<Option<Rc<ManagerWindow>>>> =
        Rc::new(std::cell::RefCell::new(None));
    let pending_removal = Rc::new(std::cell::RefCell::new(None::<(u64, String, bool)>));

    let (jobs, rx) = mpsc::channel();
    let cfg = settings.clone();
    let tx = ui_tx.clone();
    std::thread::spawn(move || worker::run(rx, tx, cfg));
    let send = {
        let jobs = jobs.clone();
        let q = queue.clone();
        Rc::new(move |index: i32, edit: Edit| {
            let id = q
                .lock()
                .unwrap()
                .items
                .get(index as usize)
                .map(|i| i.id.clone())
                .unwrap_or_default();
            let _ = jobs.send(Request(edit, id));
        })
    };

    let refresh_manager_model = {
        let manager_slot = manager_slot.clone();
        let queue = queue.clone();

        Rc::new(move || {
            let Some(win) = manager_slot.borrow().clone() else {
                return;
            };
            let guard = queue.lock().unwrap();
            let models: Vec<StartupItemModel> = guard
                .items
                .iter()
                .enumerate()
                .map(|(index, item)| StartupItemModel {
                    group_title: group_title(&guard, index).into(),
                    manual: item.source == config::EntrySource::Manual,
                    path: item.command.as_str().into(),
                    registry_name: item.reg_name.as_str().into(),
                    missing: item.missing,
                    removable: item.missing
                        && !item.managed
                        && item.tier == RiskTier::Application
                        && !item.reg_name.trim().is_empty(),
                    status: match worker::group(item, guard.scene) {
                        1 | 2 if item.source == config::EntrySource::Manual && !item.managed => {
                            "未启用"
                        }
                        0 => "已接管",
                        1 => "系统已启用",
                        _ if item.managed => "当前场景略过",
                        _ => "系统已禁用",
                    }
                    .into(),
                    stage: i32::from(item.stage) + 1,
                    included: item.excluded & (1 << guard.scene) == 0,
                    id: SharedString::from(&item.id),
                    name: SharedString::from(&item.display_name),
                    source_label: SharedString::from(item.source.label()),
                    tier_label: SharedString::from(match item.tier {
                        RiskTier::ProtectedSystem => "系统/驱动（已保护）",
                        RiskTier::Peripheral => "外设伴侣",
                        RiskTier::Application => "常规应用",
                    }),
                    protected: item.tier == RiskTier::ProtectedSystem,
                    managed: item.managed,
                    condition_label: item.rule_label().into(),
                    delay_secs: item.delay_secs as i32,
                })
                .collect();
            let scene = guard.scene;
            drop(guard);
            win.set_scene(scene as i32);
            win.set_items(ModelRc::new(VecModel::from(models)));
        })
    };

    let show_toast = {
        let manager_slot = manager_slot.clone();
        let toast_timer = toast_timer.clone();
        Rc::new(move |msg: &str| {
            let Some(win) = manager_slot.borrow().clone() else {
                return;
            };
            win.set_toast_text(SharedString::from(msg));
            win.set_toast_visible(true);
            let weak = win.as_weak();
            toast_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(2400),
                move || {
                    if let Some(win) = weak.upgrade() {
                        win.set_toast_visible(false);
                    }
                },
            );
        })
    };

    let ensure_manager = {
        let manager_slot = manager_slot.clone();
        let toast_timer = toast_timer.clone();
        let queue = queue.clone();
        let jobs = jobs.clone();
        let send = send.clone();
        let pending_removal = pending_removal.clone();
        let host_tx = host_tx.clone();
        let ui_tx = ui_tx.clone();
        let control = control.clone();
        let refresh_manager_model = refresh_manager_model.clone();
        move |theme_is_light: Option<bool>, backup_label: &str, is_running: bool| {
            if let Some(win) = manager_slot.borrow().clone() {
                return Some(win);
            }
            let manager = match ManagerWindow::new() {
                Ok(win) => win,
                Err(err) => {
                    let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                        address: slot_addr("boot_done", "startup"),
                        content: SlotContent::Notice {
                            title: preview("序曲", 64),
                            detail: preview(&format!("管理面板初始化失败：{err}"), 192),
                        },
                        reaction: None,
                    }));
                    return None;
                }
            };
            {
                let manager_weak = manager.as_weak();
                let timer = toast_timer.clone();
                let closed_tx = host_tx.clone();
                manager.window().on_close_requested(move || {
                    timer.stop();
                    if let Some(win) = manager_weak.upgrade() {
                        let was_standalone = !win.get_embedded();
                        win.set_toast_visible(false);
                        let _ = win.hide();
                        if was_standalone {
                            let _ = closed_tx.send(HostCommand::StandaloneClosed);
                        }
                    }
                    CloseRequestResponse::HideWindow
                });
            }
            {
                let manager_weak = manager.as_weak();
                manager.on_drag_window(move || {
                    if let Some(win) = manager_weak.upgrade() {
                        drag_standalone_window(win.window());
                    }
                });
            }
            {
                let manager_weak = manager.as_weak();
                let timer = toast_timer.clone();
                manager.on_close_window(move || {
                    timer.stop();
                    if let Some(win) = manager_weak.upgrade() {
                        win.set_toast_visible(false);
                        let _ = win.hide();
                    }
                });
            }
            macro_rules! bind {
                ($name:ident,$edit:expr) => {{
                    let send = send.clone();
                    manager.$name(move || send(-1, $edit));
                }};
                ($name:ident,$idx:ident,$edit:expr) => {{
                    let send = send.clone();
                    manager.$name(move |$idx| send($idx, $edit));
                }};
            }
            let clean_jobs = jobs.clone();
            manager.on_clean_missing(move |id, path| {
                let _ = clean_jobs.send(Request(Edit::Clean(path.to_string()), id.to_string()));
            });
            {
                let q = queue.clone();
                manager.on_drop_index(move |from, delta| {
                    let q = q.lock().unwrap();
                    drop_index(&q, from as usize, delta) as i32
                });
            }
            bind!(on_move_up, k, Edit::Move(-1));
            bind!(on_move_down, k, Edit::Move(1));
            {
                let send = send.clone();
                manager.on_move_to(move |from, to| {
                    if from >= 0 && to >= 0 && from != to {
                        send(from, Edit::MoveTo(to as usize));
                    }
                });
            }
            bind!(on_cycle_stage, k, Edit::Stage);
            bind!(on_add_app, Edit::Add);
            // 捕获稳定的条目 ID，不在异步确认返回后复用可能已排序的列表下标。
            {
                let pending = pending_removal.clone();
                let weak = manager.as_weak();
                let tx = host_tx.clone();
                let counter = std::cell::Cell::new((std::process::id() as u64) << 32);
                manager.on_request_removal(move |id, name| {
                    let Some(win) = weak.upgrade() else { return };
                    if win.get_running() || pending.borrow().is_some() {
                        return;
                    }
                    let token = counter.get() + 1;
                    counter.set(token);
                    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
                    let message = format!("将「{name}」移出启动队列？");
                    *pending.borrow_mut() = Some((token, id.to_string(), win.get_embedded()));
                    win.set_removal_message(message.clone().into());
                    if win.get_embedded() {
                        let _ = tx.send(HostCommand::Overlay(rpc::PanelOverlay {
                            token,
                            kind: rpc::OverlayKind::Confirm,
                            message,
                        }));
                    }
                });
            }
            {
                let pending = pending_removal.clone();
                let weak = manager.as_weak();
                let tx = host_tx.clone();
                let jobs = jobs.clone();
                manager.on_resolve_removal(move |confirmed| {
                    let Some((token, id, remote)) = pending.borrow_mut().take() else {
                        return;
                    };
                    if remote {
                        let _ = tx.send(HostCommand::Overlay(rpc::PanelOverlay {
                            token,
                            kind: rpc::OverlayKind::Close,
                            message: String::new(),
                        }));
                    }
                    if let Some(win) = weak.upgrade() {
                        win.set_removal_message("".into());
                        if confirmed && !win.get_running() {
                            let _ = jobs.send(Request(Edit::Remove, id));
                        }
                    }
                });
            }
            {
                let tx = ui_tx.clone();
                manager.on_preview_test(move |id| {
                    let _ = tx.send(UiCommand::PreviewTest(id.to_string()));
                });
            }
            {
                let tx = ui_tx.clone();
                manager.on_execute_test(move || {
                    let _ = tx.send(UiCommand::ExecuteTest);
                });
            }
            {
                let tx = ui_tx.clone();
                manager.on_open_rules(move |id| {
                    let _ = tx.send(UiCommand::Rules(id.to_string()));
                });
            }
            {
                let jobs = jobs.clone();
                manager.on_rule(move |id, key| {
                    let _ = jobs.send(Request(Edit::Rule(key.to_string()), id.to_string()));
                });
            }
            bind!(on_rescan_clicked, Edit::Scan);
            bind!(on_self_check_clicked, Edit::Inspect);
            bind!(on_test_item, k, Edit::Inspect);
            bind!(on_membership, k, Edit::Membership);
            bind!(on_history_clicked, Edit::History);
            {
                let send = send.clone();
                manager.on_confirm_restore(move |token| send(-1, Edit::Confirm(token.to_string())));
            }
            {
                let send = send.clone();
                manager.on_browse(move |k| send(-1, Edit::Browse(k as usize)));
            }
            {
                let send = send.clone();
                manager.on_change_scene(move |k| send(-1, Edit::Scene(k as u8)));
            }
            bind!(on_export_plan, Edit::Export);
            bind!(on_import_plan, Edit::Import);
            bind!(on_backup_now_clicked, Edit::Backup);
            bind!(on_restore_all_clicked, Edit::Release);
            {
                let send = send.clone();
                manager.on_toggle_managed(move |k, v| send(k, Edit::Toggle(v)));
            }
            {
                let send = send.clone();
                manager.on_adjust_delay(move |k, v| send(k, Edit::Delay(v)));
            }
            {
                let tx = ui_tx.clone();
                manager.on_simulate_clicked(move || {
                    let _ = tx.send(UiCommand::StartQueue(None));
                });
            }
            {
                let ctrl = control.clone();
                let w = manager.as_weak();
                manager.on_pause(move || {
                    let old = ctrl
                        .paused
                        .fetch_xor(true, std::sync::atomic::Ordering::SeqCst);
                    if let Some(w) = w.upgrade() {
                        w.set_paused(!old)
                    }
                });
            }
            {
                let ctrl = control.clone();
                manager.on_abort(move || ctrl.request_abort());
            }
            if let Some(is_light) = theme_is_light {
                manager.set_dark_mode(!is_light);
            }
            if !backup_label.is_empty() {
                manager.set_backup_status(backup_label.into());
            }
            manager.set_running(is_running);
            let manager = Rc::new(manager);
            *manager_slot.borrow_mut() = Some(manager.clone());
            refresh_manager_model();
            Some(manager)
        }
    };

    let mut running = false;
    let mut pending_test = None;
    let mut login_wait = None;
    let mut deferred_login = false;
    let mut silent = false;
    let mut visible = true;
    let mut pending_progress = None;
    let mut theme_is_light: Option<bool> = None;
    let mut last_backup_label = String::new();
    let ui_timer = Timer::default();
    let ui_tx_clone = ui_tx.clone();
    let panel = lumi_sdk::panel::EmbedController::default();
    let manager_slot_loop = manager_slot.clone();
    ui_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        while let Ok(cmd) = ui_rx.try_recv() {
            match cmd {
                UiCommand::ShowManager => {
                    let Some(win) = ensure_manager(theme_is_light, &last_backup_label, running)
                    else {
                        continue;
                    };
                    refresh_manager_model();
                    if !panel.bring_host_to_front() {
                        panel.detach(&*win);
                        win.set_embedded(false);
                        lumi_sdk::apply_panel_surface!(win, false);
                        let _ = win.show();
                    }
                }
                UiCommand::ShowStandalone => {
                    let Some(win) = ensure_manager(theme_is_light, &last_backup_label, running)
                    else {
                        continue;
                    };
                    refresh_manager_model();
                    panel.detach(&*win);
                    win.set_embedded(false);
                    lumi_sdk::apply_panel_surface!(win, false);
                    let _ = win.show();
                }
                UiCommand::OverlayResult(answer) => {
                    let matches = pending_removal.borrow().as_ref()
                        .is_some_and(|(token, _, remote)| *remote && *token == answer.token);
                    if matches {
                        if let Some(win) = manager_slot_loop.borrow().clone() {
                            win.invoke_resolve_removal(answer.confirmed);
                        }
                    }
                }
                UiCommand::EmbedPanel(embed) => {
                    if embed.visible && embed.parent_hwnd != 0 {
                        let Some(win) = ensure_manager(theme_is_light, &last_backup_label, running)
                        else {
                            continue;
                        };
                        win.set_dark_mode(embed.dark_mode);
                        win.set_accent_index(embed.accent_index);
                        if !panel.is_embedded() {
                            refresh_manager_model();
                        }
                        win.set_panel_x(embed.x);
                        win.set_panel_y(embed.y);
                        win.set_embedded(true);
                        lumi_sdk::apply_panel_surface!(win, true);
                        panel.attach(&*win, embed, |win| win.set_embedded(false));
                    } else if let Some(win) = manager_slot_loop.borrow().clone() {
                        panel.detach(&*win);
                        win.set_embedded(false);
                    }
                }
                UiCommand::ApplySettings(new_cfg) => {
                    *settings.lock().unwrap() = new_cfg;
                }
                UiCommand::SurfaceChanged(changes) => {
                    if let Some(win) = manager_slot_loop.borrow().clone().filter(|w| changes.affects(w.get_embedded())) {
                        lumi_sdk::apply_panel_surface!(win, win.get_embedded());
                    }
                }
                UiCommand::ThemeChanged(is_light) => {
                    theme_is_light = Some(is_light);
                    if let Some(win) = manager_slot_loop.borrow().clone() {
                        win.set_dark_mode(!is_light);
                    }
                }
                UiCommand::Feedback(s)=>show_toast(&s),
                UiCommand::Rules(id)=>{
                    if let Some(w)=manager_slot_loop.borrow().clone(){show_rules(&w,&queue.lock().unwrap(),&id);}
                }
                UiCommand::History(text,list)=>{
                    if let Some(w)=manager_slot_loop.borrow().clone(){
                        clear_view(&w); w.set_detail(text.into());
                        if let Some(run)=list.first(){
                            let duration=run.elapsed_ms.max(1) as f32;
                            let mut rows=run.rows.iter().filter(|r|r.stage>0).collect::<Vec<_>>();
                            rows.sort_by_key(|r|r.offset);
                            w.set_timeline(ModelRc::new(VecModel::from(rows.into_iter().map(|r|TimeBar{
                                label:format!("{} · {}",r.stage,r.name).into(),start:r.offset as f32/duration,span:r.ms as f32/duration,
                                duration:format!("{} ms",r.ms).into(),failed:r.status.starts_with("失败")
                            }).collect::<Vec<_>>())));
                        }
                    }
                }
                UiCommand::PreviewTest(id)=>{
                    if running||login_wait.is_some(){show_toast("请等待当前队列结束");continue}
                    let q=queue.lock().unwrap();
                    let items=scheduler::prepare(&q,(!id.is_empty()).then_some(id.as_str()));
                    if items.is_empty(){show_toast("没有可实测的应用");continue}
                    let mut text=format!("真实启动测试 · {} 项\n将按当前条件启动以下应用，已运行的应用会跳过。中止不会关闭已启动的应用。\n",items.len());
                    for i in &items{text.push_str(&format!("\n阶段 {}    {}    {}    延迟 {} 秒\n{}\n",i.stage+1,i.display_name,i.rule_label(),i.delay_secs,i.command));}
                    if let Some(w)=manager_slot_loop.borrow().clone(){clear_view(&w);w.set_detail(text.into());w.set_confirm_test(true);pending_test=Some(items);}
                }
                UiCommand::Detail(text, digest, page, count) => {
                    if let Some(w) = manager_slot_loop.borrow().clone() {
                        w.set_detail(text.into());
                        clear_view(&w);w.set_page(page);
                        w.set_page_count(count);
                        w.set_can_restore(!digest.is_empty());
                        w.set_preview_digest(digest.into());
                        w.set_show_detail(true);
                    }
                }
                UiCommand::Init => send(-1, Edit::Init),
                UiCommand::Updated(q, label, msg) => {
                    *queue.lock().unwrap() = q;
                    last_backup_label = label.clone();
                    refresh_manager_model();
                    let panel_visible = if let Some(w) = manager_slot_loop.borrow().clone() {
                        if w.get_confirm_test(){pending_test=None;w.set_show_detail(false);w.set_confirm_test(false);}
                        let id=w.get_editing();
                        if !id.is_empty()&&w.get_show_detail(){show_rules(&w,&queue.lock().unwrap(),id.as_str())}
                        w.set_backup_status(label.into());
                        w.window().is_visible()
                    } else {
                        false
                    };
                    if msg.starts_with("操作失败") && !panel_visible {
                        let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                            address: slot_addr("boot_done", "startup"),
                            content: SlotContent::Notice {
                                title: preview("序曲", 64),
                                detail: preview(&msg, 192),
                            },
                            reaction: None,
                        }));
                    } else if !msg.is_empty() {
                        show_toast(&msg);
                    }
                }
                UiCommand::BackupNow => send(-1, Edit::Backup),
                UiCommand::Login => {
                    if running {
                        deferred_login = true;
                        continue;
                    }
                    let cfg = settings.lock().unwrap();
                    if cfg.enabled && login_wait.is_none() {
                        login_wait = Some(login::wait(cfg.login_mode, ui_tx_clone.clone()));
                    } else if !cfg.enabled && boot_splash_mode {
                        let _ = ui_tx_clone.send(UiCommand::LoginFlowDone);
                    }
                }
                UiCommand::ShellUnavailable => {
                    login_wait = None;
                    let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                        address: slot_addr("boot_done", "startup"),
                        content: SlotContent::Notice {
                            title: preview("开机调度未执行", 64),
                            detail: preview("Explorer 派发接口未就绪，请检查桌面状态", 192),
                        },
                        reaction: None,
                    }));
                    if boot_splash_mode {
                        let _ = ui_tx_clone.send(UiCommand::LoginFlowDone);
                    }
                }
                UiCommand::DesktopVisible => {
                    visible = true;
                    if let Some(ev) = pending_progress.take() {
                        handle_scheduler_event(ev, &host_tx, true);
                    }
                }
                start @ (UiCommand::StartQueue(_)|UiCommand::ExecuteTest) => {
                    let real_test=matches!(start,UiCommand::ExecuteTest);
                    let mode=if let UiCommand::StartQueue(m)=start{m}else{None};
                    let dry_run=mode.is_none()&&!real_test;
                    if mode.is_none() && login_wait.is_some() {
                        show_toast("正在准备登录队列");
                        continue;
                    }
                    let cfg = settings.lock().unwrap().clone();
                    if !cfg.enabled && !dry_run && !real_test {
                        login_wait = None;
                        continue;
                    }
                    if running {
                        show_toast("队列正在运行");
                        continue;
                    }
                    let (items, scene) = {
                        let q = queue.lock().unwrap();
                        let batch=if real_test{
                            let Some(batch)=pending_test.take() else{show_toast("请重新预览测试");continue};
                            batch
                        }else{scheduler::prepare(&q,None)};
                        (batch, config::SCENES[q.scene as usize])
                    };
                    if items.is_empty() {
                        login_wait = None;
                        show_toast("当前场景没有已接管的应用");
                        continue;
                    }
                    silent = mode == Some(LoginMode::Silent);
                    visible = !silent;
                    running = true;
                    control.reset();
                    if let Some(w) = manager_slot_loop.borrow().clone() {
                        if real_test{w.set_confirm_test(false);w.set_show_detail(false);}
                        w.set_running(true);
                        w.set_paused(false);
                    }

                    let event_tx = ui_tx_clone.clone();
                    let ctrl = control.clone();
                    let jobs = jobs.clone();
                    std::thread::spawn(move || {
                        let mut finish = None;
                        let mut run = scheduler::run_queue(items, ctrl, dry_run, &cfg, |ev| {
                            if matches!(ev, SchedulerEvent::Finished { .. }) {
                                finish = Some(ev)
                            } else {
                                let _ = event_tx.send(UiCommand::SchedulerUpdate(ev));
                            }
                        });
                        run.real_test = real_test;
                        run.scene = scene.into();
                        if let Err(e) = report::save(run) {
                            let _ = event_tx.send(UiCommand::Detail(
                                format!("历史记录写入失败：{e}"),
                                String::new(),
                                0,
                                0,
                            ));
                        }
                        if let Some(ev) = finish {
                            let _ = event_tx.send(UiCommand::SchedulerUpdate(ev));
                        }
                        if real_test {let _=jobs.send(Request(Edit::History,String::new()));}
                        if !real_test && !dry_run && cfg.auto_repress {
                            std::thread::sleep(Duration::from_secs(4));
                            let _ = jobs.send(Request(Edit::Recheck, String::new()));
                        }
                        if !real_test && !dry_run && boot_splash_mode {
                            let _ = event_tx.send(UiCommand::LoginFlowDone);
                        }
                    });
                }
                UiCommand::LoginFlowDone => {
                    // 开机登录自动调度完成且用户未打开管理面板时，自动退出释放常驻内存。
                    if boot_splash_mode
                        && !running
                        && login_wait.is_none()
                        && manager_slot_loop.borrow().is_none()
                    {
                        let _ = slint::quit_event_loop();
                    }
                }
                UiCommand::SchedulerUpdate(ev) => {
                    if matches!(ev, SchedulerEvent::Finished { .. }) {
                        running = false;
                        login_wait = None;
                        pending_progress = None;
                        if std::mem::take(&mut deferred_login) {
                            let _ = ui_tx_clone.send(UiCommand::Login);
                        }
                        if let Some(w) = manager_slot_loop.borrow().clone() {
                            w.set_running(false);
                        }
                    } else if !visible {
                        // 锁屏期间只缓存最新进度。完成后清空，解锁不会重放过期事件。
                        pending_progress = Some(ev);
                        continue;
                    }
                    handle_scheduler_event(ev, &host_tx, silent);
                }
                UiCommand::Shutdown => {
                    control.request_abort();
                    toast_timer.stop();
                    if let Some(win) = manager_slot_loop.borrow().clone() {
                        panel.detach(&*win);
                        win.set_embedded(false);
                    }
                    let _ = slint::quit_event_loop();
                }
            }
        }
    });

    slint::run_event_loop_until_quit().map_err(io::Error::other)
}

fn group_title(q: &StartupQueueFile, index: usize) -> String {
    let i = &q.items[index];
    let group = worker::group(i, q.scene);
    if index > 0 {
        let prev = &q.items[index - 1];
        if worker::group(prev, q.scene) == group && (group != 0 || prev.stage == i.stage) {
            return String::new();
        }
    }
    match group {
        0 => format!("阶段 {}", i.stage + 1),
        1 => "系统已启用".to_owned(),
        _ => "未启用或当前场景略过".to_owned(),
    }
}
/// 以各卡片中心的实际间距计算落点，分组标题占 26 个逻辑像素。
fn drop_index(q: &StartupQueueFile, from: usize, delta: f32) -> usize {
    if from >= q.items.len() {
        return from;
    }
    let mut pos = from;
    let mut left = delta.abs();
    while let Some(to) = if delta < 0.0 {
        pos.checked_sub(1)
    } else {
        Some(pos + 1).filter(|&k| k < q.items.len())
    } {
        if worker::group(&q.items[to], q.scene) != worker::group(&q.items[from], q.scene) {
            break;
        }
        let step = if group_title(q, pos.max(to)).is_empty() {
            76.0
        } else {
            102.0
        };
        if left < step * 0.5 {
            break;
        }
        pos = to;
        left -= step;
    }
    pos
}
fn clear_view(w: &ManagerWindow) {
    w.set_can_restore(false);
    w.set_page_count(0);
    w.set_confirm_test(false);
    w.set_editing("".into());
    w.set_timeline(Default::default());
    w.set_show_detail(true);
}
fn show_rules(w: &ManagerWindow, q: &StartupQueueFile, id: &str) {
    clear_view(w);
    let Some(i) = q.items.iter().find(|i| i.id == id) else {
        w.set_show_detail(false);
        return;
    };
    w.set_editing(id.into());
    w.set_rule_name(i.display_name.as_str().into());
    w.set_any_rule(i.rules.any);
    w.set_net_rule(i.rules.network || i.condition == config::LaunchCondition::NetworkReady);
    w.set_prev_rule(i.rules.previous || i.condition == config::LaunchCondition::ProcessReady);
    w.set_idle_rule(i.rules.idle);
    let mut ordered = q.items.clone();
    ordered.sort_by_key(|j| j.stage);
    w.set_candidates(ModelRc::new(VecModel::from(
        ordered
            .iter()
            .take_while(|j| j.id != id)
            .filter(|j| j.managed || i.rules.dependencies.contains(&j.id))
            .map(|j| Dependency {
                id: j.id.as_str().into(),
                name: format!("阶段 {} · {}", j.stage + 1, j.display_name).into(),
                checked: i.rules.dependencies.contains(&j.id),
            })
            .collect::<Vec<_>>(),
    )));
}
fn handle_scheduler_event(ev: SchedulerEvent, host_tx: &mpsc::Sender<HostCommand>, silent: bool) {
    // 登录、演练和实测共用一个灵动岛进度槽，等待条件时不提前推进百分比。
    let progress = |title: String, detail: String, fraction: f32| {
        let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
            address: slot_addr("boot_progress", "startup"),
            content: SlotContent::Progress {
                title: preview(&title, 64),
                detail: preview(&detail, 192),
                fraction,
            },
            reaction: None,
        }));
    };
    match ev {
        SchedulerEvent::Started { total } => {
            progress(format!("序曲 · 0/{total}"), "准备启动".into(), 0.0)
        }
        SchedulerEvent::Waiting {
            index,
            total,
            name,
            reason,
            fraction,
        } => progress(
            format!("等待 · {index}/{total}"),
            format!("{name} · {reason}"),
            fraction,
        ),
        SchedulerEvent::Launched {
            dry,
            index,
            total,
            name,
            fraction,
        } => {
            let label = if dry { "演练" } else { "已派发" };
            progress(format!("{label} · {index}/{total}"), name, fraction)
        }
        SchedulerEvent::Skipped {
            index,
            total,
            name,
            fraction,
        } => progress(format!("已跳过 · {index}/{total}"), name, fraction),
        SchedulerEvent::Failed {
            index,
            total,
            name,
            error,
            fraction,
        } => progress(
            format!("失败 · {index}/{total}"),
            format!("{name} · {error}"),
            fraction,
        ),
        SchedulerEvent::Finished {
            launched,
            total,
            elapsed_secs,
            failed,
            dry,
            aborted,
        } => {
            let _ = host_tx.send(HostCommand::RemoveSlot(slot_addr(
                "boot_progress",
                "startup",
            )));
            // 静默成功直接收岛，异常仍保留失败反馈和启动记录。
            if silent && failed == 0 && !aborted {
                return;
            }
            let summary = if aborted {
                format!("已中止 · 已拉起 {launched}/{total} 项")
            } else {
                format!(
                    "{} {launched}/{total} · 失败 {failed} · {elapsed_secs:.1}s",
                    if dry { "演练" } else { "已派发" }
                )
            };
            let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                address: slot_addr("boot_done", "startup"),
                content: SlotContent::Notice {
                    title: preview("开机调度完成", 64),
                    detail: preview(&summary, 192),
                },
                reaction: None,
            }));
        }
    }
}

fn run_ipc_loop(
    settings: Arc<Mutex<StartupSettings>>,
    control: SchedulerControl,
    ui_tx: mpsc::Sender<UiCommand>,
    host_rx: mpsc::Receiver<HostCommand>,
) -> io::Result<()> {
    let mut client = Client::from_host_args("startup")?;
    lumi_sdk::storage::initialize(
        client
            .snapshot
            .data_dir
            .clone()
            .ok_or_else(|| io::Error::other("宿主未提供数据目录"))?,
    )?;
    let mut current_revision = client.snapshot.config.revision;
    let parsed = StartupSettings::from_plugin_config(&client.snapshot.config)?;
    *settings.lock().unwrap() = parsed.clone();
    let _ = ui_tx.send(UiCommand::ApplySettings(parsed));
    let ready_id = client.ready()?;
    client.receive(Duration::from_secs(3))?.result(ready_id)?;
    let _ = ui_tx.send(UiCommand::Init);
    let _ = client.notify(
        SLOT_UPSERT,
        json!(SlotUpdate {
            address: slot_addr("manager_entry", "startup"),
            content: SlotContent::Status {
                title: preview("序曲", 64),
                detail: preview("管理启动顺序、备份与测试", 192),
            },
            reaction: None,
        }),
    );

    loop {
        while let Ok(cmd) = host_rx.try_recv() {
            match cmd {
                HostCommand::Overlay(overlay) => {
                    let _ = client.notify(rpc::PANEL_OVERLAY, json!(overlay));
                }
                HostCommand::StandaloneClosed => {
                    let _ = client.notify(rpc::PANEL_STANDALONE_CLOSED, json!({}));
                }
                HostCommand::UpsertSlot(update) => {
                    let _ = client.notify(SLOT_UPSERT, json!(update));
                }
                HostCommand::RemoveSlot(addr) => {
                    let _ = client.notify(SLOT_REMOVE, json!(addr));
                }
            }
        }

        let frame = match client.receive(Duration::from_millis(40)) {
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
                ) =>
            {
                continue;
            }
            Ok(frame) => frame,
            Err(_) => break,
        };
        let Message::Call(msg) = frame else {
            continue;
        };

        match msg.method.as_str() {
            rpc::PING => {
                if let Some(id) = msg.id {
                    client.reply(id, Value::Null)?;
                }
            }
            rpc::CONFIG_APPLY => {
                if let Some(id) = msg.id {
                    match serde_json::from_value::<lumi_sdk::PluginConfig>(msg.params) {
                        Ok(cfg) if cfg.revision > current_revision => {
                            match StartupSettings::from_plugin_config(&cfg) {
                                Ok(parsed) => {
                                    current_revision = cfg.revision;
                                    *settings.lock().unwrap() = parsed.clone();
                                    let _ = ui_tx.send(UiCommand::ApplySettings(parsed));
                                    client.reply(id, Value::Null)?;
                                }
                                Err(err) => {
                                    client.reject(id, -32602, &err.to_string())?;
                                }
                            }
                        }
                        Ok(_) => client.reply(id, Value::Null)?,
                        Err(err) => client.reject(id, -32602, &err.to_string())?,
                    }
                }
            }
            ACTION_INVOKE => {
                if let Some(id) = msg.id {
                    let action_name = msg
                        .params
                        .get("action")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    match action_name {
                        "open_panel" => {
                            let _ = ui_tx.send(UiCommand::ShowManager);
                            client.reply(id, Value::Null)?;
                        }
                        "skip_current" => {
                            control.request_skip();
                            client.reply(id, Value::Null)?;
                        }
                        "abort_queue" => {
                            control.request_abort();
                            client.reply(id, Value::Null)?;
                        }
                        "preview_splash" => {
                            let _ = ui_tx.send(UiCommand::StartQueue(None));
                            client.reply(id, Value::Null)?;
                        }
                        "backup_now" => {
                            let _ = ui_tx.send(UiCommand::BackupNow);
                            client.reply(id, Value::Null)?;
                        }
                        _ => {
                            client.reject(id, -32602, "unknown action")?;
                        }
                    }
                }
            }
            lumi_sdk::surface::CHANGED => {
                let changes = lumi_sdk::surface::CURRENT.accept(msg.params);
                if changes.embedded || changes.standalone {
                    let _ = ui_tx.send(UiCommand::SurfaceChanged(changes));
                }
            }
            rpc::THEME_CHANGED => {
                if let Some(light) = msg.params.get("light").and_then(Value::as_bool) {
                    let _ = ui_tx.send(UiCommand::ThemeChanged(light));
                }
            }
            rpc::PANEL_OVERLAY_RESULT => {
                if let Ok(answer) = serde_json::from_value(msg.params) {
                    let _ = ui_tx.send(UiCommand::OverlayResult(answer));
                }
            }
            rpc::PANEL_OPEN_STANDALONE => {
                let _ = ui_tx.send(UiCommand::ShowStandalone);
            }
            rpc::PANEL_EMBED => {
                if let Ok(embed) = serde_json::from_value::<rpc::PanelEmbed>(msg.params) {
                    let _ = ui_tx.send(UiCommand::EmbedPanel(embed));
                }
            }
            rpc::SHUTDOWN => {
                if let Some(id) = msg.id {
                    let _ = client.reply(id, Value::Null);
                }
                let _ = ui_tx.send(UiCommand::Shutdown);
                break;
            }
            _ => {}
        }
    }

    Ok(())
}

#[cfg(windows)]
fn drag_standalone_window(window: &slint::Window) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HTCAPTION, WM_NCLBUTTONDOWN};
    if let Some(hwnd) = lumi_sdk::panel::hwnd(window) {
        unsafe {
            let _ = ReleaseCapture();
            let _ = SendMessageW(
                hwnd,
                WM_NCLBUTTONDOWN,
                WPARAM(HTCAPTION as usize),
                LPARAM(0),
            );
        }
    }
}

#[cfg(not(windows))]
fn drag_standalone_window(_window: &slint::Window) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要 Windows 图形会话，创建隐藏窗口检查属性绑定"]
    fn manager_smoke() {
        let w = ManagerWindow::new().unwrap();
        w.set_items(ModelRc::new(VecModel::from(vec![StartupItemModel {
            stage: 5,
            managed: true,
            name: "测试".into(),
            ..Default::default()
        }])));
        w.set_scene(3);
        w.set_page(2);
        w.set_page_count(5);
        w.set_can_restore(true);
        w.set_detail("备份校验通过".into());
        w.set_show_detail(true);
        assert!(w.get_show_detail() && w.get_can_restore());
        assert_eq!(w.get_scene(), 3);
        w.set_show_detail(false);
        w.set_running(true);
        w.set_paused(true);
        assert!(w.get_running() && w.get_paused());
        assert_eq!(slint::Model::row_data(&w.get_items(), 0).unwrap().stage, 5);
    }
    #[test]
    fn silent_completion_only_removes_progress() {
        let (tx, rx) = mpsc::channel();
        for failed in [0, 1] {
            handle_scheduler_event(
                SchedulerEvent::Finished {
                    failed,
                    dry: false,
                    launched: 1 - failed,
                    total: 1,
                    elapsed_secs: 1.0,
                    aborted: false,
                },
                &tx,
                true,
            );
            assert!(
                matches!(rx.try_recv(),Ok(HostCommand::RemoveSlot(addr)) if addr.slot_id=="boot_progress")
            );
            if failed != 0 {
                assert!(matches!(rx.try_recv(), Ok(HostCommand::UpsertSlot(_))));
            }
            assert!(rx.try_recv().is_err());
        }
    }

    #[test]
    fn manifest_is_valid_and_parses_default_config() {
        let manifest: lumi_sdk::Manifest =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
        let values = manifest.config_values(Default::default()).unwrap();
        let cfg = lumi_sdk::PluginConfig {
            schema_version: 1,
            revision: 1,
            values,
        };
        let parsed = StartupSettings::from_plugin_config(&cfg).unwrap();
        assert_eq!(parsed.login_mode, LoginMode::AfterUnlock);
        let mut saved = cfg.clone();
        saved.values.remove("login_mode");
        assert_eq!(
            StartupSettings::from_plugin_config(&saved)
                .unwrap()
                .login_mode,
            LoginMode::AfterUnlock
        );
        saved
            .values
            .insert("login_mode".into(), json!("静默预启动"));
        let saved = manifest.config_values(saved.values).unwrap();
        let restored = StartupSettings::from_plugin_config(&lumi_sdk::PluginConfig {
            values: saved,
            ..cfg
        })
        .unwrap();
        assert_eq!(restored.login_mode, LoginMode::Silent);
        assert!(parsed.enabled);
        assert!(parsed.auto_backup);
    }
}
