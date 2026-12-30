use std::{
    error::Error,
    sync::mpsc,
    time::{Duration, Instant},
};

use lumi_core::{
    avoidance::{self, ForegroundState},
    config::AppConfig,
    event::{LumiEvent, AudioFlow, DeviceAlertKind, PluginUiPayload, WirelessDevice},
    hot_reload,
    settings_ipc::{
        PREVIEW_END, PREVIEW_OFF, PREVIEW_ON, PREVIEW_REQUEST, PREVIEW_STATE, PREVIEW_TOGGLE,
        PREVIEW_UNAVAILABLE,
    },
    theme,
};
use lumi_island::{
    BubbleTone, IslandHit, IslandMode, IslandPage, IslandToast,
    bridge::{BridgeEvent, decode_media},
};
use lumi_mail::copy_code;
use lumi_plugin_host::{DevHost, HostPluginEvent, registry::PackKind};
use lumi_render::window::{
    OVERLAY_CAPTURE_LOST, OVERLAY_DPI_CHANGED, OVERLAY_MOUSE_CLICK, OVERLAY_MOUSE_LEAVE,
    OVERLAY_MOUSE_HWHEEL, OVERLAY_MOUSE_MOVE, OVERLAY_MOUSE_PRESS, OVERLAY_MOUSE_RCLICK,
    OVERLAY_MOUSE_WHEEL,
    overlay_point,
};
use lumi_taskbar::TaskbarController;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WAIT_FAILED, WAIT_OBJECT_0, WPARAM},
    System::Threading::{GetCurrentThreadId, INFINITE, WaitForSingleObject},
    UI::{Input::KeyboardAndMouse::GetCapture, WindowsAndMessaging::*},
};

use crate::{
    host::{
        ACTIVATE_EXISTING, BRIDGE_EVENTS, BUBBLE_TIMER, CHECK_FOREGROUND, COMPANION_EVENTS,
        COMPANION_TIMER,
        ConfigFile, DISPLAY_CHANGED, EventSink, HOVER_CHANGED, HOVER_TIMER, Host, Hotkeys,
        INDICATOR_TIMER, LYRIC_TIMER, LYRICS_READY, OLED_TIMER, OPEN_SETTINGS, OUTSIDE_CLICK,
        PACK_RELOAD_TIMER, PACKS_CHANGED, PANEL_TIMER, PLUGIN_TIMER, MANAGED_SLOT_TIMER, RECREATE_TRAY,
        RELOAD_TIMER, ROBOT_ACTIVITY_TIMER, ROBOT_BLINK_TIMER, SERVICE_EVENTS, SETTINGS_CHANGED, SETTINGS_SAVE_TIMER, SPECTRUM_EVENT,
        TOAST_TIMER, TRAY_ACTION, WinEventHook, autostart, open_config_directory, open_settings,
        open_update_dialog, open_update_settings, set_timer, tray,
    },
    modules::{island::Scene, visualizer::DesktopSpectrum},
    providers::{
        ExternalMedia, Lyrics, MediaSource, Services, SpectrumCapture, cycle_audio,
        select_endpoint, toggle_music_or_output_mute, wheel_volume,
    },
    runtime::{ModuleAction, ModuleRegistry, RuntimeContext},
};
const FEATURE_TICK_TIMER: usize = 31;

fn sync_feature_tick_timer(
    host: HWND,
    config: &AppConfig,
    animating: bool,
    needs_idle_tick: bool,
    current_ms: &mut Option<u32>,
) -> bool {
    let has_widgets = config.widgets.enabled && config.widgets.slots().contains(&true);
    let desired = if animating {
        Some(16)
    } else if config.aesthetics.ambient_particles != "off" {
        Some(33)
    } else if has_widgets || needs_idle_tick {
        // 空闲时仅做微秒级桌面指针命中检测（无脏位不重绘）；休眠模块返回 false 可彻底停掉定时器。
        Some(50)
    } else if config.aesthetics.auto_day_night_theme || config.aesthetics.hide_desktop_icons {
        Some(1000)
    } else {
        None
    };
    if *current_ms == desired {
        return true;
    }
    match desired {
        Some(ms) => {
            if let Err(error) = set_timer(host, FEATURE_TICK_TIMER, ms) {
                // 保留实际周期，下次同步时仍可重试。
                eprintln!("无法设置桌面组件刷新定时器：{error}");
                return false;
            }
        }
        None => {
            let _ = unsafe { KillTimer(host, FEATURE_TICK_TIMER) };
        }
    }
    *current_ms = desired;
    true
}

fn format_startup_connected_devices(devices: &[WirelessDevice]) -> Option<String> {
    let mut online = devices.iter().filter(|device| device.online);
    let first = online.next()?;
    let Some(second) = online.next() else {
        return Some(match first.lowest_battery() {
            Some(battery) => format!("{} · {}%", first.name, battery.percent),
            None => first.name.clone(),
        });
    };

    let count = 2 + online.count();
    if count == 2 {
        Some(format!("{}、{}", first.name, second.name))
    } else {
        Some(format!("{}、{} 等 {count} 台", first.name, second.name))
    }
}

pub fn run() -> Result<(), Box<dyn Error>> {
    let host = Host::new()?;
    let _panels = crate::host::panels::PanelWindows::new();
    let path = AppConfig::path()?;
    let welcome = crate::host::welcome::prepare(&path);
    if let Err(error) = lumi_plugin_host::migrate_legacy_configs(&path) {
        eprintln!("Unable to migrate legacy plugin configurations: {error}");
    }
    if let Err(error) = lumi_plugin_host::install_bundled_plugins(&path) {
        eprintln!("Unable to install bundled plugins: {error}");
    }
    let loaded = AppConfig::initialize(&path);
    let welcome = welcome.filter(|_| loaded.is_ok());
    let mut config = loaded.unwrap_or_else(|error| {
        eprintln!("Unable to read Lumi configuration: {error}");
        AppConfig::default()
    });
    lumi_core::proxy::set_follow_system(config.general.follow_system_proxy);
    let mut widget_writes = crate::host::config_store::WidgetWrites::default();
    let mut config_file = ConfigFile {
        persisted: config.clone(),
        pending: None,
    };
    let chat_dock = unsafe { RegisterWindowMessageW(lumi_core::settings_ipc::CHAT_DOCK) };
    let chat_face = unsafe { RegisterWindowMessageW(lumi_core::settings_ipc::CHAT_FACE) };
    let chat_open = unsafe { RegisterWindowMessageW(lumi_core::settings_ipc::CHAT_OPEN) };
    let preview_request_msg = unsafe { RegisterWindowMessageW(PREVIEW_REQUEST) };
    let preview_state_msg = unsafe { RegisterWindowMessageW(PREVIEW_STATE) };
    let mut preview_reply_to: Option<HWND> = None;
    let mut last_media_playing = false;
    let mut last_volume_state: Option<(u8, bool)> = None;
    let mut startup_device_notified = false;
    autostart::apply_process_priority(
        config.general.autostart && config.general.autostart_high_priority,
    );
    autostart::sync_autostart_async(
        config.general.autostart,
        config.general.autostart_high_priority,
        false,
    );
    let events = EventSink::new(unsafe { GetCurrentThreadId() });
    #[cfg(debug_assertions)]
    let _resource_monitor = crate::host::resources::start(&events);
    crate::assistant::start(events.clone());
    let mut services = Services::default();
    // 登录时让插件宿主与任务栏、音频及场景初始化并行，避免序控等待所有桌面服务。
    // configure 会复用已启动的宿主，启动失败时仍可重试。
    if std::env::args_os().any(|arg| arg == "--lumi-login") {
        services.configure_dev_plugins(&config, events.thread);
    }
    let config_events = events.clone();
    let _watcher = hot_reload::watch(&path, move |event| config_events.send(event))?;
    let _foreground = WinEventHook::new(EVENT_SYSTEM_FOREGROUND)?;
    let _location = WinEventHook::new(EVENT_OBJECT_LOCATIONCHANGE)?;
    let _window_visibility = [
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_HIDE,
        EVENT_OBJECT_DESTROY,
        EVENT_OBJECT_CLOAKED,
        EVENT_OBJECT_UNCLOAKED,
        EVENT_SYSTEM_MINIMIZESTART,
        EVENT_SYSTEM_MINIMIZEEND,
    ]
    .into_iter()
    .map(WinEventHook::new)
    .collect::<Result<Vec<_>, _>>()?;

    let mut light_taskbar = theme::is_system_light_theme();
    lumi_taskbar::recover_layout();
    let mut taskbar = TaskbarController::new(host.0);
    let mut taskbar_feedback = super::taskbar::Feedback::default();
    taskbar.configure(
        &config.taskbar,
        config.general.game_mode_suspend,
        light_taskbar,
    );
    let mut tray = tray::Tray::new(host.0, light_taskbar)?;
    let mut show_windows = true;
    let mut foreground = avoidance::foreground_window(unsafe { GetForegroundWindow() });
    let _session_guard = lumi_core::diag_log::RuntimeSessionGuard::enter();
    let mut scene = Scene::new(host.0, &config.island, events.clone());
    if _session_guard.unclean_previous {
        taskbar.shell_changed();
        scene.refresh_dock_work_areas();
    }
    scene.state.sync_monitor_settings(
        &config.island, &config.quota, &config.devices, &config.weather,
    );
    scene.configure_dock(&config);
    services.reload_packs(&config, &path, events.thread);
    scene.set_light_mode(services.light_mode(&config), false);
    let mut hotkeys = Hotkeys::new(host.0);
    hotkeys.register_with_plugins(&config, &services.declared_plugin_hotkeys());
    let mut lyrics = Lyrics::default();
    if config.island.enabled {
        scene.refresh_endpoints(&config.audio);
    }
    scene.set_visibility(host.0, &config, show_windows, foreground)?;
    services.configure_devices(&config, None, &events, &path);
    services.configure_mail_quota(&config, None, events.thread);
    services.configure(host.0, &config, None, &events)?;
    scene.flush_dock();
    services.sync_loopback(&scene, &config, &events);
    let mut registry = ModuleRegistry::build_default();
    let mut feature_tick_ms: Option<u32> = None;
    {
        let mut ctx = RuntimeContext {
            host: host.0,
            config: &config,
            config_path: &path,
            events: &events,
        };
        registry.on_config(&config, None, &mut ctx);
        if !sync_feature_tick_timer(
            host.0,
            &config,
            false,
            registry.wants_idle_tick(),
            &mut feature_tick_ms,
        ) {
            // 定时器耗尽时仍绘制首帧，避免已启用的组件一直不可见。
            registry.tick_features(Instant::now(), &mut ctx);
        }
    }

    let mut available_update: Option<String> = None;
    let (update_tx, update_rx) = mpsc::channel::<String>();
    {
        let wake_thread = events.thread;
        std::thread::spawn(move || {
            // 延迟 4 秒静默检查主程序更新，避免影响启动速度。
            std::thread::sleep(Duration::from_secs(4));
            if let Ok(lumi_plugin_host::app_update::UpdateCheckResult::Available(info)) =
                lumi_plugin_host::app_update::check_latest(env!("CARGO_PKG_VERSION"))
                && update_tx.send(info.version).is_ok()
            {
                let _ = unsafe {
                    PostThreadMessageW(wake_thread, SERVICE_EVENTS, WPARAM(0), LPARAM(0))
                };
            }
        });
    }

    let greeting = welcome.and_then(|pending| crate::host::welcome::launch(pending, events.thread));
    let mut message = MSG::default();
    loop {
        if greeting.as_ref().is_some_and(|rx| rx.try_recv().is_ok())
            && config.island.enabled && scene.visible && scene.overlays_allowed
        {
            let _ = scene.show_toast(host.0, &config.island, "以后我就在这里啦", "有事随时找我。".into());
        }
        taskbar_feedback.sync(host.0, &taskbar, &config, &mut scene, &mut tray);
        if let Ok(new_version) = update_rx.try_recv() {
            available_update = Some(new_version.clone());
            let title = format!("发现新版本 v{new_version}");
            if config.island.enabled && scene.visible {
                let _ = scene.show_toast(
                    host.0,
                    &config.island,
                    &title,
                    "已弹出版本更新窗口，可直接在线升级".into(),
                );
            }
            let _ = tray.show_toast(
                &format!("Lumi {title}"),
                "右键托盘图标点击「发现新版本」即可在线更新",
            );
            open_update_dialog();
        }
        // Win32 模态循环（如托盘右键 TrackPopupMenu）会吞掉 PostThreadMessageW 投递的
        // BRIDGE_EVENTS 导致 SlotHub::dirty 长期置位；每轮阻塞前补偿同步可保证插件卸载与更新即时生效。
        if services.dev_plugins.as_ref().is_some_and(DevHost::has_pending_updates)
            && sync_dev_plugins(&mut scene, &mut services, &mut hotkeys, host.0, &config)?
            && config.island.enabled
        {
            scene.redraw(host.0, &config.island)?;
        }
        events.queue.recover();
        crate::host::hooks::recover_foreground_check();
        if let Some(wnp) = &services.wnp {
            wnp.events.recover();
        }
        let island_frame = scene.running_frames.as_ref().map(|timer| timer.handle());
        let dock_frame = scene.dock.frame_handle();
        if let Some(first) = island_frame.or(dock_frame) {
            let handles = [first, dock_frame.unwrap_or_default()];
            let count = usize::from(island_frame.is_some()) + usize::from(dock_frame.is_some());
            let ready = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&handles[..count]),
                    INFINITE,
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            if ready == WAIT_FAILED {
                return Err(windows::core::Error::from_win32().into());
            }
            let island_ready = island_frame.is_some_and(|handle| {
                ready == WAIT_OBJECT_0 || unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0
            });
            let dock_ready = dock_frame.is_some_and(|handle| {
                ready.0 == WAIT_OBJECT_0.0 + u32::from(island_frame.is_some())
                    || (island_ready && unsafe { WaitForSingleObject(handle, 0) } == WAIT_OBJECT_0)
            });
            if island_ready {
                scene.frame(host.0, &config, &services)?;
                if let Some(extensions) = &services.dev_plugins {
                    extensions.set_sidecar_anchor(if scene.visible && !scene.settings_preview {
                        scene.sidecar_anchor
                    } else {
                        None
                    });
                }
                scene.flush_audio_endpoints(&config);
                // 岛帧刚提交后距下一帧截止时间最充裕，按节流与帧预算补绘被延后的桌面频谱。
                scene.flush_deferred_spectrum(host.0, &config);
                // 桌面模块由 FEATURE_TICK_TIMER 独立驱动，避免随灵动岛刷新率重复轮询。
            }
            if dock_ready {
                scene.frame_dock();
            }
            if !unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
                continue;
            }
        } else if unsafe { GetMessageW(&mut message, None, 0, 0) }.0 == -1 {
            return Err(windows::core::Error::from_win32().into());
        }
        if message.message == WM_QUIT {
            break;
        }
        if taskbar.handle_message(&message) {
            continue;
        }
        match scene.dock.message(&message, &path, &config) {
            Ok(true) => {
                while let Some(updated) = scene.dock.take_bar_update() {
                    for dock in [&mut config.dock, &mut config_file.persisted.dock] {
                        if let Some(bar) = dock.bars.iter_mut().find(|bar| bar.id == updated.id) {
                            bar.clone_from(&updated);
                        }
                    }
                }
                scene.flush_dock();
                continue;
            }
            Ok(false) => {}
            Err(error) => eprintln!("Unable to handle a Dock event: {error}"),
        }
        let mut local_edit = false;
        let mut save_now = false;
        if preview_request_msg != 0
            && message.message == preview_request_msg
            && message.hwnd == host.0
        {
            let reply = HWND(message.lParam.0 as *mut _);
            let reply_opt = (!reply.is_invalid()).then_some(reply);
            match message.wParam.0 {
                PREVIEW_END => {
                    preview_reply_to = None;
                    if scene.settings_preview {
                        scene.settings_preview = false;
                        scene.state.collapse();
                        scene.set_visibility(host.0, &config, show_windows, foreground)?;
                    }
                    if let Some(target) = reply_opt
                        && preview_state_msg != 0
                    {
                        let _ = unsafe {
                            PostMessageW(target, preview_state_msg, WPARAM(PREVIEW_OFF), LPARAM(0))
                        };
                    }
                }
                PREVIEW_TOGGLE => {
                    if !config.island.enabled || !show_windows || !scene.overlays_allowed {
                        if let Some(target) = reply_opt
                            && preview_state_msg != 0
                        {
                            let _ = unsafe {
                                PostMessageW(
                                    target,
                                    preview_state_msg,
                                    WPARAM(PREVIEW_UNAVAILABLE),
                                    LPARAM(0),
                                )
                            };
                        }
                    } else {
                        scene.settings_preview = scene.state.mode() != IslandMode::Expanded;
                        preview_reply_to = scene.settings_preview.then_some(reply).filter(|h| !h.is_invalid());
                        if scene.settings_preview {
                            scene.state.set_interaction(true, false);
                            scene.state.toggle_expand();
                            scene.state.play_entrance(&config.island);
                            scene.refresh_endpoints(&config.audio);
                        } else {
                            scene.state.collapse();
                        }
                        scene.set_visibility(host.0, &config, show_windows, foreground)?;
                        if let Some(target) = reply_opt
                            && preview_state_msg != 0
                        {
                            let state = if scene.settings_preview {
                                PREVIEW_ON
                            } else {
                                PREVIEW_OFF
                            };
                            let _ = unsafe {
                                PostMessageW(target, preview_state_msg, WPARAM(state), LPARAM(0))
                            };
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        let mut event = match message.message {
            SERVICE_EVENTS => {
                {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    registry.poll_providers(&mut ctx);
                }
                let mut refresh = false;
                let mut redraw = false;
                let mut media_changed = false;
                for event in events.queue.take() {
                    {
                        let mut ctx = RuntimeContext {
                            host: host.0,
                            config: &config,
                            config_path: &path,
                            events: &events,
                        };
                        registry.dispatch_event(&event, &mut ctx);
                    }
                    match event {
                        LumiEvent::AssistantTimer(text) => {
                            scene.state.assistant_timer = text;
                            redraw = true;
                        }
                        LumiEvent::AssistantUpdate => {
                            if let Some((text, target)) = crate::assistant::notice()
                                && scene.island_allowed && scene.visible && scene.overlays_allowed
                                && !foreground.fullscreen_on(scene.monitor)
                            {
                                let _ = scene.assistant_feedback(host.0, &config.island, &text, target);
                                redraw = true;
                            }
                        }
                        LumiEvent::ConfigChanged => set_timer(
                            host.0,
                            RELOAD_TIMER,
                            hot_reload::DEBOUNCE.as_millis() as u32,
                        )?,
                        LumiEvent::DeviceUpdated(devices) if config.devices.enabled => {
                            if !startup_device_notified
                                && let Some(detail) = format_startup_connected_devices(&devices)
                            {
                                startup_device_notified = true;
                                if scene.island_allowed
                                    && !foreground.fullscreen_on(scene.monitor)
                                {
                                    scene.show_system_feedback(
                                        host.0,
                                        &config.island,
                                        "设备已连接",
                                        detail,
                                        BubbleTone::Success,
                                    )?;
                                    redraw = true;
                                }
                            }
                            redraw |= scene.state.update_wireless_devices(devices);
                        }
                        LumiEvent::DeviceAlert { name, kind } if config.devices.enabled => {
                            let (title, detail) = match kind {
                                DeviceAlertKind::Connected => ("外设已连接", name),
                                DeviceAlertKind::Disconnected => ("外设已断开", name),
                                DeviceAlertKind::Offline => ("外设已离线", name),
                                DeviceAlertKind::ChargingStarted { percent } => (
                                    "外设开始充电",
                                    percent.map_or(name.clone(), |p| format!("{name} · ⚡{p}%")),
                                ),
                                DeviceAlertKind::ChargingStopped { percent } => (
                                    "外设已停止充电",
                                    percent.map_or(name.clone(), |p| format!("{name} · {p}%")),
                                ),
                                DeviceAlertKind::FullyCharged => (
                                    "外设已充满电",
                                    format!("{name} · 100%"),
                                ),
                                DeviceAlertKind::LowBattery { percent } => {
                                    ("外设电量低", format!("{name} · {percent}%"))
                                }
                            };
                            if scene.island_allowed && !foreground.fullscreen_on(scene.monitor) {
                                if matches!(kind, DeviceAlertKind::LowBattery { .. }) {
                                    scene.show_toast(host.0, &config.island, title, detail)?;
                                } else {
                                    let tone = match kind {
                                        DeviceAlertKind::Connected
                                        | DeviceAlertKind::ChargingStarted { .. }
                                        | DeviceAlertKind::FullyCharged => BubbleTone::Success,
                                        DeviceAlertKind::Disconnected
                                        | DeviceAlertKind::Offline => BubbleTone::Warning,
                                        _ => BubbleTone::Info,
                                    };
                                    scene.show_system_feedback(
                                        host.0,
                                        &config.island,
                                        title,
                                        detail,
                                        tone,
                                    )?;
                                }
                                scene.state.on_device_alert(kind);
                                redraw = true;
                            }
                        }
                        LumiEvent::AudioEndpointsChanged => refresh = true,
                        LumiEvent::AudioDefaultChanged { flow, .. } => {
                            if flow == AudioFlow::Render
                                && let Some(capture) = &services.loopback
                            {
                                capture.reconnect();
                            }
                            refresh = true;
                        }
                        LumiEvent::MediaUpdated(media) if services.smtc.is_some() => {
                            let snapshot = &mut services.smtc_snapshot;
                            let same_track = match (&snapshot.0, &media) {
                                (Some(old), Some(new)) => {
                                    old.source_app == new.source_app
                                        && old.title == new.title
                                        && old.artist == new.artist
                                        && old.album == new.album
                                }
                                (None, None) => true,
                                _ => false,
                            };
                            if !same_track {
                                snapshot.1 = None;
                            }
                            snapshot.0 = media;
                            if services.media_source == MediaSource::Smtc {
                                media_changed |= scene.update_media(
                                    snapshot.0.clone(),
                                    false,
                                    &config.visualizer,
                                );
                                redraw |= media_changed && config.island.enabled;
                            }
                        }
                        LumiEvent::MediaProgressUpdated(progress) if services.smtc.is_some() => {
                            services.smtc_snapshot.1 = progress;
                            if services.media_source == MediaSource::Smtc {
                                redraw |= scene.update_media_progress(progress, &config.island);
                            }
                        }
                        LumiEvent::SystemIndicator(indicator)
                            if config.island.enabled && config.island.show_system_indicators =>
                        {
                            match &indicator {
                                lumi_core::event::SystemIndicatorEvent::Volume { level, muted } => {
                                    let pct = (*level * 100.0).round() as u8;
                                    scene.state.on_volume_indicator(pct, *muted);
                                    let prev = last_volume_state.replace((pct, *muted));
                                    if let Some((prev_pct, prev_muted)) = prev {
                                        if *muted && !prev_muted {
                                            scene.push_volume_edge(
                                                crate::modules::island::VolumeEdge::Muted,
                                            );
                                        } else if !*muted
                                            && pct >= 90
                                            && (prev_muted || prev_pct < 90)
                                        {
                                            scene.push_volume_edge(
                                                crate::modules::island::VolumeEdge::TooLoud,
                                            );
                                        }
                                    }
                                }
                                lumi_core::event::SystemIndicatorEvent::Power { on_ac: true, .. } => {
                                    scene.state.robot.event_react(
                                        lumi_core::expressions::Expression::Charging,
                                        2.2,
                                    );
                                }
                                _ => {}
                            }
                            redraw |= services.indicator(
                                host.0,
                                &mut scene,
                                indicator,
                                &config.island,
                            )?;
                        }
                        LumiEvent::WeatherUpdated(snapshot) => {
                            redraw |= scene.state.update_weather(snapshot);
                        }
                        LumiEvent::MailboxUpdated(snapshot) => {
                            redraw |= scene.state.update_mailbox(snapshot, Instant::now());
                        }
                        LumiEvent::MailPreviewLoaded { key, body } => {
                            redraw |= scene.state.update_mail_detail(&key, body);
                        }
                        LumiEvent::OtpDetected(alert) => {
                            if config.island.enabled {
                                scene.state.show_otp(alert, Instant::now());
                                redraw = true;
                            }
                        }
                        LumiEvent::WorkspaceUpdated(preview) => {
                            redraw |= scene.state.on_workspace_updated(preview);
                        }
                        LumiEvent::IslandFileDragHover(hovering) => {
                            redraw |= scene.state.on_file_drag_hover(hovering);
                        }
                        LumiEvent::IslandShelfFilled(preview) => {
                            redraw |= scene.show_collected_files(preview);
                        }
                        LumiEvent::WallpaperApplied { id, title, light } => {
                            config.wallpaper.last_wallpaper_id = id;
                            config.wallpaper.theme_override = light;
                            scene.set_light_mode(services.light_mode(&config), true);
                            save_now = !config_file.schedule(host.0);
                            if save_now {
                                config_file.pending = Some(Instant::now());
                            }
                            if scene.island_allowed {
                                scene.show_system_feedback(
                                    host.0,
                                    &config.island,
                                    "壁纸已切换",
                                    title,
                                    BubbleTone::Success,
                                )?;
                                scene.state.on_wallpaper_applied();
                                redraw = true;
                            }
                        }
                        LumiEvent::WallpaperThemeChanged(override_light) => {
                            config.wallpaper.theme_override = override_light;
                            let next_light = services.light_mode(&config);
                            if scene.set_light_mode(next_light, true) {
                                redraw |= config.island.enabled;
                            }
                        }
                        LumiEvent::DesktopWidgetsUpdated(widgets) => {
                            if config.widgets != *widgets {
                                let old = std::mem::replace(&mut config.widgets, *widgets);
                                widget_writes.submit(&path, &events, old, config.widgets.clone());
                            }
                        }
                        LumiEvent::DesktopLyricsUpdated(lyrics_cfg) => {
                            if config.lyrics != *lyrics_cfg {
                                config.lyrics = *lyrics_cfg;
                                local_edit = true;
                                let _ = config_file.schedule(host.0);
                                let sync = lyrics.sync_track(
                                    &mut scene.state,
                                    &config,
                                    events.thread,
                                    services.external_timeline(),
                                );
                                if let Some(shared) = sync.broadcast {
                                    let mut ctx = RuntimeContext {
                                        host: host.0,
                                        config: &config,
                                        config_path: &path,
                                        events: &events,
                                    };
                                    registry.dispatch_event(
                                        &LumiEvent::LyricsUpdated(shared),
                                        &mut ctx,
                                    );
                                }
                                sync_feature_tick_timer(
                                    host.0,
                                    &config,
                                    false,
                                    registry.wants_idle_tick(),
                                    &mut feature_tick_ms,
                                );
                            }
                        }
                        LumiEvent::MediaControl(cmd) => {
                            match cmd {
                                lumi_core::event::MediaControlCommand::Previous => {
                                    services.control(IslandHit::MediaPrev);
                                }
                                lumi_core::event::MediaControlCommand::TogglePlayPause => {
                                    services.control(IslandHit::MediaPlayPause);
                                }
                                lumi_core::event::MediaControlCommand::Next => {
                                    services.control(IslandHit::MediaNext);
                                }
                                lumi_core::event::MediaControlCommand::Seek(seconds) => {
                                    if seconds.is_finite() && seconds >= 0.0 {
                                        if services.media_source != MediaSource::Smtc {
                                            let _ = services.seek_external(
                                                seconds,
                                                scene.state.seek_duration(),
                                            );
                                        } else if let Some(smtc) = &services.smtc {
                                            let _ = smtc.seek(seconds);
                                        }
                                    }
                                }
                            }
                        }
                        LumiEvent::OpenCompanionChat => {
                            if config.island.enabled {
                                let _ = crate::modules::chat::dock(
                                    &mut scene,
                                    host.0,
                                    &config.island,
                                    true,
                                );
                            } else {
                                crate::host::panels::open_panel(
                                    lumi_core::settings_ipc::CHAT_TITLE,
                                    "--chat",
                                );
                            }
                        }
                        _ => {}
                    }
                }
                if media_changed {
                    let sync = lyrics.sync_track(
                        &mut scene.state,
                        &config,
                        events.thread,
                        services.external_timeline(),
                    );
                    if let Some(shared) = sync.broadcast {
                        let mut ctx = RuntimeContext {
                            host: host.0,
                            config: &config,
                            config_path: &path,
                            events: &events,
                        };
                        registry.dispatch_event(&LumiEvent::LyricsUpdated(shared), &mut ctx);
                    }
                }
                if refresh {
                    scene.audio_endpoints_refreshed = true;
                    if config.island.enabled {
                        redraw |= scene.refresh_endpoints(&config.audio);
                    }
                }
                if redraw {
                    scene.redraw(host.0, &config.island)?;
                }
                sync_feature_tick_timer(
                    host.0,
                    &config,
                    false,
                    registry.wants_idle_tick(),
                    &mut feature_tick_ms,
                );
                None
            }
            COMPANION_EVENTS => {
                let mail = services.mail.iter().flat_map(|(_, receiver)| receiver.try_iter());
                let quota = services.quota.iter().flat_map(|(_, receiver)| receiver.try_iter());
                let mut redraw = false;
                for event in mail.chain(quota) {
                    match event {
                        LumiEvent::OtpDetected(alert) => {
                            if config.island.enabled {
                                scene.state.show_otp(alert, Instant::now());
                                redraw = true;
                            }
                        }
                        LumiEvent::QuotaUpdated(items) => redraw |= scene.state.update_quota(items),
                        _ => {}
                    }
                }
                if redraw && config.island.enabled {
                    scene.redraw(host.0, &config.island)?;
                }
                None
            }
            PACKS_CHANGED => {
                set_timer(host.0, PACK_RELOAD_TIMER, hot_reload::DEBOUNCE.as_millis() as u32)?;
                None
            }
            BRIDGE_EVENTS => {
                let mut redraw = sync_dev_plugins(&mut scene, &mut services, &mut hotkeys, host.0, &config)?;
                let mut pipe_updated = false;
                let mut wnp_updated = false;
                if let Some(bridge) = &services.bridge {
                    let updates = bridge.take_updates();
                    if let Some(media) = updates.media {
                        services.pipe_snapshot = media.map(|(media, progress)| {
                            let (info, timeline) = decode_media(media);
                            ExternalMedia { info, progress, timeline }
                        });
                        pipe_updated = true;
                    }
                    for event in updates.ui {
                        if let LumiEvent::PluginPayload(payload) = event {
                            redraw |= scene.apply_plugin_payload(host.0, &config, payload)?;
                        }
                    }
                    scene.sync_plugin_timer(host.0, updates.next_expiration)?;
                }
                if let Some(connection) = &services.wnp {
                    for event in connection.events.take() {
                        match event {
                            BridgeEvent::MediaUpdated(info, progress, timeline) => {
                                services.wnp_snapshot = Some(ExternalMedia { info, progress, timeline });
                                wnp_updated = true;
                            }
                            BridgeEvent::MediaCleared => wnp_updated |= services.wnp_snapshot.take().is_some(),
                            BridgeEvent::Toast { title, detail, duration_ms } => {
                                scene.state.show_toast(IslandToast {
                                    title, detail,
                                    expires_at: Instant::now() + Duration::from_millis(u64::from(duration_ms)),
                                });
                                scene.arm_toast(host.0)?;
                                redraw = true;
                            }
                        }
                    }
                }
                redraw |=
                    services.sync_media_source(&mut scene, &config, pipe_updated, wnp_updated);
                if pipe_updated || wnp_updated {
                    {
                        let mut ctx = RuntimeContext {
                            host: host.0,
                            config: &config,
                            config_path: &path,
                            events: &events,
                        };
                        if let Some((_, ext)) = services.active_external() {
                            registry.dispatch_event(
                                &LumiEvent::MediaUpdated(Some(ext.info.clone())),
                                &mut ctx,
                            );
                            registry.dispatch_event(
                                &LumiEvent::MediaProgressUpdated(ext.progress),
                                &mut ctx,
                            );
                        } else {
                            registry.dispatch_event(
                                &LumiEvent::MediaUpdated(services.smtc_snapshot.0.clone()),
                                &mut ctx,
                            );
                            registry.dispatch_event(
                                &LumiEvent::MediaProgressUpdated(services.smtc_snapshot.1),
                                &mut ctx,
                            );
                        }
                    }
                    let sync = lyrics.sync_track(
                        &mut scene.state,
                        &config,
                        events.thread,
                        services.external_timeline(),
                    );
                    redraw |= sync.redraw;
                    if let Some(shared) = sync.broadcast {
                        let mut ctx = RuntimeContext {
                            host: host.0,
                            config: &config,
                            config_path: &path,
                            events: &events,
                        };
                        registry.dispatch_event(&LumiEvent::LyricsUpdated(shared), &mut ctx);
                    }
                }
                if redraw && config.island.enabled {
                    scene.redraw(host.0, &config.island)?;
                }
                sync_feature_tick_timer(
                    host.0,
                    &config,
                    false,
                    registry.wants_idle_tick(),
                    &mut feature_tick_ms,
                );
                None
            }
            LYRICS_READY => {
                let sync = lyrics.apply_result(&mut scene.state);
                if let Some(shared) = sync.broadcast {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    registry.dispatch_event(&LumiEvent::LyricsUpdated(shared), &mut ctx);
                }
                if sync.redraw && config.island.enabled {
                    scene.redraw(host.0, &config.island)?;
                }
                sync_feature_tick_timer(
                    host.0,
                    &config,
                    false,
                    registry.wants_idle_tick(),
                    &mut feature_tick_ms,
                );
                None
            }
            SPECTRUM_EVENT => {
                // 合并线程队列中积压的频谱通知，本轮只读取并处理最新一帧。
                let mut extra = MSG::default();
                while unsafe {
                    PeekMessageW(
                        &mut extra,
                        HWND(-1isize as *mut _),
                        SPECTRUM_EVENT,
                        SPECTRUM_EVENT,
                        PM_REMOVE,
                    )
                }
                .as_bool()
                {}
                match services.loopback.as_ref().and_then(SpectrumCapture::take) {
                    Some(LumiEvent::SpectrumReady(bars)) => {
                        if config.widgets.enabled && config.widgets.shows(1) {
                            let mut ctx = RuntimeContext {
                                host: host.0,
                                config: &config,
                                config_path: &path,
                                events: &events,
                            };
                            registry.dispatch_event(&LumiEvent::SpectrumReady(bars), &mut ctx);
                        }
                        scene.state.audio_energy = bars[..8].iter().copied().fold(0.0, f32::max);
                        scene.dock.on_spectrum(Some(bars));
                        scene.update_spectrum(host.0, &config, bars)?;
                    }
                    Some(LumiEvent::SpectrumIdle) => {
                        if config.widgets.enabled && config.widgets.shows(1) {
                            let mut ctx = RuntimeContext {
                                host: host.0,
                                config: &config,
                                config_path: &path,
                                events: &events,
                            };
                            registry.dispatch_event(&LumiEvent::SpectrumIdle, &mut ctx);
                        }
                        scene.state.audio_energy = 0.0;
                        scene.dock.on_spectrum(None);
                        scene.idle_spectrum(host.0, &config)?;
                    }
                    _ => {}
                }
                None
            }
            WM_TIMER if message.hwnd == host.0 => match message.wParam.0 {
                crate::modules::visualizer::SPECTRUM_IDLE_TIMER => {
                    scene.tick_spectrum_idle(host.0, &config).map(|visualizer| {
                        let mut updated = config.clone();
                        updated.visualizer = visualizer;
                        local_edit = true;
                        LumiEvent::ConfigReloaded(Box::new(updated))
                    })
                }
                FEATURE_TICK_TIMER => {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    let animating = registry.tick_features(Instant::now(), &mut ctx);
                    sync_feature_tick_timer(
                        host.0,
                        &config,
                        animating,
                        registry.wants_idle_tick(),
                        &mut feature_tick_ms,
                    );
                    None
                }
                ROBOT_ACTIVITY_TIMER => {
                    scene.poll_robot_activity(host.0, &config.island)?;
                    None
                }
                ROBOT_BLINK_TIMER => {
                    let _ = unsafe { KillTimer(host.0, ROBOT_BLINK_TIMER) };
                    scene.robot_blink_timer = false;
                    scene.state.robot.blink();
                    scene.sync_frames()?;
                    None
                }
                PACK_RELOAD_TIMER => {
                    let _ = unsafe { KillTimer(host.0, PACK_RELOAD_TIMER) };
                    if config.plugins.enabled {
                        let old_hid = services.packs.first(PackKind::Hid).cloned();
                        services.reload_packs(&config, &path, events.thread);
                        if old_hid.is_some() || services.packs.first(PackKind::Hid).is_some() {
                            services.devices = None;
                            services.configure_devices(&config, None, &events, &path);
                        }
                        scene.set_light_mode(services.light_mode(&config), true);
                        scene.sync_dock(&config);
                        scene.redraw(host.0, &config.island)?;
                    }
                    None
                }
                MANAGED_SLOT_TIMER => {
                    scene.tick_managed_slots(host.0)?;
                    if config.island.enabled { scene.redraw(host.0, &config.island)?; }
                    None
                }
                PLUGIN_TIMER => {
                    let _ = unsafe { KillTimer(host.0, PLUGIN_TIMER) };
                    scene.plugin_timer = None;
                    let _ = unsafe { PostThreadMessageW(events.thread, BRIDGE_EVENTS, WPARAM(0), LPARAM(0)) };
                    None
                }
                COMPANION_TIMER => {
                    if scene.state.pending_otp(Instant::now()).is_none() {
                        scene.state.clear_otp();
                    }
                    if scene.visible {
                        scene.redraw(host.0, &config.island)?;
                    }
                    None
                }
                RELOAD_TIMER => {
                    let _ = unsafe { KillTimer(host.0, RELOAD_TIMER) };
                    match widget_writes.ready(&path, &events) {
                        Ok(true) => config_file.reload(&path),
                        Ok(false) => {
                            set_timer(host.0, RELOAD_TIMER, hot_reload::DEBOUNCE.as_millis() as u32)?;
                            None
                        }
                        Err(()) => {
                            let _ = tray.show_toast("Lumi 微光", "组件布局保存失败，已恢复上次保存的布局。");
                            config_file.reload(&path).or_else(|| {
                                let mut restored = config.clone();
                                restored.widgets = config_file.persisted.widgets.clone();
                                Some(LumiEvent::ConfigReloaded(Box::new(restored)))
                            })
                        }
                    }
                }
                SETTINGS_SAVE_TIMER => {
                    save_now = config_file
                        .pending
                        .is_none_or(|deadline| Instant::now() >= deadline);
                    None
                }
                OLED_TIMER => {
                    if let Some(step) = &mut scene.oled_offset {
                        *step = (*step + 1) % 4;
                        scene.redraw(host.0, &config.island)?;
                    }
                    None
                }
                TOAST_TIMER => {
                    let _ = unsafe { KillTimer(host.0, TOAST_TIMER) };
                    if scene.state.expire_toast(Instant::now()) {
                        scene.redraw(host.0, &config.island)?;
                    } else {
                        scene.arm_toast(host.0)?;
                    }
                    None
                }
                BUBBLE_TIMER => {
                    scene.on_bubble_timer(host.0, &config.island)?;
                    None
                }
                HOVER_TIMER => {
                    scene.check_hover(host.0, &config)?;
                    None
                }
                LYRIC_TIMER => {
                    if scene.lyric_deadline.take().is_some() {
                        let _ = unsafe { KillTimer(host.0, LYRIC_TIMER) };
                        scene.redraw(host.0, &config.island)?;
                    }
                    None
                }
                PANEL_TIMER => {
                    if scene.panel_timer.take().is_some() {
                        let _ = unsafe { KillTimer(host.0, PANEL_TIMER) };
                        scene.redraw(host.0, &config.island)?;
                    }
                    None
                }
                INDICATOR_TIMER => {
                    if let Some(indicators) = &mut services.indicators {
                        indicators.poll(|event| events.send(event));
                    }
                    None
                }
                _ => None,
            },
            WM_HOTKEY if message.hwnd == host.0 => {
                match hotkeys.action(message.wParam, message.lParam) {
                    Some(crate::host::hotkeys::HotkeyAction::Audio(flow)) => {
                        cycle_audio(host.0, &mut scene, &config, flow)?;
                    }
                    Some(crate::host::hotkeys::HotkeyAction::OpenChat) => {
                        crate::host::panels::open_panel(
                            lumi_core::settings_ipc::CHAT_TITLE,
                            "--chat",
                        );
                    }
                    Some(crate::host::hotkeys::HotkeyAction::Plugin {
                        plugin_id,
                        hotkey_id,
                    }) => {
                        services.dispatch_plugin_hotkey(&plugin_id, &hotkey_id);
                    }
                    None => {}
                }
                None
            }
            CHECK_FOREGROUND | SETTINGS_CHANGED => {
                // 先取走本批通知，刷新过程中出现的窗口变化可再次唤醒。
                if message.message == CHECK_FOREGROUND && !crate::host::hooks::take_foreground_check() {
                    continue;
                }
                if message.message == SETTINGS_CHANGED {
                    scene.refresh_companion_motion(&config.island);
                    scene.refresh_dock_displays(&config);
                    scene.refresh_dock_work_areas();
                    if let Some(spectrum) = &mut scene.spectrum {
                        spectrum.placement = None;
                        spectrum.drag = None;
                    }
                    if let Some(plugins) = &services.dev_plugins {
                        plugins.sync_surfaces(&config);
                    }
                    let current_taskbar = theme::is_system_light_theme();
                    if current_taskbar != light_taskbar {
                        light_taskbar = current_taskbar;
                        if let Err(error) = tray.update_theme(light_taskbar) {
                            eprintln!("Unable to update the tray icon: {error}");
                        }
                    }
                    scene.set_light_mode(services.light_mode(&config), true);
                }
                if message.message == SETTINGS_CHANGED {
                    taskbar.configure(
                        &config.taskbar,
                        config.general.game_mode_suspend,
                        light_taskbar,
                    );
                }
                if message.message == SETTINGS_CHANGED && message.wParam.0 != 0 {
                    taskbar.shell_changed();
                } else {
                    taskbar.window_changed();
                }
                let current = avoidance::foreground_window(unsafe { GetForegroundWindow() });
                let visibility_changed = current.state != foreground.state
                    || current.monitor != foreground.monitor
                    || current.fullscreen_on(scene.monitor) != foreground.fullscreen_on(scene.monitor);
                foreground = current;
                if visibility_changed || message.message == SETTINGS_CHANGED {
                    if visibility_changed {
                        scene.state.on_fullscreen_changed(current.fullscreen_on(scene.monitor));
                    }
                    scene.set_visibility(host.0, &config, show_windows, foreground)?;
                } else {
                    scene.update_foreground_geometry(host.0, &config, foreground)?;
                    if !config.visualizer.topmost {
                        scene.pin_desktop_spectrum(config.visualizer.can_edit_layout());
                    }
                    scene.sync_dock(&config);
                }
                None
            }
            ACTIVATE_EXISTING if message.hwnd == host.0 => {
                const TEXT: &str = "Lumi 已在运行";
                if avoidance::foreground_state() == ForegroundState::Desktop {
                    if scene.island_allowed && scene.island_topmost {
                        scene.show_toast(host.0, &config.island, TEXT, String::new())?;
                        scene.redraw(host.0, &config.island)?;
                    } else if let Err(error) = tray.show_toast("Lumi 微光", TEXT) {
                        eprintln!("Unable to show the activation notification: {error}");
                    }
                }
                None
            }
            DISPLAY_CHANGED if message.wParam.0 == 2 => {
                use windows::Win32::UI::WindowsAndMessaging::{
                    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMECRITICAL, PBT_APMRESUMESUSPEND,
                };
                if matches!(
                    message.lParam.0 as u32,
                    PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMECRITICAL | PBT_APMRESUMESUSPEND
                ) {
                    taskbar.shell_changed();
                    crate::assistant::resumed();
                    scene.on_session_resumed_from_sleep();
                }
                scene.set_visibility(host.0, &config, show_windows, foreground)?;
                None
            }
            DISPLAY_CHANGED if message.wParam.0 != 0 => {
                scene.refresh_dock_displays(&config);
                None
            }
            DISPLAY_CHANGED => {
                lumi_core::diag_log::log_event("display", "topology_or_dpi_changed");
                // 拓扑变化后 Explorer 可能保留句柄却重建背景，不能沿用材质缓存。
                taskbar.shell_changed();
                scene.display_changed(&config.island);
                foreground = avoidance::foreground_window(unsafe { GetForegroundWindow() });
                scene.configure_dock(&config);
                services.configure(host.0, &config, None, &events)?;
                scene.set_visibility(host.0, &config, show_windows, foreground)?;
                None
            }
            OUTSIDE_CLICK if message.hwnd == host.0 => {
                if scene.state.is_click_expanded() && !scene.settings_preview {
                    scene.state.collapse();
                    scene.redraw(host.0, &config.island)?;
                    scene.check_hover(host.0, &config)?;
                }
                None
            }
            HOVER_CHANGED if message.hwnd == host.0 => {
                scene.check_hover(host.0, &config)?;
                None
            }
            OVERLAY_DPI_CHANGED if scene.spectrum_matches(message.wParam) => {
                if let Some(spectrum) = &mut scene.spectrum
                    && spectrum.drag.is_none()
                {
                    spectrum.placement = None;
                    scene.redraw_spectrum(host.0, &config);
                }
                None
            }
            OVERLAY_MOUSE_PRESS if scene.spectrum_matches(message.wParam) => {
                if config.visualizer.can_edit_layout()
                    && let Some(spectrum) = &mut scene.spectrum
                {
                    spectrum.begin_drag(
                        overlay_point(message.lParam),
                        config.visualizer.anchor == "screen_bottom",
                    );
                }
                None
            }
            OVERLAY_MOUSE_MOVE if scene.spectrum_matches(message.wParam) => {
                let local = overlay_point(message.lParam);
                let unlocked = config.visualizer.can_edit_layout();
                if let Some(spectrum) = &mut scene.spectrum {
                    spectrum.update_hover_cursor(local, unlocked);
                    if spectrum.move_drag() {
                        scene.redraw_spectrum(host.0, &config);
                    }
                }
                None
            }
            OVERLAY_MOUSE_LEAVE if scene.spectrum_matches(message.wParam) => {
                if let Some(spectrum) = &scene.spectrum {
                    spectrum.reset_cursor();
                }
                None
            }
            OVERLAY_MOUSE_CLICK if scene.spectrum_matches(message.wParam) => {
                if let Some(layout) = scene
                    .spectrum
                    .as_mut()
                    .and_then(DesktopSpectrum::finish_drag)
                {
                    // Merge concurrent settings edits before saving the desktop layout.
                    let mut updated = match config_file.reload(&path) {
                        Some(LumiEvent::ConfigReloaded(updated)) => *updated,
                        _ => config.clone(),
                    };
                    if updated.visualizer.enabled && updated.visualizer.can_edit_layout()
                    {
                        updated.visualizer.position = Some(layout.position);
                        if let Some(size) = layout.size {
                            updated.visualizer.size = Some(size);
                        }
                        if let Some(monitor_name) = layout.monitor_name {
                            updated.visualizer.display = monitor_name;
                        }
                        if !layout.monitor.is_invalid() {
                            scene.spectrum_monitor = layout.monitor;
                        }
                    }
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                } else {
                    None
                }
            }
            OVERLAY_CAPTURE_LOST if scene.spectrum_matches(message.wParam) => {
                if !scene.spectrum_matches(WPARAM(unsafe { GetCapture() }.0 as usize))
                    && scene.spectrum.as_mut().is_some_and(DesktopSpectrum::cancel_drag)
                {
                    scene.redraw_spectrum(host.0, &config);
                }
                None
            }
            OVERLAY_DPI_CHANGED
                if scene.matches_window(message.wParam)
                    || scene.matches_bubble_window(message.wParam) =>
            {
                scene.on_dpi_changed(host.0, &config.island)?;
                None
            }
            OVERLAY_MOUSE_MOVE | OVERLAY_MOUSE_LEAVE
                if scene.matches_bubble_window(message.wParam) =>
            {
                let hovered = message.message == OVERLAY_MOUSE_MOVE;
                scene.on_bubble_hover(host.0, &config.island, hovered)?;
                None
            }
            OVERLAY_MOUSE_CLICK if scene.matches_bubble_window(message.wParam) => {
                let outcome = scene.on_bubble_click(host.0, &config.island)?;
                if let Some((id, rev)) = outcome.assistant {
                    crate::assistant::finish(id, rev, events.clone());
                } else if let Some(text) = outcome.copy_text {
                    let _ = copy_code(host.0, &text);
                } else if outcome.open_chat {
                    let _ = crate::modules::chat::dock(&mut scene, host.0, &config.island, true);
                }
                None
            }
            OVERLAY_MOUSE_RCLICK if scene.matches_bubble_window(message.wParam) => {
                scene.on_bubble_rclick(host.0, &config.island)?;
                None
            }
            OVERLAY_MOUSE_PRESS if scene.matches_window(message.wParam) => {
                scene.press(host.0, &config.island, overlay_point(message.lParam), &services)?;
                None
            }
            OVERLAY_MOUSE_CLICK if scene.matches_window(message.wParam) => {
                let mut updated = None;
                match scene.click(
                    host.0,
                    &config.island,
                    overlay_point(message.lParam),
                    &services,
                )? {
                    Some(IslandHit::ToggleExpand | IslandHit::DragHandle) => {
                        scene.state.toggle_expand();
                        if scene.settings_preview && scene.state.mode() != IslandMode::Expanded {
                            scene.settings_preview = false;
                            if let Some(target) = preview_reply_to.take()
                                && preview_state_msg != 0
                            {
                                let _ = unsafe {
                                    PostMessageW(
                                        target,
                                        preview_state_msg,
                                        WPARAM(PREVIEW_OFF),
                                        LPARAM(0),
                                    )
                                };
                            }
                            scene.set_visibility(host.0, &config, show_windows, foreground)?;
                        }
                        if scene.state.mode() == IslandMode::Expanded {
                            scene.refresh_endpoints(&config.audio);
                        }
                    }
                    Some(IslandHit::OpenSettings) => open_settings(),
                    Some(IslandHit::OpenChat) => {
                        crate::modules::chat::dock(&mut scene, host.0, &config.island, true)?;
                    }
                    Some(IslandHit::OpenSalarySettings) => {
                        let title = lumi_core::settings_ipc::SETTINGS_TITLE;
                        let argument = if crate::host::panels::request_salary_page() {
                            "--settings"
                        } else {
                            "--settings-salary"
                        };
                        crate::host::panels::open_panel(title, argument);
                    }
                    Some(IslandHit::SalaryCoinRain) => {
                        scene.state.trigger_coin_rain();
                    }
                    Some(IslandHit::DashboardRing { opens_quota, .. }) => {
                        if opens_quota {
                            scene.state.select_page(IslandPage::Quota);
                        } else {
                            scene.state.wireless_panel = true;
                            scene.state.select_page(IslandPage::Devices);
                        }
                    }
                    Some(IslandHit::OpenPage(page)) => scene.state.select_page(page),
                    Some(IslandHit::SelectEndpoint { flow, device_id }) => {
                        select_endpoint(host.0, &mut scene, &config, flow, &device_id)?;
                    }
                    Some(IslandHit::NextEndpointPage(flow)) => scene.state.next_page(flow),
                    Some(IslandHit::OpenNoticeDetail(index)) => scene.state.open_notice_detail(index),
                    Some(IslandHit::BackToPanel) => scene.state.close_panel_detail(),
                    Some(IslandHit::MailFilter(filter)) => scene.state.select_mail_filter(filter),
                    Some(IslandHit::MailListPage(page)) => scene.state.select_mail_list_page(page),
                    Some(hit @ (IslandHit::RefreshMailbox | IslandHit::NextMailboxAccount)) => {
                        if let Some(account) = scene.state.refresh_mailbox(hit == IslandHit::NextMailboxAccount) {
                            let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                            registry.dispatch_action(&ModuleAction::RefreshMailbox(account), &mut ctx);
                        }
                    }
                    Some(IslandHit::OpenMail(key)) => {
                        if scene.state.open_mail(&key) {
                            let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                            registry.dispatch_action(&ModuleAction::LoadMailPreview(key), &mut ctx);
                        }
                    }
                    Some(IslandHit::OpenMailboxWindow) => {
                        let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                        registry.dispatch_action(&ModuleAction::Command { target: "mail", name: "open_panel".into() }, &mut ctx);
                    }
                    Some(IslandHit::OpenDevicePage) => {
                        scene.state.wireless_panel = true;
                        scene.state.select_page(IslandPage::Devices);
                    }
                    Some(IslandHit::DeviceSubpage(wireless)) => scene.state.wireless_panel = wireless,
                    Some(IslandHit::WorkspaceTab(clipboard)) => scene.state.workspace_clipboard = clipboard,
                    Some(IslandHit::WorkspaceAction(action)) => {
                        let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                        registry.dispatch_action(&ModuleAction::Workspace(action), &mut ctx);
                    }
                    Some(IslandHit::ToggleDeviceMonitor) => {
                        let mut next = config.clone();
                        next.devices.enabled = !next.devices.enabled;
                        local_edit = true;
                        save_now = true;
                        updated = Some(LumiEvent::ConfigReloaded(Box::new(next)));
                    }
                    Some(IslandHit::RefreshDevices) => {
                        services.refresh_devices();
                        scene.show_system_feedback(
                            host.0,
                            &config.island,
                            "正在扫描无线外设",
                            String::new(),
                            BubbleTone::Info,
                        )?;
                    }
                    Some(IslandHit::RefreshWeather) => {
                        let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                        registry.dispatch_action(&ModuleAction::Command { target: "weather", name: "refresh".into() }, &mut ctx);
                        scene.show_system_feedback(
                            host.0,
                            &config.island,
                            "正在刷新 Open-Meteo 天气",
                            String::new(),
                            BubbleTone::Info,
                        )?;
                    }
                    Some(IslandHit::WeatherTab(daily)) => {
                        scene.state.weather_daily_tab = daily;
                        scene.state.sync_seg_targets();
                    }
                    Some(IslandHit::WeatherPage(page)) => {
                        scene.state.set_weather_page(page);
                    }
                    Some(IslandHit::WeatherHourlyNode(_)) => {}
                    Some(IslandHit::PluginSlot(key)) => {
                        if let Some(extensions) = &services.dev_plugins {
                            extensions.slot_action(&key);
                        }
                    }
                    Some(IslandHit::PluginSurface) => {}
                    Some(IslandHit::OpenClipboardHistory) => {
                        let theme = if scene.state.light_mode { "light" } else { "dark" };
                        let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
                        registry.dispatch_action(&ModuleAction::Command {
                            target: "workspace_panel",
                            name: format!("clipboard:{theme}"),
                        }, &mut ctx);
                    }
                    Some(IslandHit::DeviceFilter(filter)) => scene.state.set_device_filter(filter),
                    Some(IslandHit::NextDevicePage) => scene.state.next_device_page(),
                    Some(IslandHit::StepQuota(forward)) => {
                        scene.state.step_quota(forward);
                        scene.state.sync_seg_targets();
                    }
                    Some(IslandHit::SelectQuota(index)) => {
                        scene.state.select_quota(index);
                        scene.state.sync_seg_targets();
                    }
                    Some(IslandHit::NextPluginPage) => scene.state.next_plugin_page(),
                    Some(IslandHit::CopyOtp) => {
                        if let Some(alert) = scene.state.pending_otp(Instant::now()) {
                            match copy_code(host.0, &alert.code) {
                                Ok(()) => {
                                    if config.mail.otp_auto_mark_seen
                                        && let Some((monitor, _)) = &services.mail
                                    {
                                        monitor.mark_seen(alert);
                                    }
                                    scene.state.clear_otp();
                                    scene.state.robot.celebrate();
                                    scene.show_system_feedback(
                                        host.0,
                                        &config.island,
                                        "验证码已复制",
                                        String::new(),
                                        BubbleTone::Success,
                                    )?;
                                }
                                Err(error) => eprintln!("Unable to copy the verification code: {error}"),
                            }
                        }
                    }
                    Some(IslandHit::PanelPage(page)) => scene.state.select_panel_page(page),
                    Some(IslandHit::PokeRobot) => {}
                    Some(IslandHit::OpenPlayer) => {
                        if let Some(media) = &scene.state.media {
                            crate::providers::media::focus_player(media);
                        }
                    }
                    Some(IslandHit::ToggleOutputMute) => {
                        toggle_music_or_output_mute(&mut scene.state, services.smtc.as_ref())
                    }
                    Some(IslandHit::SetOutputVolume { fraction }) => {
                        crate::providers::audio::set_music_or_output_volume(
                            &mut scene.state,
                            services.smtc.as_ref(),
                            fraction,
                        );
                    }
                    Some(IslandHit::TogglePanelLyrics) => {
                        scene.state.show_lyric_controls = !scene.state.show_lyric_controls;
                    }
                    Some(IslandHit::LyricOffset(delta)) => {
                        if delta == 0 {
                            scene.state.reset_lyric_offset();
                        } else {
                            scene.state.adjust_lyric_offset(delta);
                        }
                    }
                    Some(IslandHit::TogglePeekLyrics) => {
                        scene.state.show_peek_lyrics = !scene.state.show_peek_lyrics;
                    }
                    Some(hit) => services.control(hit),
                    None => {}
                }
                scene.redraw(host.0, &config.island)?;
                scene.check_hover(host.0, &config)?;
                updated
            }
            OVERLAY_CAPTURE_LOST if scene.matches_window(message.wParam) => {
                let capture = unsafe { GetCapture() };
                if !scene.matches_window(WPARAM(capture.0 as usize)) {
                    scene.cancel_robot_press();
                    let lost_drag = scene.drag.take();
                    if let Some(drag) = &lost_drag
                        && drag.active
                    {
                        scene.state.cancel_drag();
                    }
                    if lost_drag.is_some() || scene.content_drag.is_some() {
                        scene.cancel_content_drag();
                        scene.suppress_click = true;
                        scene.redraw(host.0, &config.island)?;
                        scene.check_hover(host.0, &config)?;
                    }
                }
                None
            }
            OVERLAY_MOUSE_MOVE | OVERLAY_MOUSE_LEAVE if scene.matches_window(message.wParam) => {
                let point =
                    (message.message == OVERLAY_MOUSE_MOVE).then(|| overlay_point(message.lParam));
                if scene.hover(point, &services) {
                    scene.redraw(host.0, &config.island)?;
                }
                None
            }
            OVERLAY_MOUSE_WHEEL if message.hwnd == host.0 && registry.dispatch_window_message(
                message.message, message.wParam, message.lParam,
                &mut RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events },
            ) => None,
            OVERLAY_MOUSE_WHEEL if message.hwnd == host.0 => {
                let point = overlay_point(message.lParam);
                let delta = message.wParam.0 as i16;
                let hit = scene.hit(point);
                let volume = matches!(
                    hit,
                    Some(
                        IslandHit::SelectEndpoint { .. }
                            | IslandHit::ToggleOutputMute
                            | IslandHit::SetOutputVolume { .. }
                    )
                );
                let changed = if scene.content_drag.is_some() || scene.drag.is_some() || delta == 0
                {
                    false
                } else if volume {
                    wheel_volume(&mut scene.state, services.smtc.as_ref(), hit, delta)
                } else if let Some(changed) = scene.slot_wheel(point, delta < 0) {
                    scene.sync_managed_slot_timer(host.0)?;
                    changed
                } else if scene.state.mode() == IslandMode::Expanded {
                    scene
                        .island_frame()
                        .is_some_and(|(frame, scale)| {
                            let fx = point.x as f32 * scale;
                            let fy = point.y as f32 * scale;
                            frame.contains(fx, fy)
                                && (frame.is_on_dock(fx, fy, &scene.state)
                                    || !frame.is_scrollable_content(fx, fy, &scene.state))
                        })
                        && scene.state.try_wheel_switch_panel(delta < 0, Instant::now())
                } else {
                    false
                };
                if changed {
                    scene.redraw(host.0, &config.island)?;
                }
                None
            }
            OVERLAY_MOUSE_HWHEEL if message.hwnd == host.0 => {
                let point = overlay_point(message.lParam);
                let delta = message.wParam.0 as i16;
                let changed = if scene.content_drag.is_some() || scene.drag.is_some() || delta == 0
                {
                    false
                } else if scene.state.mode() == IslandMode::Expanded
                    && scene.island_frame().is_some_and(|(frame, scale)| {
                        frame.contains(point.x as f32 * scale, point.y as f32 * scale)
                    })
                {
                    scene.state.try_wheel_switch_panel(delta > 0, Instant::now())
                } else {
                    false
                };
                if changed {
                    scene.redraw(host.0, &config.island)?;
                }
                None
            }
            OVERLAY_MOUSE_PRESS
            | OVERLAY_MOUSE_MOVE
            | OVERLAY_MOUSE_CLICK
            | OVERLAY_MOUSE_RCLICK
            | OVERLAY_MOUSE_LEAVE
            | OVERLAY_CAPTURE_LOST
            | OVERLAY_DPI_CHANGED => {
                let mut ctx = RuntimeContext {
                    host: host.0,
                    config: &config,
                    config_path: &path,
                    events: &events,
                };
                registry.dispatch_window_message(
                    message.message,
                    message.wParam,
                    message.lParam,
                    &mut ctx,
                );
                None
            }
            id if chat_dock != 0 && id == chat_dock && message.hwnd == host.0 => {
                if message.wParam.0 == lumi_core::settings_ipc::CHAT_DOCK_RELEASE {
                    crate::modules::chat::undock(&mut scene, host.0, &config.island)?;
                } else {
                    crate::modules::chat::dock(&mut scene, host.0, &config.island, false)?;
                }
                None
            }
            id if chat_face != 0 && id == chat_face && message.hwnd == host.0 => {
                crate::modules::chat::handle_strip_message(
                    &mut scene, host.0, &config.island, message.wParam.0, message.lParam.0,
                )?;
                None
            }
            id if chat_open != 0 && id == chat_open && message.hwnd == host.0 => {
                let mut ctx = RuntimeContext {
                    host: host.0,
                    config: &config,
                    config_path: &path,
                    events: &events,
                };
                registry.dispatch_action(
                    &ModuleAction::Command { target: "chat", name: "open_panel".into() },
                    &mut ctx,
                );
                None
            }
            OPEN_SETTINGS if message.hwnd == host.0 => {
                open_settings();
                None
            }
            lumi_taskbar::OPEN_LUMI if message.hwnd == host.0 => match message.wParam.0 {
                lumi_taskbar::ACTION_TOGGLE_ISLAND => {
                    let mut updated = config.clone();
                    updated.island.enabled = !updated.island.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                lumi_taskbar::ACTION_TOGGLE_DOCK => {
                    let mut updated = config.clone();
                    updated.dock.enabled = !updated.dock.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                lumi_taskbar::ACTION_TOGGLE_TASKBAR => {
                    let mut updated = config.clone();
                    updated.taskbar.enabled = !updated.taskbar.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                _ => {
                    open_settings();
                    None
                }
            },
            TRAY_ACTION => match tray.menu(show_windows, &config, available_update.as_deref())? {
                tray::OPEN_SETTINGS => {
                    open_settings();
                    None
                }
                tray::CHECK_UPDATE => {
                    open_update_settings();
                    None
                }
                tray::OPEN_MAIL => {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    registry.dispatch_action(
                        &ModuleAction::Command { target: "mail", name: "open_panel".into() },
                        &mut ctx,
                    );
                    None
                }
                tray::TOGGLE_ISLAND => {
                    let mut updated = config.clone();
                    updated.island.enabled = !updated.island.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_DOCK => {
                    let mut updated = config.clone();
                    updated.dock.enabled = !updated.dock.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_TASKBAR => {
                    let mut updated = config.clone();
                    updated.taskbar.enabled = !updated.taskbar.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_VISUALIZER => {
                    let mut updated = config.clone();
                    updated.visualizer.enabled = !updated.visualizer.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_LYRICS => {
                    let mut updated = config.clone();
                    updated.lyrics.enabled = !updated.lyrics.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_DEVICES => {
                    let mut updated = config.clone();
                    updated.devices.enabled = !updated.devices.enabled;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_CAPTURE_PRIVACY => {
                    let mut updated = config.clone();
                    updated.general.exclude_from_capture = !updated.general.exclude_from_capture;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::TOGGLE_AUTOSTART => {
                    let mut updated = config.clone();
                    updated.general.autostart = !updated.general.autostart;
                    local_edit = true;
                    save_now = true;
                    Some(LumiEvent::ConfigReloaded(Box::new(updated)))
                }
                tray::RELOAD => config_file.reload(&path),
                tray::OPEN_DIRECTORY => {
                    open_config_directory(&path);
                    None
                }
                tray::TOGGLE_WINDOWS => {
                    show_windows = !show_windows;
                    if !show_windows && scene.settings_preview {
                        scene.settings_preview = false;
                        scene.state.collapse();
                        if let Some(target) = preview_reply_to.take()
                            && preview_state_msg != 0
                        {
                            let _ = unsafe {
                                PostMessageW(
                                    target,
                                    preview_state_msg,
                                    WPARAM(PREVIEW_OFF),
                                    LPARAM(0),
                                )
                            };
                        }
                    }
                    scene.set_visibility(host.0, &config, show_windows, foreground)?;
                    None
                }
                tray::EXIT => Some(LumiEvent::Quit),
                _ => None,
            },
            RECREATE_TRAY => {
                let _ = tray.register();
                taskbar.explorer_restarted();
                scene.sync_dock(&config);
                scene.reset_spectrum_window();
                scene.redraw_spectrum(host.0, &config);
                let mut ctx = RuntimeContext {
                    host: host.0,
                    config: &config,
                    config_path: &path,
                    events: &events,
                };
                registry.dispatch_action(
                    &ModuleAction::Command {
                        target: "desktop_aesthetics",
                        name: crate::modules::desktop_aesthetics::ACTION_RECHECK_DESKTOP_ICONS
                            .into(),
                    },
                    &mut ctx,
                );
                registry.dispatch_action(
                    &ModuleAction::Command {
                        target: "desktop_lyrics",
                        name: "reattach".into(),
                    },
                    &mut ctx,
                );
                None
            }
            _ => {
                unsafe { DispatchMessageW(&message) };
                None
            }
        };
        if matches!(event, Some(LumiEvent::Quit)) {
            break;
        }
        loop {
            if let Some(LumiEvent::ConfigReloaded(updated)) = event.take()
                && *updated != config
            {
                lumi_core::proxy::set_follow_system(updated.general.follow_system_proxy);
                let audio_changed = config.audio != updated.audio;
                let enable_island = !config.island.enabled && updated.island.enabled;
                if !updated.island.enabled {
                    scene.settings_preview = false;
                }
                scene.apply_config(&config, &updated);
                if config.plugins.enabled != updated.plugins.enabled || config.plugins.disabled_packs != updated.plugins.disabled_packs {
                    services.reload_packs(&updated, &path, events.thread);
                    services.devices = None;
                }
                scene.set_light_mode(services.light_mode(&updated), true);
                if !updated.devices.enabled {
                    scene.state.update_wireless_devices(Vec::new());
                }
                if config.general.autostart != updated.general.autostart
                    || config.general.autostart_high_priority
                        != updated.general.autostart_high_priority
                {
                    autostart::apply_process_priority(
                        updated.general.autostart && updated.general.autostart_high_priority,
                    );
                    autostart::sync_autostart_async(
                        updated.general.autostart,
                        updated.general.autostart_high_priority,
                        true,
                    );
                }
                if config.taskbar != updated.taskbar
                    || config.general.game_mode_suspend != updated.general.game_mode_suspend
                {
                    taskbar.configure(
                        &updated.taskbar,
                        updated.general.game_mode_suspend,
                        light_taskbar,
                    );
                }
                if config.mail != updated.mail || !updated.island.enabled {
                    scene.state.clear_otp();
                }
                if !updated.quota.enabled
                    || lumi_quota::effective_sources(&config.quota) != lumi_quota::effective_sources(&updated.quota)
                {
                    scene.state.update_quota(Vec::new());
                }
                {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &updated,
                        config_path: &path,
                        events: &events,
                    };
                    registry.on_config(&updated, Some(&config), &mut ctx);
                }
                sync_feature_tick_timer(
                    host.0,
                    &updated,
                    false,
                    registry.wants_idle_tick(),
                    &mut feature_tick_ms,
                );
                let island_skin_changed = config.island.material_skin != updated.island.material_skin
                    || config.island.face_skin != updated.island.face_skin;
                services.configure_mail_quota(&updated, Some(&config), events.thread);
                services.configure_devices(&updated, Some(&config), &events, &path);
                services.configure(host.0, &updated, Some(&config), &events)?;
                if config.audio.hotkey_cycle_output != updated.audio.hotkey_cycle_output
                    || config.audio.hotkey_cycle_input != updated.audio.hotkey_cycle_input
                    || config.general.hotkey_open_chat != updated.general.hotkey_open_chat
                    || config.general.plugin_hotkeys != updated.general.plugin_hotkeys
                    || config.plugins.enabled != updated.plugins.enabled
                {
                    hotkeys.register_with_plugins(&updated, &services.declared_plugin_hotkeys());
                }
                if config.plugins.enabled && config.plugins.pipe_server && services.bridge.is_none() {
                    scene.apply_plugin_payload(host.0, &updated, PluginUiPayload::Registrations {
                        widgets: Vec::new(),
                        cards: Vec::new(),
                    })?;
                    scene.sync_plugin_timer(host.0, None)?;
                }
                scene.audio_endpoints_refreshed |= audio_changed;
                if config.widgets.weather_enabled != updated.widgets.weather_enabled
                    || config.widgets.card(5).locked != updated.widgets.card(5).locked {
                    crate::assistant::weather_changed();
                }
                config = *updated;
                services.sync_media_source(&mut scene, &config, false, false);
                if config.island.enabled {
                    if audio_changed || enable_island {
                        scene.refresh_endpoints(&config.audio);
                    }
                } else if services.media_source == MediaSource::Smtc {
                    let keep_media = crate::providers::media::wants_lyrics(&config);
                    if !keep_media {
                        scene.state.progress = None;
                        if !config.visualizer.enabled || !config.visualizer.sync_album_color {
                            scene.state.update_media(None);
                        }
                    }
                }
                let sync = lyrics.sync_track(
                    &mut scene.state,
                    &config,
                    events.thread,
                    services.external_timeline(),
                );
                if let Some(shared) = sync.broadcast {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    registry.dispatch_event(&LumiEvent::LyricsUpdated(shared), &mut ctx);
                } else if (config.lyrics.enabled || (config.widgets.enabled
                    && config.widgets.shows(lumi_core::desktop_layout::LYRICS_WIDGET_INDEX)))
                    && let Some(shared) = lyrics.current_shared()
                {
                    let mut ctx = RuntimeContext {
                        host: host.0,
                        config: &config,
                        config_path: &path,
                        events: &events,
                    };
                    if let Some((_, ext)) = services.active_external() {
                        registry.dispatch_event(
                            &LumiEvent::MediaUpdated(Some(ext.info.clone())),
                            &mut ctx,
                        );
                        registry.dispatch_event(
                            &LumiEvent::MediaProgressUpdated(ext.progress),
                            &mut ctx,
                        );
                    } else if let Some(media) = services.smtc_snapshot.0.clone() {
                        registry.dispatch_event(&LumiEvent::MediaUpdated(Some(media)), &mut ctx);
                        let progress = services.smtc_snapshot.1.or_else(|| {
                            let now = Instant::now();
                            let pos = scene.state.local_elapsed_secs(now);
                            let dur = scene.state.seek_duration().unwrap_or(0.0);
                            (pos > 0.0).then_some(lumi_core::event::MediaProgress {
                                position_seconds: pos,
                                duration_seconds: dur,
                                sampled_at: now,
                            })
                        });
                        if progress.is_some() {
                            registry.dispatch_event(
                                &LumiEvent::MediaProgressUpdated(progress),
                                &mut ctx,
                            );
                        }
                    }
                    registry.dispatch_event(&LumiEvent::LyricsUpdated(Some(shared)), &mut ctx);
                }
                scene.set_visibility(host.0, &config, show_windows, foreground)?;
                if island_skin_changed && config.island.enabled && scene.visible {
                    scene.redraw(host.0, &config.island)?;
                }
                if !scene.settings_preview
                    && let Some(target) = preview_reply_to.take()
                    && preview_state_msg != 0
                {
                    let _ = unsafe {
                        PostMessageW(target, preview_state_msg, WPARAM(PREVIEW_OFF), LPARAM(0))
                    };
                }
                if local_edit {
                    if save_now {
                        config_file.pending = Some(Instant::now());
                    } else {
                        save_now = !config_file.schedule(host.0);
                    }
                    local_edit = false;
                }
            }
            if !save_now {
                break;
            }
            save_now = false;
            match config_file.flush(host.0, &path, &config) {
                Ok(reloaded) => {
                    event = reloaded;
                }
                Err(error) => {
                    eprintln!("Unable to save Lumi settings: {error}");
                    let _ = tray.show_toast("Lumi 微光", "无法保存设置，请检查配置文件。");
                }
            }
        }
        scene.flush_audio_endpoints(&config);
        scene.flush_dock();
        if let Some(account) = scene.state.sync_mailbox_visibility(scene.visible && !scene.settings_preview, Instant::now()) {
            let mut ctx = RuntimeContext { host: host.0, config: &config, config_path: &path, events: &events };
            registry.dispatch_action(&ModuleAction::RefreshMailbox(account), &mut ctx);
            scene.redraw(host.0, &config.island)?;
        }
        if services.sync_loopback(&scene, &config, &events) {
            // 最后一个消费者关闭或进入全屏暂停时，立即清理各消费端残留帧。
            if config.widgets.enabled && config.widgets.shows(1) {
                let mut ctx = RuntimeContext {
                    host: host.0,
                    config: &config,
                    config_path: &path,
                    events: &events,
                };
                registry.dispatch_event(&LumiEvent::SpectrumIdle, &mut ctx);
            }
            scene.state.audio_energy = 0.0;
            scene.dock.on_spectrum(None);
            scene.idle_spectrum(host.0, &config)?;
        }
        let media_playing = scene.state.media.as_ref().is_some_and(|m| m.is_playing);
        if media_playing != last_media_playing {
            last_media_playing = media_playing;
            services.broadcast_media_playing(media_playing);
        }
        scene.sync_companion_timer(host.0)?;
    }
    if let Err(error) = widget_writes.finish(&path) {
        eprintln!("Unable to save widget layout before exit: {error}");
    }
    if let Err(error) = config_file.flush(host.0, &path, &config) {
        eprintln!("Unable to save Lumi settings before exit: {error}");
    }
    Ok(())
}

/// 同步托管插件的插槽与宿主事件，返回灵动岛是否需要重绘。
fn sync_dev_plugins(
    scene: &mut Scene,
    services: &mut Services,
    hotkeys: &mut Hotkeys,
    host: HWND,
    config: &AppConfig,
) -> windows::core::Result<bool> {
    let mut redraw = scene.refresh_managed_slots(host, services.dev_plugins.as_ref())?;
    hotkeys.sync_plugins(config, &services.declared_plugin_hotkeys());
    if let Some(host_events) = services.dev_plugins.as_ref().map(|h| h.take_host_events()) {
        for plugin_event in host_events {
            match plugin_event {
                HostPluginEvent::WallpaperThemeHint { light } => {
                    services.wallpaper_theme_hint = light;
                    let next_light = services.light_mode(config);
                    if scene.set_light_mode(next_light, true) {
                        services.broadcast_theme(next_light);
                        redraw |= config.island.enabled;
                    }
                }
                HostPluginEvent::WallpaperApplied { title, light, .. } => {
                    if light.is_some() {
                        services.wallpaper_theme_hint = light;
                    }
                    let next_light = services.light_mode(config);
                    if scene.set_light_mode(next_light, true) {
                        services.broadcast_theme(next_light);
                    }
                    if scene.island_allowed {
                        scene.show_toast(host, &config.island, "壁纸已切换", title)?;
                        scene.state.on_wallpaper_applied();
                        redraw = true;
                    }
                }
            }
        }
    }
    Ok(redraw)
}

#[cfg(test)]
mod tests {
    use super::format_startup_connected_devices;
    use lumi_core::event::{BatteryReading, DeviceKind, DeviceTransport, WirelessDevice};

    fn device(name: &str, online: bool) -> WirelessDevice {
        WirelessDevice {
            id: name.into(),
            name: name.into(),
            kind: DeviceKind::Unknown,
            transport: DeviceTransport::Bluetooth,
            online,
            battery: None,
            left: None,
            right: None,
            case: None,
        }
    }

    #[test]
    fn startup_connected_devices_ignores_empty_and_offline_lists() {
        assert_eq!(format_startup_connected_devices(&[]), None);
        assert_eq!(format_startup_connected_devices(&[device("Mouse", false)]), None);
    }

    #[test]
    fn startup_connected_devices_formats_one_without_battery() {
        let devices = [device("Offline", false), device("Mouse", true)];
        assert_eq!(format_startup_connected_devices(&devices).as_deref(), Some("Mouse"));
    }

    #[test]
    fn startup_connected_devices_uses_lowest_battery() {
        let mut airpods = device("AirPods Pro", true);
        airpods.left = Some(BatteryReading { percent: 90, charging: None });
        airpods.right = Some(BatteryReading { percent: 85, charging: None });
        assert_eq!(
            format_startup_connected_devices(&[airpods]).as_deref(),
            Some("AirPods Pro · 85%"),
        );
    }

    #[test]
    fn startup_connected_devices_formats_two_names() {
        let devices = [device("A", true), device("B", true)];
        assert_eq!(format_startup_connected_devices(&devices).as_deref(), Some("A、B"));
    }

    #[test]
    fn startup_connected_devices_counts_three_online_devices() {
        let devices = [device("A", true), device("B", true), device("C", true)];
        assert_eq!(
            format_startup_connected_devices(&devices).as_deref(),
            Some("A、B 等 3 台"),
        );
    }
}
