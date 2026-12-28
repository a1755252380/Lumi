#![windows_subsystem = "windows"]

#[allow(dead_code)]
mod manager;

use std::{
    cell::RefCell,
    collections::HashMap,
    io,
    path::PathBuf,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use lumi_sdk::{
    Client, PluginConfig,
    data_plugin::{card, preview},
    invalid,
    rpc::{self, MediaState, Message, SidecarAnchor, SidecarEdge, ThemeChanged, WallpaperApplied, WallpaperThemeHint},
    slots::{ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT, SlotAction, SlotAddress, SlotContent, SlotUpdate},
};
use manager::{LUMA_LIGHT_THRESHOLD, WallpaperEntry, WallpaperManager};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use slint::{
    CloseRequestResponse, ComponentHandle, Image, Model, ModelRc, PhysicalPosition, PhysicalSize,
    Rgba8Pixel, SharedPixelBuffer, Timer, TimerMode, VecModel,
};
use windows::{
    Win32::{
        Foundation::{BOOL, HWND, LPARAM, RECT},
        Graphics::Gdi::{
            EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST,
            MONITORINFO, MonitorFromRect, MonitorFromWindow,
        },
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
        },
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON},
            WindowsAndMessaging::{
                BringWindowToTop, FindWindowExW, GetCursorPos, GetForegroundWindow,
                GetWindowThreadProcessId, HWND_TOP, IsIconic, SW_RESTORE, SW_SHOW, SWP_NOMOVE,
                SWP_NOSIZE, SWP_SHOWWINDOW, SetForegroundWindow, SetWindowPos, ShowWindow,
                WindowFromPoint,
            },
        },
    },
    core::w,
};

slint::include_modules!();

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
struct WallpaperConfig {
    enabled: bool,
    auto_mute_on_music: bool,
    auto_theme_from_wallpaper: bool,
    theme_override: String,
    include_we_builtins: bool,
    we_workshop_dir: String,
    native_dir: String,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            auto_mute_on_music: true,
            auto_theme_from_wallpaper: true,
            theme_override: "auto".into(),
            include_we_builtins: false,
            we_workshop_dir: String::new(),
            native_dir: String::new(),
        }
    }
}

impl WallpaperConfig {
    fn from_payload(payload: PluginConfig) -> io::Result<Self> {
        let config: Self = serde_json::from_value(Value::Object(payload.values))?;
        if !matches!(config.theme_override.as_str(), "auto" | "light" | "dark") {
            return Err(invalid("theme_override must be auto, light, or dark"));
        }
        Ok(config)
    }

    fn theme_override_bool(&self) -> Option<bool> {
        match self.theme_override.as_str() {
            "light" => Some(true),
            "dark" => Some(false),
            _ => None,
        }
    }

    fn we_dir(&self) -> Option<PathBuf> {
        let trimmed = self.we_workshop_dir.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    }

    fn native_dir(&self) -> Option<PathBuf> {
        let trimmed = self.native_dir.trim();
        (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
    }
}

enum Outgoing {
    SlotUpsert(SlotUpdate),
    SlotRemove(SlotAddress),
    ThemeHint(Option<bool>),
    StandaloneClosed,
    WallpaperApplied {
        id: Option<String>,
        title: String,
        light: Option<bool>,
    },
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Target {
    All,
    Engine(u32),
    Native(String),
}

struct UiComApartment(bool);

impl UiComApartment {
    fn enter() -> Self {
        let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(status.is_ok())
    }
}

impl Drop for UiComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn is_apps_light_theme() -> bool {
    let mut value = 0u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
}

fn monitor_count() -> usize {
    unsafe extern "system" fn count_cb(
        _: HMONITOR,
        _: HDC,
        _: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        unsafe {
            let counter = &mut *(data.0 as *mut usize);
            *counter += 1;
        }
        BOOL(1)
    }
    let mut count = 0usize;
    unsafe {
        let _ = EnumDisplayMonitors(
            HDC::default(),
            None,
            Some(count_cb),
            LPARAM(&mut count as *mut usize as isize),
        );
    }
    count.max(1)
}

fn screen_targets(engine: bool) -> Vec<(Target, String)> {
    if engine {
        let count = monitor_count();
        if count <= 1 {
            return vec![(Target::Engine(0), "当前屏幕".into())];
        }
        let mut targets = vec![(Target::All, "所有屏幕".into())];
        targets.extend((0..count as u32).map(|index| {
            (
                Target::Engine(index),
                format!("Wallpaper Engine 屏幕 {}", index + 1),
            )
        }));
        return targets;
    }

    let mut screens = WallpaperManager::native_monitors().unwrap_or_default();
    screens.retain(|(_, area)| area.right > area.left && area.bottom > area.top);
    screens.sort_by_key(|(_, area)| ((area.left, area.top) != (0, 0), area.left, area.top));
    let mut targets = vec![(
        Target::All,
        if screens.len() > 1 {
            "所有屏幕"
        } else {
            "当前屏幕"
        }
        .into(),
    )];
    if screens.len() > 1 {
        targets.extend(screens.into_iter().enumerate().map(|(index, (id, area))| {
            let role = if (area.left, area.top) == (0, 0) {
                "主屏"
            } else {
                "副屏"
            };
            let label = format!(
                "{} {}  ·  {} × {}",
                role,
                index + 1,
                area.right - area.left,
                area.bottom - area.top
            );
            (Target::Native(id), label)
        }));
    }
    targets
}

fn position_window(ui: &AppWindow, opener: HWND, anchor: Option<SidecarAnchor>) {
    let monitor = unsafe {
        if let Some(anchor) = anchor {
            let [left, top, right, bottom] = anchor.bounds;
            MonitorFromRect(&RECT { left, top, right, bottom }, MONITOR_DEFAULTTONEAREST)
        } else {
            MonitorFromWindow(opener, MONITOR_DEFAULTTONEAREST)
        }
    };
    if monitor.is_invalid() {
        return;
    }
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return;
    }
    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) };
    let scale = anchor.map_or(dpi_x, |anchor| anchor.dpi).max(96) as f32 / 96.0;
    let pixels = |dips: f32| (dips * scale).round() as i32;
    let work = info.rcWork;
    let work_width = work.right - work.left;
    let work_height = work.bottom - work.top;
    let width = pixels(900.0).min((work_width - pixels(36.0)).max(1));
    let height = pixels(650.0).min((work_height - pixels(72.0)).max(1));
    let size = PhysicalSize::new(width as u32, height as u32);
    if ui.window().size() != size {
        ui.window().set_size(size);
    }
    let (x, y) = panel_origin(work, width, height, pixels(8.0), anchor);
    let position = PhysicalPosition::new(x, y);
    if ui.window().position() != position {
        ui.window().set_position(position);
    }
}

fn panel_origin(work: RECT, width: i32, height: i32, gap: i32, anchor: Option<SidecarAnchor>) -> (i32, i32) {
    let default = (work.left + (work.right - work.left - width) / 2,
        work.top + (work.bottom - work.top - height) / 2);
    let (x, y) = anchor.map_or(default, |anchor| {
        let [left, top, right, bottom] = anchor.bounds;
        let x = left + (right - left - width) / 2;
        let y = top + (bottom - top - height) / 2;
        match anchor.edge {
            SidecarEdge::Top => (x, bottom + gap),
            SidecarEdge::Bottom => (x, top - height - gap),
            SidecarEdge::Left => (right + gap, y),
            SidecarEdge::Right => (left - width - gap, y),
        }
    });
    (x.clamp(work.left, (work.right - width).max(work.left)),
        y.clamp(work.top, (work.bottom - height).max(work.top)))
}

fn same_process(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid == std::process::id()
}

fn pointer_down() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter()
        .any(|button| unsafe { GetAsyncKeyState(i32::from(button.0)) } < 0)
}

fn pointer_over_panel_process() -> bool {
    let mut point = Default::default();
    unsafe { GetCursorPos(&mut point).is_ok() && same_process(WindowFromPoint(point)) }
}

const OPEN_FOCUS_GRACE: Duration = Duration::from_millis(450);

fn should_hide_panel(
    was_focused: bool,
    focused: bool,
    pressed: bool,
    allow_focus_loss: bool,
    inside: impl FnOnce() -> bool,
) -> bool {
    (allow_focus_loss && was_focused && !focused) || (pressed && !inside())
}

fn focus_panel_window() {
    let mut previous = HWND::default();
    while let Ok(hwnd) = unsafe { FindWindowExW(None, previous, None, w!("Lumi · 光影随行")) } {
        if same_process(hwnd) {
            unsafe {
                let cmd = if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW };
                let _ = ShowWindow(hwnd, cmd);
                let _ = SetWindowPos(
                    hwnd,
                    HWND_TOP,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
                );
                let _ = BringWindowToTop(hwnd);
                let _ = SetForegroundWindow(hwnd);
            }
            break;
        }
        previous = hwnd;
    }
}

fn load_previews(ui: &AppWindow, paths: Vec<PathBuf>, cancel: Arc<AtomicBool>) {
    if paths.is_empty() {
        return;
    }
    let weak = ui.as_weak();
    let _ = thread::Builder::new()
        .name("wallpaper-previews".into())
        .spawn(move || {
            for (index, path) in paths.into_iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Some((width, height, rgba)) = WallpaperManager::preview_thumbnail(&path) else {
                    continue;
                };
                let cancel = cancel.clone();
                if weak
                    .upgrade_in_event_loop(move |ui| {
                        if cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        let model = ui.get_wallpapers();
                        let Some(model) = model.as_any().downcast_ref::<VecModel<WallpaperItem>>()
                        else {
                            return;
                        };
                        if let Some(mut item) = model.row_data(index) {
                            item.preview = Image::from_rgba8(
                                SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                    &rgba, width, height,
                                ),
                            );
                            model.set_row_data(index, item);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
}

fn publish_panel_slot(
    tx: &mpsc::Sender<Outgoing>,
    config: &WallpaperConfig,
    we_running: bool,
    active_title: Option<&str>,
) {
    if !config.enabled {
        let _ = tx.send(Outgoing::SlotRemove(SlotAddress {
            slot_id: "panel".into(),
            item_id: "wallpaper".into(),
        }));
        return;
    }
    let source = if we_running {
        "Wallpaper Engine"
    } else {
        "本地壁纸"
    };
    let detail = match active_title {
        Some(title) if !title.trim().is_empty() => format!("{source} · {title}"),
        _ => format!("{source} · 点击打开壁纸面板"),
    };
    let _ = tx.send(Outgoing::SlotUpsert(card(
        "panel",
        "wallpaper",
        SlotContent::Status {
            title: "光影随行".into(),
            detail: preview(&detail, 160),
        },
    )));
}

struct SidecarState {
    config: WallpaperConfig,
    manager: WallpaperManager,
    entries: Vec<WallpaperEntry>,
    active: HashMap<Target, String>,
    targets: Vec<(Target, String)>,
    active_title: Option<String>,
    music_playing: bool,
    manual_mute: bool,
    we_muted: bool,
    preview_cancel: Arc<AtomicBool>,
}

impl SidecarState {
    fn new(config: WallpaperConfig) -> Self {
        let manager = WallpaperManager::new(
            config.we_dir(),
            config.native_dir(),
            config.include_we_builtins,
        );
        Self {
            config,
            manager,
            entries: Vec::new(),
            active: HashMap::new(),
            targets: Vec::new(),
            active_title: None,
            music_playing: false,
            manual_mute: false,
            we_muted: false,
            preview_cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn sync_mute(&mut self, ui: &AppWindow) {
        let we_running = self.manager.refresh_we_status();
        if !we_running {
            self.manual_mute = false;
            self.we_muted = false;
            ui.set_we_muted(false);
            return;
        }
        let muted = self.manual_mute
            || (self.config.enabled && self.config.auto_mute_on_music && self.music_playing);
        if muted != self.we_muted && self.manager.we_set_muted(muted).is_ok() {
            self.we_muted = muted;
            ui.set_we_muted(muted);
        }
    }
}

// 壁纸窗口有自己的明暗偏好，黑曜强制深色以保留文字对比度。
fn sync_surface(ui: &AppWindow, override_light: Option<bool>) {
    if let Some(style) = lumi_sdk::surface::CURRENT.get(false) {
        let dark = style.material == lumi_sdk::surface::Material::Obsidian
            || override_light.map_or(style.dark, |light| !light);
        ui.invoke_apply_surface(style.material as i32, style.tone_index(), dark);
    }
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
    let _com = UiComApartment::enter();

    let mut client = Client::from_host_args("wallpaper")?;
    let mut revision = client.snapshot.config.revision;
    let initial_config = WallpaperConfig::from_payload(client.snapshot.config.clone())?;
    let ready = client.ready()?;
    client.receive(Duration::from_secs(3))?.result(ready)?;

    let (out_tx, out_rx) = mpsc::channel::<Outgoing>();

    // Channel from IPC thread to main / Slint UI thread.
    enum UiCommand {
        OpenPanel,
        Anchor(Option<SidecarAnchor>),
        HidePanel,
        NextWallpaper,
        PauseWe,
        MuteWe,
        ApplyConfig(WallpaperConfig),
        SurfaceChanged,
        ThemeChanged(bool),
        MediaPlaying(bool),
        Shutdown,
    }

    let (cmd_tx, cmd_rx) = mpsc::channel::<UiCommand>();
    let ipc_thread = thread::Builder::new()
        .name("wallpaper-ipc".into())
        .spawn(move || {
            let flush_outgoing = |client: &mut Client| -> io::Result<()> {
                for item in out_rx.try_iter() {
                    match item {
                        Outgoing::SlotUpsert(update) => {
                            client.notify(SLOT_UPSERT, serde_json::to_value(update)?)?;
                        }
                        Outgoing::SlotRemove(address) => {
                            client.notify(SLOT_REMOVE, serde_json::to_value(address)?)?;
                        }
                        Outgoing::ThemeHint(light) => {
                            client.notify(
                                rpc::WALLPAPER_THEME_HINT,
                                serde_json::to_value(WallpaperThemeHint { light })?,
                            )?;
                        }
                        Outgoing::StandaloneClosed => {
                            client.notify(rpc::PANEL_STANDALONE_CLOSED, serde_json::json!({}))?;
                        }
                        Outgoing::WallpaperApplied { id, title, light } => {
                            client.notify(
                                rpc::WALLPAPER_APPLIED,
                                serde_json::to_value(WallpaperApplied { id, title, light })?,
                            )?;
                        }
                    }
                }
                Ok(())
            };

            loop {
                if flush_outgoing(&mut client).is_err() {
                    break;
                }
                let frame = match client.receive(Duration::from_millis(60)) {
                    Err(error) if error.kind() == io::ErrorKind::TimedOut => continue,
                    Ok(frame) => frame,
                    Err(_) => break,
                };
                let Message::Call(call) = frame else { continue };
                match call.method.as_str() {
                    rpc::SIDECAR_ANCHOR => {
                        if let Ok(anchor) = serde_json::from_value::<Option<SidecarAnchor>>(call.params) {
                            let _ = cmd_tx.send(UiCommand::Anchor(anchor));
                        }
                    }
                    lumi_sdk::surface::CHANGED => {
                        if lumi_sdk::surface::CURRENT.accept(call.params).standalone {
                            let _ = cmd_tx.send(UiCommand::SurfaceChanged);
                        }
                    }
                    rpc::THEME_CHANGED => {
                        if let Ok(event) = serde_json::from_value::<ThemeChanged>(call.params) {
                            let _ = cmd_tx.send(UiCommand::ThemeChanged(event.light));
                        }
                        if let Some(id) = call.id {
                            let _ = client.reply(id, Value::Null);
                        }
                    }
                    rpc::MEDIA_STATE => {
                        if let Ok(event) = serde_json::from_value::<MediaState>(call.params) {
                            let _ = cmd_tx.send(UiCommand::MediaPlaying(event.playing));
                        }
                        if let Some(id) = call.id {
                            let _ = client.reply(id, Value::Null);
                        }
                    }
                    rpc::PING => {
                        if let Some(id) = call.id {
                            let _ = client.reply(id, Value::Null);
                        }
                    }
                    rpc::SHUTDOWN => {
                        if let Some(id) = call.id {
                            let _ = client.reply(id, Value::Null);
                        }
                        break;
                    }
                    rpc::CONFIG_APPLY => {
                        let parsed = serde_json::from_value::<PluginConfig>(call.params)
                            .map_err(io::Error::from)
                            .and_then(|payload| {
                                Ok((payload.revision, WallpaperConfig::from_payload(payload)?))
                            });
                        match parsed {
                            Ok((next_rev, next)) => {
                                if next_rev > revision {
                                    revision = next_rev;
                                    let _ = cmd_tx.send(UiCommand::ApplyConfig(next));
                                }
                                if let Some(id) = call.id {
                                    let _ = client.reply(id, Value::Null);
                                }
                            }
                            Err(error) => {
                                if let Some(id) = call.id {
                                    let _ = client.reject(id, -32602, &error.to_string());
                                }
                            }
                        }
                    }
                    rpc::PANEL_OPEN_STANDALONE => {
                        let _ = cmd_tx.send(UiCommand::OpenPanel);
                    }
                    ACTION_INVOKE => {
                        let action = serde_json::from_value::<SlotAction>(call.params);
                        let handled = match action.as_ref().map(|a| a.action.as_str()) {
                            Ok("open_panel") => cmd_tx.send(UiCommand::OpenPanel).is_ok(),
                            Ok("hide_panel") => cmd_tx.send(UiCommand::HidePanel).is_ok(),
                            Ok("next") => cmd_tx.send(UiCommand::NextWallpaper).is_ok(),
                            Ok("pause") => cmd_tx.send(UiCommand::PauseWe).is_ok(),
                            Ok("mute") => cmd_tx.send(UiCommand::MuteWe).is_ok(),
                            _ => false,
                        };
                        if let Some(id) = call.id {
                            if handled {
                                let _ = client.reply(id, Value::Null);
                            } else {
                                let _ = client.reject(id, -32602, "unknown wallpaper action");
                            }
                        }
                    }
                    _ => {
                        if let Some(id) = call.id {
                            let _ = client.reject(id, -32601, "unknown wallpaper method");
                        }
                    }
                }
            }
            let _ = cmd_tx.send(UiCommand::Shutdown);
            let _ = slint::quit_event_loop();
        })?;

    let state = Rc::new(RefCell::new(SidecarState::new(initial_config.clone())));

    // 首次发布插槽（不做全图解码、不创建 Slint 窗口）
    {
        let mut s = state.borrow_mut();
        let we_running = s.manager.refresh_we_status();
        publish_panel_slot(&out_tx, &s.config, we_running, None);
    }

    // 延迟创建 Slint 窗口：收到显式 OpenPanel 指令前保持纯 Headless 等待，
    // 绝不初始化 Slint/GPU 上下文，也不触发全图壁纸解码。
    let mut initial_anchor: Option<SidecarAnchor> = None;
    let mut latest_theme: Option<bool> = None;
    let mut should_open = false;
    while let Ok(cmd) = cmd_rx.recv() {
        match cmd {
            UiCommand::OpenPanel => {
                should_open = true;
                break;
            }
            UiCommand::Anchor(next) => {
                initial_anchor = next;
            }
            UiCommand::HidePanel => {}
            UiCommand::ApplyConfig(next) => {
                let mut s = state.borrow_mut();
                s.manager.update_dirs(next.we_dir(), next.native_dir());
                s.manager.set_include_we_builtins(next.include_we_builtins);
                s.config = next;
                let we_running = s.manager.refresh_we_status();
                publish_panel_slot(&out_tx, &s.config, we_running, s.active_title.as_deref());
            }
            UiCommand::SurfaceChanged => {}
            UiCommand::ThemeChanged(light) => {
                latest_theme = Some(light);
            }
            UiCommand::MediaPlaying(playing) => {
                state.borrow_mut().music_playing = playing;
            }
            UiCommand::NextWallpaper => {
                let mut s = state.borrow_mut();
                if s.manager.refresh_we_status() {
                    let _ = s.manager.we_next_on(None);
                }
            }
            UiCommand::PauseWe => {
                let s = state.borrow();
                let _ = s.manager.we_set_paused(true);
            }
            UiCommand::MuteWe => {
                let mut s = state.borrow_mut();
                let next = !s.we_muted;
                if s.manager.we_set_muted(next).is_ok() {
                    s.manual_mute = next;
                    s.we_muted = next;
                }
            }
            UiCommand::Shutdown => {
                let _ = ipc_thread.join();
                return Ok(());
            }
        }
    }
    if !should_open {
        let _ = ipc_thread.join();
        return Ok(());
    }

    let ui = AppWindow::new().map_err(io::Error::other)?;
    {
        let close_tx = out_tx.clone();
        ui.window().on_close_requested(move || {
            let _ = close_tx.send(Outgoing::StandaloneClosed);
            CloseRequestResponse::HideWindow
        });
    }

    let feedback = Timer::default();
    let clear_feedback = ui.as_weak();
    ui.on_status_tip_changed(move || {
        let weak = clear_feedback.clone();
        feedback.stop();
        feedback.start(
            TimerMode::SingleShot,
            Duration::from_millis(2400),
            move || {
                if let Some(ui) = weak.upgrade() {
                    ui.set_status_tip("".into());
                }
            },
        );
    });

    {
        let cfg = state.borrow().config.clone();
        let initial_light = cfg
            .theme_override_bool()
            .or(latest_theme)
            .unwrap_or_else(is_apps_light_theme);
        ui.set_is_light(initial_light);
        sync_surface(&ui, cfg.theme_override_bool());
        ui.set_auto_mute_on_music(cfg.auto_mute_on_music);
        ui.set_auto_theme_from_wallpaper(cfg.auto_theme_from_wallpaper);
    }

    let current_target = {
        let state = state.clone();
        move |ui: &AppWindow| {
            state
                .borrow()
                .targets
                .get(ui.get_target_index() as usize)
                .map(|(target, _)| target.clone())
        }
    };

    let update_active = {
        let ui = ui.as_weak();
        let state = state.clone();
        let current_target = current_target.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let index = current_target(&ui).and_then(|target| {
                let s = state.borrow();
                let id = s.active.get(&target)?;
                s.entries.iter().position(|entry| &entry.id == id)
            });
            ui.set_active_index(index.map_or(-1, |index| index as i32));
        }
    };

    let sync_ui_list = {
        let ui = ui.as_weak();
        let state = state.clone();
        let current_target = current_target.clone();
        let update_active = update_active.clone();
        let out_tx = out_tx.clone();
        move || {
            let Some(ui) = ui.upgrade() else { return };
            let previous_target = current_target(&ui);
            let (is_we, screens, selected, items, paths, cancel) = {
                let mut s = state.borrow_mut();
                let is_we = s.manager.refresh_we_status();
                if ui.get_we_running() != is_we {
                    ui.set_we_paused(false);
                    ui.set_we_muted(false);
                    s.we_muted = false;
                }
                let screens = screen_targets(is_we);
                let selected = if s.targets == screens {
                    ui.get_target_index()
                } else if let Some(Target::Native(_)) = previous_target {
                    screens
                        .iter()
                        .position(|(target, _)| Some(target) == previous_target.as_ref())
                        .unwrap_or(0) as i32
                } else {
                    0
                };
                s.targets = screens.clone();
                let list = s.manager.list_wallpapers();
                let items = list
                    .iter()
                    .map(|entry| WallpaperItem {
                        title: entry.title.as_str().into(),
                        subtitle: entry.subtitle.as_str().into(),
                        preview: Image::default(),
                    })
                    .collect::<Vec<_>>();
                let paths = list
                    .iter()
                    .map(|entry| entry.preview_path.clone())
                    .collect::<Vec<_>>();
                s.entries = list;
                let cancel = Arc::new(AtomicBool::new(false));
                let prev = std::mem::replace(&mut s.preview_cancel, cancel.clone());
                prev.store(true, Ordering::Relaxed);
                publish_panel_slot(&out_tx, &s.config, is_we, s.active_title.as_deref());
                (is_we, screens, selected, items, paths, cancel)
            };
            ui.set_targets(ModelRc::new(VecModel::from(
                screens
                    .iter()
                    .map(|(_, label)| label.as_str().into())
                    .collect::<Vec<_>>(),
            )));
            ui.set_target_index(selected);
            ui.set_we_running(is_we);
            ui.set_wallpapers(ModelRc::new(VecModel::from(items)));
            update_active();
            load_previews(&ui, paths, cancel);
        }
    };

    // 窗口已按需创建：立即定位、加载壁纸列表并显示
    {
        let opener = unsafe { GetForegroundWindow() };
        position_window(&ui, opener, initial_anchor);
        sync_ui_list();
        let _ = ui.show();
        focus_panel_window();
    }

    ui.on_select_target(update_active.clone());

    let checked_target = {
        let state = state.clone();
        let current_target = current_target.clone();
        let sync_ui_list = sync_ui_list.clone();
        move |ui: &AppWindow| {
            let (engine, changed) = {
                let mut s = state.borrow_mut();
                let engine = s.manager.refresh_we_status();
                let changed = ui.get_we_running() != engine || s.targets != screen_targets(engine);
                (engine, changed)
            };
            if changed {
                let _ = engine;
                sync_ui_list();
                ui.invoke_report_status("壁纸来源或显示器已变化，请重新选择。".into());
                return None;
            }
            current_target(ui)
        }
    };

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let checked_target = checked_target.clone();
        let update_active = update_active.clone();
        let out_tx = out_tx.clone();
        ui.on_select_wallpaper(move |index| {
            let Some(ui) = ui_weak.upgrade() else { return };
            let Some(target) = checked_target(&ui) else {
                return;
            };
            let entry = {
                let s = state.borrow();
                s.entries.get(index as usize).cloned()
            };
            let Some(entry) = entry else { return };

            let result = {
                let s = state.borrow();
                match &target {
                    Target::All if entry.is_we => s
                        .targets
                        .iter()
                        .filter_map(|(t, _)| match t {
                            Target::Engine(idx) => Some(*idx),
                            _ => None,
                        })
                        .try_for_each(|idx| s.manager.we_apply(&entry, Some(idx))),
                    Target::Engine(idx) => s.manager.we_apply(&entry, Some(*idx)),
                    Target::All => s.manager.apply(&entry),
                    Target::Native(id) => {
                        WallpaperManager::set_native_wallpaper_on(&entry.target_path, Some(id))
                    }
                }
            };
            if let Err(error) = result {
                ui.invoke_report_status(error.into());
                return;
            }

            let mut s = state.borrow_mut();
            let updates_global_theme = target == Target::All || s.targets.len() == 1;
            if target == Target::All {
                s.active.clear();
                let all_targets: Vec<_> = s.targets.iter().map(|(t, _)| t.clone()).collect();
                for t in all_targets {
                    s.active.insert(t, entry.id.clone());
                }
            } else {
                s.active.remove(&Target::All);
                s.active.insert(target, entry.id.clone());
            }
            s.active_title = Some(entry.title.clone());
            let light = if updates_global_theme
                && ui.get_auto_theme_from_wallpaper()
                && s.config.theme_override_bool().is_none()
            {
                WallpaperManager::sample_top_center_luma(&entry.preview_path)
                    .map(|luma| luma > LUMA_LIGHT_THRESHOLD)
            } else {
                None
            };
            if let Some(is_light) = light && lumi_sdk::surface::CURRENT.get(false).is_none() {
                ui.set_is_light(is_light);
            }
            let _ = out_tx.send(Outgoing::WallpaperApplied {
                id: Some(entry.id.clone()),
                title: entry.title.clone(),
                light,
            });
            let we_running = ui.get_we_running();
            publish_panel_slot(&out_tx, &s.config, we_running, s.active_title.as_deref());
            drop(s);

            update_active();
            let status = if entry.is_we {
                "已发送应用指令"
            } else {
                "已应用"
            };
            ui.invoke_report_status(format!("{status} · {}", entry.title).into());
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let checked_target = checked_target.clone();
        let update_active = update_active.clone();
        let out_tx = out_tx.clone();
        ui.on_next_wallpaper(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let Some(target) = checked_target(&ui) else {
                return;
            };
            if ui.get_we_running() {
                let index = match target {
                    Target::Engine(idx) => Some(idx),
                    _ => None,
                };
                let res = state.borrow().manager.we_next_on(index);
                match res {
                    Ok(()) => {
                        let mut s = state.borrow_mut();
                        if target == Target::All {
                            s.active.clear();
                        } else {
                            s.active.remove(&Target::All);
                            s.active.remove(&target);
                        }
                        s.active_title = Some("Wallpaper Engine".into());
                        let _ = out_tx.send(Outgoing::WallpaperApplied {
                            id: None,
                            title: "Wallpaper Engine".into(),
                            light: None,
                        });
                        publish_panel_slot(&out_tx, &s.config, true, s.active_title.as_deref());
                        drop(s);
                        update_active();
                        ui.invoke_report_status("已发送下一张指令".into());
                    }
                    Err(error) => ui.invoke_report_status(error.into()),
                }
            } else {
                let count = state.borrow().entries.len() as i32;
                if count > 0 {
                    ui.invoke_select_wallpaper((ui.get_active_index() + 1) % count);
                }
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_toggle_we_pause(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let next = !ui.get_we_paused();
            match state.borrow().manager.we_set_paused(next) {
                Ok(_) => {
                    ui.set_we_paused(next);
                    ui.invoke_report_status(
                        if next {
                            "已暂停动态壁纸渲染"
                        } else {
                            "已恢复动态壁纸渲染"
                        }
                        .into(),
                    );
                }
                Err(err) => ui.invoke_report_status(err.into()),
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_toggle_we_mute(move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let next = !ui.get_we_muted();
            let mut s = state.borrow_mut();
            match s.manager.we_set_muted(next) {
                Ok(_) => {
                    s.manual_mute = next;
                    s.we_muted = next;
                    ui.set_we_muted(next);
                    ui.invoke_report_status(
                        if next {
                            "已静音动态壁纸声音"
                        } else {
                            "已恢复动态壁纸声音"
                        }
                        .into(),
                    );
                }
                Err(err) => ui.invoke_report_status(err.into()),
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        ui.on_toggle_auto_mute(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_auto_mute_on_music();
                ui.set_auto_mute_on_music(next);
                let mut s = state.borrow_mut();
                s.config.auto_mute_on_music = next;
                s.sync_mute(&ui);
                ui.invoke_report_status(
                    if next {
                        "已开启：播放音乐时自动静音 Wallpaper Engine"
                    } else {
                        "已关闭：放歌自动静音 WE"
                    }
                    .into(),
                );
            }
        });
    }

    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let out_tx = out_tx.clone();
        ui.on_toggle_auto_theme(move || {
            if let Some(ui) = ui_weak.upgrade() {
                let next = !ui.get_auto_theme_from_wallpaper();
                ui.set_auto_theme_from_wallpaper(next);
                let mut s = state.borrow_mut();
                s.config.auto_theme_from_wallpaper = next;
                if !next {
                    let sys_light = is_apps_light_theme();
                    ui.set_is_light(sys_light);
                    sync_surface(&ui, s.config.theme_override_bool());
                    let _ = out_tx.send(Outgoing::ThemeHint(None));
                }
                ui.invoke_report_status(
                    if next {
                        "已开启：切换壁纸时按顶部亮度同步灵动岛暗/亮色"
                    } else {
                        "已关闭顶部取色联动，恢复跟随系统主题"
                    }
                    .into(),
                );
            }
        });
    }

    {
        let sync_ui_list = sync_ui_list.clone();
        ui.on_refresh_list(sync_ui_list);
    }

    let cmd_timer = Timer::default();
    {
        let ui_weak = ui.as_weak();
        let state = state.clone();
        let sync_ui_list = sync_ui_list.clone();
        let out_tx = out_tx.clone();
        let mut anchor = initial_anchor;
        let mut had_focus = same_process(unsafe { GetForegroundWindow() });
        let mut was_down = pointer_down();
        let mut opened_at: Option<Instant> = Some(Instant::now());
        cmd_timer.start(TimerMode::Repeated, Duration::from_millis(32), move || {
            let Some(ui) = ui_weak.upgrade() else { return };
            let mut opened_this_tick = false;
            for cmd in cmd_rx.try_iter() {
                match cmd {
                    UiCommand::OpenPanel => {
                        let opener = unsafe { GetForegroundWindow() };
                        position_window(&ui, opener, anchor);
                        sync_ui_list();
                        let _ = ui.show();
                        focus_panel_window();
                        had_focus = same_process(unsafe { GetForegroundWindow() });
                        was_down = pointer_down();
                        opened_at = Some(Instant::now());
                        opened_this_tick = true;
                    }
                    UiCommand::Anchor(next) => {
                        let was_anchored = anchor.is_some();
                        anchor = next;
                        if ui.window().is_visible() {
                            if anchor.is_some() {
                                position_window(&ui, unsafe { GetForegroundWindow() }, anchor);
                            } else if was_anchored {
                                let _ = ui.hide();
                                let _ = out_tx.send(Outgoing::StandaloneClosed);
                            }
                        }
                    }
                    UiCommand::HidePanel => {
                        if ui.window().is_visible() {
                            let _ = ui.hide();
                            let _ = out_tx.send(Outgoing::StandaloneClosed);
                        }
                    }
                    UiCommand::NextWallpaper => {
                        if state.borrow().entries.is_empty() {
                            sync_ui_list();
                        }
                        ui.invoke_next_wallpaper();
                    }
                    UiCommand::PauseWe => ui.invoke_toggle_we_pause(),
                    UiCommand::MuteWe => ui.invoke_toggle_we_mute(),
                    UiCommand::ApplyConfig(next) => {
                        let mut s = state.borrow_mut();
                        let list_changed = s.config.we_workshop_dir != next.we_workshop_dir
                            || s.config.native_dir != next.native_dir
                            || s.config.include_we_builtins != next.include_we_builtins;
                        s.manager.update_dirs(next.we_dir(), next.native_dir());
                        s.manager.set_include_we_builtins(next.include_we_builtins);
                        s.config = next.clone();
                        if !next.enabled && ui.window().is_visible() {
                            let _ = ui.hide();
                            let _ = out_tx.send(Outgoing::StandaloneClosed);
                        }
                        ui.set_auto_mute_on_music(next.auto_mute_on_music);
                        ui.set_auto_theme_from_wallpaper(next.auto_theme_from_wallpaper);
                        if let Some(light) = next.theme_override_bool() {
                            ui.set_is_light(light);
                            let _ = out_tx.send(Outgoing::ThemeHint(Some(light)));
                        } else if !next.auto_theme_from_wallpaper {
                            let _ = out_tx.send(Outgoing::ThemeHint(None));
                        }
                        sync_surface(&ui, next.theme_override_bool());
                        s.sync_mute(&ui);
                        let we_running = s.manager.refresh_we_status();
                        publish_panel_slot(&out_tx, &s.config, we_running, s.active_title.as_deref());
                        drop(s);
                        if list_changed {
                            sync_ui_list();
                        }
                    }
                    UiCommand::SurfaceChanged => {
                        sync_surface(&ui, state.borrow().config.theme_override_bool());
                    }
                    UiCommand::ThemeChanged(light) => {
                        if state.borrow().config.theme_override_bool().is_none() {
                            ui.set_is_light(light);
                        }
                    }
                    UiCommand::MediaPlaying(playing) => {
                        let mut s = state.borrow_mut();
                        s.music_playing = playing;
                        s.sync_mute(&ui);
                    }
                    UiCommand::Shutdown => {
                        let _ = slint::quit_event_loop();
                        return;
                    }
                }
            }
            if ui.window().is_visible() {
                let focused = same_process(unsafe { GetForegroundWindow() });
                let down = pointer_down();
                let allow_focus_loss = opened_at
                    .is_none_or(|instant| instant.elapsed() >= OPEN_FOCUS_GRACE);
                if !opened_this_tick
                    && should_hide_panel(
                        had_focus,
                        focused,
                        down && !was_down,
                        allow_focus_loss,
                        pointer_over_panel_process,
                    )
                {
                    let _ = ui.hide();
                    opened_at = None;
                    let _ = out_tx.send(Outgoing::StandaloneClosed);
                }
                had_focus = focused;
                was_down = down;
            }
        });
    }

    let run_result = slint::run_event_loop_until_quit().map_err(io::Error::other);
    cmd_timer.stop();
    let _ = ui.hide();
    // Restore Wallpaper Engine mute state on exit.
    {
        let mut s = state.borrow_mut();
        s.music_playing = false;
        s.manual_mute = false;
        s.sync_mute(&ui);
    }
    let _ = ipc_thread.join();
    run_result
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::{Manifest, PluginKind};
    use slint::{
        LogicalPosition, Rgb8Pixel,
        platform::{
            Platform, PointerEventButton, WindowAdapter, WindowEvent, set_platform,
            software_renderer::{MinimalSoftwareWindow, RepaintBufferType},
        },
    };

    #[test]
    fn anchor_follows_all_edges_on_a_monitor_with_negative_coordinates() {
        let work = RECT { left: -1440, top: -100, right: 0, bottom: 860 };
        let bounds = [-900, 300, -700, 350];
        let origin = |edge| panel_origin(work, 500, 300, 12, Some(SidecarAnchor { bounds, dpi: 144, edge }));
        assert_eq!(origin(SidecarEdge::Top), (-1050, 362));
        assert_eq!(origin(SidecarEdge::Bottom), (-1050, -12));
        assert_eq!(origin(SidecarEdge::Left), (-688, 175));
        assert_eq!(origin(SidecarEdge::Right), (-1412, 175));
        let clamped = panel_origin(work, 500, 300, 12, Some(SidecarAnchor {
            bounds: [-1440, 800, -1390, 820], dpi: 144, edge: SidecarEdge::Top,
        }));
        assert_eq!(clamped, (-1440, 560));
    }

    #[test]
    fn dismisses_on_outside_press_or_focus_loss() {
        assert!(should_hide_panel(false, false, true, true, || false));
        assert!(should_hide_panel(true, false, false, true, || unreachable!()));
        assert!(!should_hide_panel(true, false, false, false, || unreachable!()));
        assert!(should_hide_panel(false, false, true, false, || false));
        assert!(!should_hide_panel(true, true, true, true, || true));
        assert!(!should_hide_panel(false, false, false, true, || unreachable!()));
    }

    #[test]
    fn manifest_is_valid_sidecar_and_parses_default_wallpaper_config() {
        let manifest: Manifest = serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        assert_eq!(manifest.id, "wallpaper");
        assert_eq!(manifest.kind, PluginKind::Sidecar);
        assert_eq!(manifest.slots.len(), 1);
        assert_eq!(manifest.slots[0].id, "panel");
        let values = manifest.config_values(Default::default()).unwrap();
        let config = WallpaperConfig::from_payload(PluginConfig {
            schema_version: 1,
            revision: 0,
            values,
        })
        .unwrap();
        assert!(config.enabled);
        assert!(config.auto_mute_on_music);
        assert!(config.auto_theme_from_wallpaper);
        assert_eq!(config.theme_override, "auto");
        assert!(!config.include_we_builtins);
    }

    struct TestPlatform(Rc<MinimalSoftwareWindow>);

    impl Platform for TestPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
    }

    #[test]
    fn scrolls_to_the_last_wallpaper() {
        let window = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        set_platform(Box::new(TestPlatform(window.clone()))).unwrap();
        let ui = AppWindow::new().unwrap();
        ui.set_wallpapers(ModelRc::new(VecModel::from(
            (0..61)
                .map(|index| WallpaperItem {
                    title: format!("Wallpaper {index}").into(),
                    subtitle: "Scene".into(),
                    preview: Image::default(),
                })
                .collect::<Vec<_>>(),
        )));
        ui.set_targets(ModelRc::new(VecModel::from(vec![
            "所有屏幕".into(),
            "Wallpaper Engine 屏幕 1".into(),
            "Wallpaper Engine 屏幕 2".into(),
        ])));
        ui.set_we_running(true);
        let clicked = Rc::new(std::cell::Cell::new(-1));
        let result = clicked.clone();
        ui.on_select_wallpaper(move |index| result.set(index));
        ui.show().unwrap();

        let position = LogicalPosition::new(85.0, 485.0);
        for width in [900, 500] {
            window.set_size(PhysicalSize::new(width, 650));
            let mut buffer = vec![Rgb8Pixel::default(); (width * 650) as usize];
            window.draw_if_needed(|renderer| {
                renderer.render(&mut buffer, width as usize);
            });
            ui.window().dispatch_event(WindowEvent::PointerScrolled {
                position,
                delta_x: 0.0,
                delta_y: -20000.0,
            });
            clicked.set(-1);
            ui.window().dispatch_event(WindowEvent::PointerPressed {
                position,
                button: PointerEventButton::Left,
            });
            ui.window().dispatch_event(WindowEvent::PointerReleased {
                position,
                button: PointerEventButton::Left,
            });
            assert_eq!(clicked.get(), 60, "at window width {width}");
        }
    }
}
