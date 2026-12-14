#![windows_subsystem = "windows"]

mod audio;
mod backup;
mod config;
mod login;
mod media;
mod monitor;
mod platform;
mod registry;
mod report;
mod scheduler;
mod worker;
use worker::{Edit, Request};

use std::io;
use std::rc::Rc;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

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
    CloseRequestResponse, Color, ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel,
};

use crate::audio::MechaAudioEngine;
use crate::config::{LoginMode, RiskTier, StartupQueueFile, StartupSettings};
use crate::scheduler::{SchedulerControl, SchedulerEvent};

slint::include_modules!();

enum UiCommand {
    ShowManager,
    Asset(media::Asset, bool),
    Feedback(String),
    History(String, Vec<report::Run>),
    PreviewTest(String),
    ExecuteTest,
    Rules(String),
    EmbedPanel(rpc::PanelEmbed),
    OverlayResult(rpc::OverlayResult),
    Detail(String, String, i32, i32),
    ApplySettings(StartupSettings),
    ThemeChanged(bool),
    Login,
    ShellUnavailable,
    DesktopVisible,
    // None 专用于手动演练，绕过登录时机限制。
    StartQueue(Option<LoginMode>),
    DismissSplash,
    Init,
    Updated(StartupQueueFile, String, String),
    BackupNow,
    SchedulerUpdate(SchedulerEvent),
    Shutdown,
}

enum HostCommand {
    Overlay(rpc::PanelOverlay),
    UpsertSlot(SlotUpdate),
    RemoveSlot(SlotAddress),
}

fn main() -> io::Result<()> {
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

    // 2. 初始化 Slint 管理面板窗口（默认隐藏）
    let manager = ManagerWindow::new().map_err(io::Error::other)?;
    let splash_windows: Rc<Mutex<Vec<MechaSplashWindow>>> = Rc::new(Mutex::new(Vec::new()));
    let audio_engine: Rc<Mutex<MechaAudioEngine>> = Rc::new(Mutex::new(MechaAudioEngine::new(0.7)));
    let toast_timer = Rc::new(Timer::default());

    {
        let manager_weak = manager.as_weak();
        let timer = toast_timer.clone();
        manager.window().on_close_requested(move || {
            timer.stop();
            if let Some(win) = manager_weak.upgrade() {
                win.set_toast_visible(false);
                let _ = win.hide();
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

    let refresh_manager_model = {
        let manager_weak = manager.as_weak();
        let queue = queue.clone();

        Rc::new(move || {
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
            if let Some(win) = manager_weak.upgrade() {
                win.set_scene(scene as i32);
                win.set_items(ModelRc::new(VecModel::from(models)));
            }
        })
    };

    let show_toast = {
        let manager_weak = manager.as_weak();
        let toast_timer = toast_timer.clone();
        Rc::new(move |msg: &str| {
            if let Some(win) = manager_weak.upgrade() {
                win.set_toast_text(SharedString::from(msg));
                win.set_toast_visible(true);
            }
            let weak = manager_weak.clone();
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
    let pending_removal = Rc::new(std::cell::RefCell::new(None::<(u64, String, bool)>));
    {
        let pending = pending_removal.clone();
        let weak = manager.as_weak();
        let tx = host_tx.clone();
        let counter = std::cell::Cell::new((std::process::id() as u64) << 32);
        manager.on_request_removal(move |id, name| {
            let Some(win) = weak.upgrade() else { return };
            if win.get_running() || pending.borrow().is_some() { return; }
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
            let Some((token, id, remote)) = pending.borrow_mut().take() else { return };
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
        let send = send.clone();
        manager.on_media(move |mode| send(-1, Edit::Media(mode)));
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
        manager.on_preview_splash_clicked(move || {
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
    let timeout = Timer::default();
    let mut running = false;
    let mut backdrop = None;
    let mut pending_test = None;
    let mut login_wait = None;
    let mut deferred_login = false;
    let mut silent = false;
    let mut visible = true;
    let mut pending_progress = None;
    let anim_timer = Timer::default();
    let started = Instant::now();
    let manager_weak = manager.as_weak();
    let ui_tx_clone = ui_tx.clone();
    let mut embedded_parent: Option<isize> = None;
    let mut saved_window_style: Option<isize> = None;
    anim_timer.start(TimerMode::Repeated, Duration::from_millis(33), move || {
        let phase = (started.elapsed().as_secs_f32() * 0.45).fract();
        if let Ok(wins) = splash_windows.lock() {
            for w in wins.iter() {
                w.set_pulse_phase(phase);
            }
        }

        while let Ok(cmd) = ui_rx.try_recv() {
            match cmd {
                UiCommand::ShowManager => {
                    refresh_manager_model();
                    if let Some(win) = manager_weak.upgrade() {
                        if let Some(parent) = embedded_parent {
                            if !focus_parent_window(parent) {
                                detach_manager_window(
                                    &win,
                                    &mut embedded_parent,
                                    saved_window_style,
                                );
                                let _ = win.show();
                            }
                        } else {
                            win.set_embedded(false);
                            let _ = win.show();
                        }
                    }
                }
                UiCommand::OverlayResult(answer) => {
                    let matches = pending_removal.borrow().as_ref()
                        .is_some_and(|(token, _, remote)| *remote && *token == answer.token);
                    if matches {
                        if let Some(win) = manager_weak.upgrade() {
                            win.invoke_resolve_removal(answer.confirmed);
                        }
                    }
                }
                UiCommand::EmbedPanel(embed) => {
                    if let Some(win) = manager_weak.upgrade() {
                        if embed.visible && embed.parent_hwnd != 0 {
                            win.set_dark_mode(embed.dark_mode);
                            win.set_accent_index(embed.accent_index);
                            if embedded_parent != Some(embed.parent_hwnd as isize) {
                                refresh_manager_model();
                            }
                            embed_manager_window(
                                &win,
                                embed,
                                &mut embedded_parent,
                                &mut saved_window_style,
                            );
                        } else {
                            detach_manager_window(&win, &mut embedded_parent, saved_window_style);
                        }
                    }
                }
                UiCommand::ApplySettings(new_cfg) => {
                    let vol = new_cfg.effective_volume();
                    audio_engine.lock().unwrap().update_volume(vol);
                    *settings.lock().unwrap() = new_cfg;
                }
                UiCommand::ThemeChanged(is_light) => {
                    if let Some(win) = manager_weak.upgrade() {
                        win.set_dark_mode(!is_light);
                    }
                }
                UiCommand::Feedback(s)=>show_toast(&s),
                UiCommand::Asset(asset,notify)=>{
                    match asset{
                        media::Asset::Sound(bytes)=>audio_engine.lock().unwrap().custom=bytes,
                        media::Asset::Background(img)=>backdrop=img.map(|(w,h,data)|slint::Image::from_rgba8(slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(&data,w,h)))
                    }
                    if let Some(w)=manager_weak.upgrade(){w.set_has_sound(audio_engine.lock().unwrap().custom.is_some());w.set_has_image(backdrop.is_some());}
                    if notify{show_toast("开屏设置已更新")}
                }
                UiCommand::Rules(id)=>{
                    if let Some(w)=manager_weak.upgrade(){show_rules(&w,&queue.lock().unwrap(),&id);}
                }
                UiCommand::History(text,list)=>{
                    if let Some(w)=manager_weak.upgrade(){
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
                    if let Some(w)=manager_weak.upgrade(){clear_view(&w);w.set_detail(text.into());w.set_confirm_test(true);pending_test=Some(items);}
                }
                UiCommand::Detail(text, digest, page, count) => {
                    if let Some(w) = manager_weak.upgrade() {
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
                    refresh_manager_model();
                    if let Some(w) = manager_weak.upgrade() {
                        if w.get_confirm_test(){pending_test=None;w.set_show_detail(false);w.set_confirm_test(false);}
                        let id=w.get_editing();
                        if !id.is_empty()&&w.get_show_detail(){show_rules(&w,&queue.lock().unwrap(),id.as_str())}
                        w.set_backup_status(label.into());
                    }
                    if msg.starts_with("操作失败")
                        && manager_weak
                            .upgrade()
                            .is_some_and(|w| !w.window().is_visible())
                    {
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
                }
                UiCommand::DesktopVisible => {
                    visible = true;
                    if let Some(ev) = pending_progress.take() {
                        handle_scheduler_event(ev, &splash_windows, &audio_engine, &host_tx, true);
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
                    if let Some(w) = manager_weak.upgrade() {
                        if real_test{w.set_confirm_test(false);w.set_show_detail(false);}
                        w.set_running(true);
                        w.set_paused(false);
                    }

                    if !silent && cfg.splash_enabled {
                        spawn_mecha_splashes(&splash_windows, &cfg, ui_tx_clone.clone(),backdrop.as_ref());
                        let mut engine = audio_engine.lock().unwrap();
                        engine.reset_abort();
                        engine.play_armor_impact();
                        engine.play_turbine_charge();

                        let timeout_tx = ui_tx_clone.clone();
                        let timeout_secs = cfg.splash_timeout_secs.clamp(3, 30);
                        timeout.start(
                            TimerMode::SingleShot,
                            Duration::from_secs(timeout_secs),
                            move || {
                                let _ = timeout_tx.send(UiCommand::DismissSplash);
                            },
                        );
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
                    });
                }
                UiCommand::DismissSplash => {
                    audio_engine.lock().unwrap().fade_out_abort();
                    dismiss_mecha_splashes(&splash_windows);
                }
                UiCommand::SchedulerUpdate(ev) => {
                    if matches!(ev, SchedulerEvent::Finished { .. }) {
                        running = false;
                        if audio_engine.lock().unwrap().custom.is_some(){audio_engine.lock().unwrap().fade_out_abort();}
                        login_wait = None;
                        pending_progress = None;
                        if std::mem::take(&mut deferred_login) {
                            let _ = ui_tx_clone.send(UiCommand::Login);
                        }
                        timeout.stop();
                        if let Some(w) = manager_weak.upgrade() {
                            w.set_running(false);
                        }
                    } else if !visible {
                        // 锁屏期间只缓存最新进度。完成后清空，解锁不会重放过期事件。
                        if matches!(
                            ev,
                            SchedulerEvent::Waiting { .. } | SchedulerEvent::Launched { .. }
                        ) {
                            pending_progress = Some(ev);
                        }
                        continue;
                    }
                    handle_scheduler_event(ev, &splash_windows, &audio_engine, &host_tx, silent);
                }
                UiCommand::Shutdown => {
                    control.request_abort();
                    timeout.stop();
                    toast_timer.stop();
                    if let Some(win) = manager_weak.upgrade() {
                        detach_manager_window(&win, &mut embedded_parent, saved_window_style);
                    }
                    dismiss_mecha_splashes(&splash_windows);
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
fn accent_for_preset(preset: &str) -> Color {
    match preset {
        "amber" => Color::from_rgb_u8(255, 179, 0),
        "violet" => Color::from_rgb_u8(168, 85, 247),
        _ => Color::from_rgb_u8(0, 229, 255),
    }
}

fn spawn_mecha_splashes(
    holder: &Rc<Mutex<Vec<MechaSplashWindow>>>,
    cfg: &StartupSettings,
    ui_tx: mpsc::Sender<UiCommand>,
    backdrop: Option<&slint::Image>,
) {
    dismiss_mecha_splashes(holder);
    let mut monitors = monitor::enumerate_monitors();
    if !cfg.multi_monitor_sync && !monitors.is_empty() {
        monitors.truncate(1);
    }

    let accent = accent_for_preset(&cfg.theme_preset);
    let mut wins = holder.lock().unwrap();
    for mon in monitors {
        if let Ok(w) = MechaSplashWindow::new() {
            let tag = if mon.is_primary {
                format!("DISPLAY {:02} // PRIMARY SYNC", mon.index)
            } else {
                format!("DISPLAY {:02} // MIRROR SYNC", mon.index)
            };
            if let Some(image) = backdrop {
                w.set_backdrop(image.clone());
                w.set_custom_background(true);
            }
            w.set_monitor_tag(SharedString::from(tag));
            w.set_accent_color(accent);
            w.window()
                .set_position(slint::PhysicalPosition::new(mon.x, mon.y));
            w.window().set_size(slint::PhysicalSize::new(
                mon.width.max(640) as u32,
                mon.height.max(480) as u32,
            ));

            let tx = ui_tx.clone();
            w.on_request_dismiss(move || {
                let _ = tx.send(UiCommand::DismissSplash);
            });

            let _ = w.show();
            wins.push(w);
        }
    }
}

fn dismiss_mecha_splashes(holder: &Rc<Mutex<Vec<MechaSplashWindow>>>) {
    let mut wins = holder.lock().unwrap();
    for w in wins.iter() {
        w.set_collapsing(true);
        let _ = w.hide();
    }
    wins.clear();
}

fn handle_scheduler_event(
    ev: SchedulerEvent,
    splash_windows: &Rc<Mutex<Vec<MechaSplashWindow>>>,
    audio_engine: &Rc<Mutex<MechaAudioEngine>>,
    host_tx: &mpsc::Sender<HostCommand>,
    silent: bool,
) {
    match ev {
        SchedulerEvent::Started { total } => {
            for w in splash_windows.lock().unwrap().iter() {
                w.set_total_count(total as i32);
                w.set_completed_count(0);
                w.set_progress(0.05);
            }
        }
        SchedulerEvent::Waiting {
            index,
            total,
            name,
            reason,
            fraction,
        } => {
            let detail = format!("({index}/{total}) {name} · {reason}");
            for w in splash_windows.lock().unwrap().iter() {
                w.set_current_task(SharedString::from(&detail));
                w.set_progress(fraction);
                w.set_log_line_3(SharedString::from(format!("[WAIT] {name} ({reason})")));
            }
            let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                address: slot_addr("boot_progress", "startup"),
                content: SlotContent::Progress {
                    title: preview("开机启动队列", 64),
                    detail: preview(&detail, 192),
                    fraction,
                },
                reaction: None,
            }));
        }
        SchedulerEvent::Launched {
            index,
            total,
            name,
            pid,
            fraction,
        } => {
            if !silent {
                audio_engine.lock().unwrap().play_step_lock(index, total);
            }
            let pid_str = pid
                .map(|p| format!("PID {p}"))
                .unwrap_or_else(|| "OK".into());
            for w in splash_windows.lock().unwrap().iter() {
                w.set_completed_count(index as i32);
                w.set_progress(fraction);
                w.set_log_line_2(w.get_log_line_3());
                w.set_log_line_3(SharedString::from(format!("[OK] {name} -> {pid_str}")));
            }
            let _ = host_tx.send(HostCommand::UpsertSlot(SlotUpdate {
                address: slot_addr("boot_progress", "startup"),
                content: SlotContent::Progress {
                    title: preview("开机启动队列", 64),
                    detail: preview(&format!("已拉起 ({index}/{total}) {name}"), 192),
                    fraction,
                },
                reaction: None,
            }));
        }
        SchedulerEvent::Skipped {
            index,
            total,
            name,
            fraction,
        } => {
            for w in splash_windows.lock().unwrap().iter() {
                w.set_completed_count(index as i32);
                w.set_progress(fraction);
                w.set_log_line_3(SharedString::from(format!("[SKIP {index}/{total}] {name}")));
            }
        }
        SchedulerEvent::Failed {
            index,
            total,
            name,
            error,
            fraction,
        } => {
            for w in splash_windows.lock().unwrap().iter() {
                w.set_completed_count(index as i32);
                w.set_progress(fraction);
                w.set_log_line_3(SharedString::from(format!(
                    "[ERR {index}/{total}] {name}: {error}"
                )));
            }
        }
        SchedulerEvent::Finished {
            launched,
            total,
            elapsed_secs,
            failed,
            dry,
            aborted,
        } => {
            if !silent {
                let engine = audio_engine.lock().unwrap();
                engine.play_dock_whoosh();
                if !aborted {
                    engine.play_systems_online();
                }
            }
            dismiss_mecha_splashes(splash_windows);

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
                detail: preview("点击管理启动顺序、备份快照与机甲开屏动画", 192),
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
                            let _ = ui_tx.send(UiCommand::DismissSplash);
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
fn manager_hwnd(window: &slint::Window) -> Option<windows::Win32::Foundation::HWND> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    let raw = handle.window_handle().ok()?.as_raw();
    match raw {
        RawWindowHandle::Win32(h) => Some(windows::Win32::Foundation::HWND(h.hwnd.get() as *mut _)),
        _ => None,
    }
}

#[cfg(windows)]
fn embed_manager_window(
    win: &ManagerWindow,
    embed: rpc::PanelEmbed,
    embedded_parent: &mut Option<isize>,
    saved_style: &mut Option<isize>,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, IsWindow, SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow,
        GWL_STYLE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOZORDER, SWP_SHOWWINDOW,
        SW_SHOWNOACTIVATE, WS_BORDER, WS_CAPTION, WS_CHILD, WS_CLIPSIBLINGS, WS_DLGFRAME,
        WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_POPUP, WS_SYSMENU, WS_THICKFRAME,
    };

    let parent = HWND(embed.parent_hwnd as *mut _);
    if !unsafe { IsWindow(parent).as_bool() } {
        return;
    }
    win.set_embedded(true);
    let parent_key = embed.parent_hwnd as isize;
    let strip = (WS_POPUP.0
        | WS_CAPTION.0
        | WS_DLGFRAME.0
        | WS_THICKFRAME.0
        | WS_MINIMIZEBOX.0
        | WS_MAXIMIZEBOX.0
        | WS_SYSMENU.0
        | WS_BORDER.0) as isize;
    let enforce_child = |child: HWND,
                         embedded_parent: &mut Option<isize>,
                         saved_style: &mut Option<isize>| {
        unsafe {
            let current = GetWindowLongPtrW(child, GWL_STYLE);
            let _ = saved_style.get_or_insert(current);
            let child_style = (current & !strip) | (WS_CHILD.0 | WS_CLIPSIBLINGS.0) as isize;
            if current != child_style {
                SetWindowLongPtrW(child, GWL_STYLE, child_style);
            }
            if *embedded_parent != Some(parent_key) {
                let _ = SetParent(child, parent);
                *embedded_parent = Some(parent_key);
            }
        }
    };

    // 若 HWND 已存在，先切换为子窗口并挂接到宿主，避免首次 win.show() 闪出独立顶层窗口。
    if let Some(child) = manager_hwnd(win.window()) {
        enforce_child(child, embedded_parent, saved_style);
    }
    // 必须调用 Slint 的 win.show()，否则 Slint 内部仍认为窗口隐藏而不会创建渲染表面或绘制内容。
    if !win.window().is_visible() {
        let _ = win.show();
    }
    let Some(child) = manager_hwnd(win.window()) else {
        return;
    };
    // win.show() 后再次强制校验无标题栏子窗口样式，防止 winit 恢复装饰边框。
    enforce_child(child, embedded_parent, saved_style);
    let width = embed.width.max(1);
    let height = embed.height.max(1);
    unsafe {
        let _ = SetWindowPos(
            child,
            None,
            embed.x,
            embed.y,
            width,
            height,
            SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW,
        );
        let _ = ShowWindow(child, SW_SHOWNOACTIVATE);
    }
    win.window()
        .set_size(slint::PhysicalSize::new(width as u32, height as u32));
    win.window().request_redraw();
}

#[cfg(windows)]
fn detach_manager_window(
    win: &ManagerWindow,
    embedded_parent: &mut Option<isize>,
    saved_style: Option<isize>,
) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        SetParent, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_STYLE, SWP_FRAMECHANGED,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SW_HIDE, WS_VISIBLE,
    };

    if embedded_parent.take().is_some() {
        if let Some(child) = manager_hwnd(win.window()) {
            unsafe {
                let _ = ShowWindow(child, SW_HIDE);
                let _ = SetParent(child, HWND(std::ptr::null_mut()));
                if let Some(orig) = saved_style {
                    // 恢复原样式时清除 WS_VISIBLE，避免脱离瞬间闪出空白顶层窗口框。
                    SetWindowLongPtrW(child, GWL_STYLE, orig & !(WS_VISIBLE.0 as isize));
                    let _ = SetWindowPos(
                        child,
                        None,
                        0,
                        0,
                        820,
                        600,
                        SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    );
                }
            }
        }
        win.set_embedded(false);
        let _ = win.hide();
    }
}

#[cfg(windows)]
fn focus_parent_window(parent_key: isize) -> bool {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
    };

    let parent = HWND(parent_key as *mut _);
    unsafe {
        if !IsWindow(parent).as_bool() {
            return false;
        }
        let _ = ShowWindow(
            parent,
            if IsIconic(parent).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(parent);
        true
    }
}

#[cfg(windows)]
fn drag_standalone_window(window: &slint::Window) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
    use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, HTCAPTION, WM_NCLBUTTONDOWN};
    if let Some(hwnd) = manager_hwnd(window) {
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

#[cfg(not(windows))]
fn embed_manager_window(
    _win: &ManagerWindow,
    _embed: rpc::PanelEmbed,
    _embedded_parent: &mut Option<isize>,
    _saved_style: &mut Option<isize>,
) {
}

#[cfg(not(windows))]
fn detach_manager_window(
    _win: &ManagerWindow,
    _embedded_parent: &mut Option<isize>,
    _saved_style: Option<isize>,
) {
}

#[cfg(not(windows))]
fn focus_parent_window(_parent_key: isize) -> bool {
    false
}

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
        let wins = Rc::new(Mutex::new(Vec::new()));
        let audio = Rc::new(Mutex::new(MechaAudioEngine::new(0.0)));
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
                &wins,
                &audio,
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
        assert!(parsed.splash_enabled);
        assert!(parsed.multi_monitor_sync);
    }
}
