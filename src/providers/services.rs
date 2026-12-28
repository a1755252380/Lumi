use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
};

use lumi_audio::AudioNotifier;
use lumi_core::{
    config::{AppConfig, Island},
    event::{LumiEvent, MediaProgress, MediaSessionInfo, SystemIndicatorEvent},
    theme,
};
use lumi_devices::DeviceMonitor;
use lumi_island::{IndicatorMonitor, IslandHit, SmtcMonitor, lyrics::LyricTimeline, wnp::WnpBridge};
use lumi_mail::MailMonitor;
use lumi_plugin_host::{
    DevHost, PipeHost,
    registry::{self, PackKind, PackWatcher, Registry},
};
use lumi_quota::QuotaMonitor;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{KillTimer, PostThreadMessageW},
    },
    core::Result as WinResult,
};

use crate::{
    host::{BRIDGE_EVENTS, COMPANION_EVENTS, EventSink, INDICATOR_TIMER, PACKS_CHANGED, set_timer},
    modules::island::Scene,
    providers::{
        audio::SpectrumCapture,
        media::{BridgeConnection, ExternalMedia, MediaSource},
    },
};
#[derive(Default)]
pub struct Services {
    pub(crate) devices: Option<DeviceMonitor>,
    pub(crate) mail: Option<(MailMonitor, mpsc::Receiver<LumiEvent>)>,
    pub(crate) quota: Option<(QuotaMonitor, mpsc::Receiver<LumiEvent>)>,
    pub(crate) audio: Option<AudioNotifier>,
    pub(crate) audio_registration_failed: bool,
    pub(crate) smtc: Option<SmtcMonitor>,
    pub(crate) smtc_snapshot: (Option<MediaSessionInfo>, Option<MediaProgress>),
    pub(crate) bridge: Option<PipeHost>,
    pub(crate) dev_plugins: Option<DevHost>,
    pub(crate) packs: Registry,
    pub(crate) pack_watcher: Option<PackWatcher>,
    pub(crate) wnp: Option<BridgeConnection<WnpBridge>>,
    pub(crate) pipe_snapshot: Option<ExternalMedia>,
    pub(crate) wnp_snapshot: Option<ExternalMedia>,
    pub(crate) media_source: MediaSource,
    pub(crate) loopback: Option<SpectrumCapture>,
    pub(crate) loopback_requested: Option<(String,String,bool)>,
    pub(crate) indicators: Option<IndicatorMonitor>,
    pub(crate) seen_indicators: u8,
    pub(crate) wallpaper_theme_hint: Option<bool>,
}

impl Services {
    pub(crate) fn configure_mail_quota(&mut self, config: &AppConfig, previous: Option<&AppConfig>, thread: u32) {
        let mail_active = config.mail.enabled;
        let quota_active = config.quota.enabled && lumi_quota::has_active_sources(&config.quota);
        if !mail_active || previous.is_some_and(|old| old.mail != config.mail) {
            self.mail = None;
        }
        if !quota_active || previous.is_some_and(|old| {
            old.quota.poll_interval_secs != config.quota.poll_interval_secs
                || lumi_quota::effective_sources(&old.quota) != lumi_quota::effective_sources(&config.quota)
        }) {
            self.quota = None;
        }
        if mail_active && self.mail.is_none() {
            let (sender, receiver) = mpsc::channel();
            match MailMonitor::start(&config.mail, companion_publish(thread, sender)) {
                Ok(Some(worker)) => self.mail = Some((worker, receiver)),
                Ok(None) => {}
                Err(error) => eprintln!("Unable to start the mailbox worker: {error}"),
            }
        }
        if quota_active && self.quota.is_none() {
            let (sender, receiver) = mpsc::channel();
            match QuotaMonitor::start(&config.quota, companion_publish(thread, sender)) {
                Ok(Some(worker)) => self.quota = Some((worker, receiver)),
                Ok(None) => {}
                Err(error) => eprintln!("Unable to start the quota worker: {error}"),
            }
        }
    }

    pub(crate) fn configure_dev_plugins(&mut self, config: &AppConfig, thread: u32) {
        if !config.plugins.enabled {
            self.dev_plugins = None;
        } else if self.dev_plugins.is_none() {
            match DevHost::start_with_theme(move || unsafe {
                PostThreadMessageW(thread, BRIDGE_EVENTS, WPARAM(0), LPARAM(0)).is_ok()
            }, config) {
                Ok(host) => self.dev_plugins = Some(host),
                Err(error) => eprintln!("Unable to start the development plugin host: {error}"),
            }
        }
    }

    pub(crate) fn refresh_devices(&self) {
        if let Some(monitor) = &self.devices {
            monitor.refresh();
        }
    }

    pub(crate) fn broadcast_theme(&self, light: bool) {
        if let Some(host) = &self.dev_plugins {
            host.broadcast_theme(light);
        }
    }

    pub(crate) fn broadcast_media_playing(&self, playing: bool) {
        if let Some(host) = &self.dev_plugins {
            host.broadcast_media_playing(playing);
        }
    }

    pub(crate) fn declared_plugin_hotkeys(&self) -> Vec<lumi_plugin_host::PluginHotkeyDecl> {
        self.dev_plugins
            .as_ref()
            .map(DevHost::declared_hotkeys)
            .unwrap_or_default()
    }

    pub(crate) fn dispatch_plugin_hotkey(&self, plugin_id: &str, hotkey_id: &str) {
        if let Some(host) = &self.dev_plugins {
            host.send_hotkey(plugin_id, hotkey_id);
        }
    }

    pub(crate) fn reload_packs(&mut self, config: &AppConfig, path: &Path, thread: u32) {
        self.pack_watcher = None;
        if !config.plugins.enabled {
            self.packs = Registry::default();
            return;
        }
        let roots = pack_roots(path);
        self.packs = Registry::scan(&roots, true, &config.plugins.disabled_packs);
        match registry::watch(&roots, move || {
            let _ = unsafe { PostThreadMessageW(thread, PACKS_CHANGED, WPARAM(0), LPARAM(0)) };
        }) {
            Ok(watcher) => self.pack_watcher = Some(watcher),
            Err(error) => eprintln!("Unable to watch plugin pack directories: {error}"),
        }
    }

    pub(crate) fn light_mode(&self, config: &AppConfig) -> bool {
        match config.island.theme_mode.as_str() {
            "dark" => return false,
            "light" => return true,
            _ => {}
        }
        if let Some(light) = self.wallpaper_theme_hint {
            return light;
        }
        config.plugins.theme_pack.as_deref()
            .and_then(|id| self.packs.find(PackKind::Theme, id))
            .and_then(|pack| pack.light_mode)
            .unwrap_or_else(theme::is_apps_light_theme)
    }

    pub(crate) fn configure_devices(
        &mut self,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        events: &EventSink,
        path: &Path,
    ) {
        if !config.devices.enabled || previous.is_some_and(|old| {
            old.devices.poll_interval_secs != config.devices.poll_interval_secs
                || old.devices.low_battery_threshold != config.devices.low_battery_threshold
        }) {
            self.devices = None;
        }
        if config.devices.enabled && self.devices.is_none() {
            let protocol = self.packs.first(PackKind::Hid).map_or_else(
                || companion_asset(path, "protocols/hid_devices.toml"),
                |pack| pack.manifest.clone(),
            );
            let events = events.clone();
            match DeviceMonitor::start(&config.devices, protocol, move |event| events.send(event)) {
                Ok(monitor) => self.devices = monitor,
                Err(error) => eprintln!("Unable to monitor wireless devices: {error}"),
            }
        }
    }

    /// 统一判定当前是否存在活跃的频谱消费者。返回 `true` 表示本次从运行转为停止。
    pub(crate) fn sync_loopback(&mut self, scene: &Scene, config: &AppConfig, events: &EventSink) -> bool {
        let demand = LoopbackDemand {
            desktop_spectrum: config.visualizer.enabled
                && config.visualizer.mount != "embedded_only"
                && scene.spectrum_allowed,
            island_media: scene.visible
                && scene.island_allowed
                && scene.state.media.as_ref().is_some_and(|media| media.is_playing),
            dock_spectrum: scene.dock.uses_spectrum() && scene.overlays_allowed,
            widget_music: config.widgets.enabled
                && config.widgets.shows(1)
                && scene.show_windows
                && !(scene.foreground.state == lumi_core::avoidance::ForegroundState::Fullscreen
                    && config.widgets.fullscreen_pause),
        };
        let v = &config.visualizer;
        // 热键按操作枚举设备。只有灵动岛、Dock 音频卡片和回环采集需要常驻端点通知。
        if !demand.needs_notifications(config.island.enabled, scene.dock.uses_audio()) {
            self.audio = None;
            self.audio_registration_failed = false;
        } else if self.audio.is_none() && !self.audio_registration_failed {
            let events = events.clone();
            match AudioNotifier::new(&Default::default(), Box::new(move |event| events.send(event))) {
                Ok(audio) => self.audio = Some(audio),
                Err(error) => {
                    self.audio_registration_failed = true;
                    eprintln!("Unable to watch audio endpoints: {error}");
                }
            }
        }
        if !demand.needs_capture() {
            let stopped = self.loopback.take().is_some();
            self.loopback_requested = None;
            return stopped;
        }
        if self.loopback_requested.as_ref().is_some_and(|(source, response, saver)| {
            source == &v.source && response == &v.response && *saver == v.battery_saver
        }) {
            return false;
        }
        self.loopback = None;
        self.loopback_requested = None;
        match SpectrumCapture::start(events.thread, v) {
            Ok(capture) => {
                self.loopback_requested = Some((v.source.clone(), v.response.clone(), v.battery_saver));
                self.loopback = Some(capture);
            }
            Err(error) => eprintln!("Unable to start the spectrum capture: {error}"),
        }
        false
    }

    pub(crate) fn configure(
        &mut self,
        host: HWND,
        config: &AppConfig,
        previous: Option<&AppConfig>,
        events: &EventSink,
    ) -> WinResult<()> {
        if config.plugins.enabled && config.plugins.pipe_server {
            if self.bridge.is_none() {
                let thread = events.thread;
                match PipeHost::start(move || unsafe {
                    PostThreadMessageW(thread, BRIDGE_EVENTS, WPARAM(0), LPARAM(0)).is_ok()
                }) {
                    Ok(bridge) => self.bridge = Some(bridge),
                    Err(error) => eprintln!("Unable to start the plugin pipe: {error}"),
                }
            }
        } else {
            self.bridge = None;
            self.pipe_snapshot = None;
        }
        if config.plugins.enabled
            && (config.plugins.native_enabled || config.plugins.native_library.is_some())
            && !previous.is_some_and(|old| old.plugins.enabled
                && old.plugins.native_enabled == config.plugins.native_enabled
                && old.plugins.native_library == config.plugins.native_library)
        {
            eprintln!("Lumi no longer loads native DLL plugins. Use an executable plugin.");
        }
        if !config.plugins.enabled
            || !config.plugins.wnp_enabled
            || previous.is_some_and(|old| old.plugins.wnp_port != config.plugins.wnp_port)
        {
            self.wnp = None;
            self.wnp_snapshot = None;
        }
        if config.plugins.enabled && config.plugins.wnp_enabled && self.wnp.is_none() {
            let port = config.plugins.wnp_port;
            match BridgeConnection::start(events.thread, |publish| WnpBridge::start(port, publish))
            {
                Ok(wnp) => self.wnp = Some(wnp),
                Err(error) => {
                    eprintln!("Unable to start WebNowPlaying on 127.0.0.1:{port}: {error}")
                }
            }
        }

        // 配置重载时允许重试此前失败的音频通知注册。
        self.audio_registration_failed = false;

        self.configure_dev_plugins(config, events.thread);
        if let Some(host) = &self.dev_plugins {
            host.sync_persona(config);
            host.sync_surfaces(config);
        }

        let needs_lyrics_widget = config.widgets.enabled
            && config
                .widgets
                .shows(lumi_core::desktop_layout::LYRICS_WIDGET_INDEX);
        let needs_timeline = config.island.enabled
            || config.lyrics.enabled
            || (config.widgets.enabled && config.widgets.shows(1))
            || needs_lyrics_widget;
        let needs_media = needs_timeline
            || (config.visualizer.enabled && config.visualizer.sync_album_color);
        let with_indicators = config.island.enabled && config.island.show_system_indicators;
        if !needs_media {
            self.smtc = None;
            self.smtc_snapshot = (None, None);
            self.indicators = None;
            self.seen_indicators = 0;
            let _ = unsafe { KillTimer(host, INDICATOR_TIMER) };
            return Ok(());
        }
        if self.smtc.is_none()
            || previous.is_some_and(|old| {
                let old_lyrics_widget = old.widgets.enabled
                    && old
                        .widgets
                        .shows(lumi_core::desktop_layout::LYRICS_WIDGET_INDEX);
                let old_timeline = old.island.enabled
                    || old.lyrics.enabled
                    || (old.widgets.enabled && old.widgets.shows(1))
                    || old_lyrics_widget;
                old_timeline != needs_timeline
                    || (old.island.enabled && old.island.show_system_indicators) != with_indicators
            })
        {
            self.smtc = None;
            self.indicators = None;
            self.seen_indicators = 0;
            let _ = unsafe { KillTimer(host, INDICATOR_TIMER) };
            let events = events.clone();
            let callback = move |event| events.send(event);
            let result = if needs_timeline {
                SmtcMonitor::for_island(callback, with_indicators)
            } else {
                SmtcMonitor::new(callback)
            };
            match result {
                Ok(smtc) => {
                    smtc.set_source(config.visualizer.source.clone());
                    self.smtc = Some(smtc);
                }
                Err(error) => {
                    eprintln!("Unable to watch media sessions: {error}");
                    if with_indicators {
                        self.indicators = Some(IndicatorMonitor::new());
                        set_timer(host, INDICATOR_TIMER, 125)?;
                    }
                }
            }
        } else if previous.is_none_or(|old| old.visualizer.source != config.visualizer.source)
            && let Some(smtc) = &self.smtc {
                smtc.set_source(config.visualizer.source.clone());
            }
        Ok(())
    }

    pub(crate) fn active_external(&self) -> Option<(MediaSource, &ExternalMedia)> {
        self.pipe_snapshot
            .as_ref()
            .map(|media| (MediaSource::Pipe, media))
            .or_else(|| {
                self.wnp_snapshot
                    .as_ref()
                    .map(|media| (MediaSource::Wnp, media))
            })
    }

    pub(crate) fn sync_media_source(
        &mut self,
        scene: &mut Scene,
        config: &AppConfig,
        pipe_updated: bool,
        wnp_updated: bool,
    ) -> bool {
        let (source, info, progress, updated) = match self.active_external() {
            Some((source, media)) => (
                source,
                Some(&media.info),
                media.progress,
                if source == MediaSource::Pipe {
                    pipe_updated
                } else {
                    wnp_updated
                },
            ),
            None => (
                MediaSource::Smtc,
                self.smtc_snapshot.0.as_ref(),
                self.smtc_snapshot.1,
                false,
            ),
        };
        let source_changed = self.media_source != source;
        if updated || source_changed {
            let media_changed =
                scene.update_media(info.cloned(), source_changed, &config.visualizer);
            let progress_changed = scene.update_media_progress(progress, &config.island);
            self.media_source = source;
            return media_changed || progress_changed;
        }
        false
    }

    pub(crate) fn external_timeline(&self) -> Option<&Arc<LyricTimeline>> {
        self.active_external()
            .and_then(|(_, media)| media.timeline.as_ref())
    }

    pub(crate) fn seek_external(&self, seconds: f64, duration: Option<f64>) -> bool {
        match self.media_source {
            MediaSource::Pipe => self
                .bridge
                .as_ref()
                .is_some_and(|bridge| bridge.seek(seconds)),
            MediaSource::Wnp => self
                .wnp
                .as_ref()
                .zip(duration)
                .is_some_and(|(wnp, duration)| wnp.server.seek(seconds, duration)),
            MediaSource::Smtc => false,
        }
    }

    pub(crate) fn control(&self, hit: IslandHit) {
        match self.media_source {
            MediaSource::Pipe => {
                if let Some(bridge) = &self.bridge {
                    match hit {
                        IslandHit::MediaPrev => bridge.previous(),
                        IslandHit::MediaPlayPause => bridge.toggle(),
                        IslandHit::MediaNext => bridge.next(),
                        _ => return,
                    };
                }
                return;
            }
            MediaSource::Wnp => {
                if let Some(wnp) = &self.wnp {
                    match hit {
                        IslandHit::MediaPrev => wnp.server.previous(),
                        IslandHit::MediaPlayPause => wnp.server.toggle(),
                        IslandHit::MediaNext => wnp.server.next(),
                        _ => return,
                    };
                }
                return;
            }
            MediaSource::Smtc => {}
        }
        if let Some(media) = &self.smtc {
            let result = match hit {
                IslandHit::MediaPrev => media.previous_track(),
                IslandHit::MediaPlayPause => media.toggle_play_pause(),
                IslandHit::MediaNext => media.next_track(),
                _ => return,
            };
            if let Err(error) = result {
                eprintln!("Unable to queue media control: {error}");
            }
        }
    }

    pub(crate) fn indicator(
        &mut self,
        host: HWND,
        scene: &mut Scene,
        event: SystemIndicatorEvent,
        config: &Island,
    ) -> WinResult<bool> {
        let mut redraw = false;
        let (mask, title, detail) = match event {
            SystemIndicatorEvent::CapsLock(active) => (
                1,
                "Caps Lock",
                if active {
                    "大写已开启"
                } else {
                    "大写已关闭"
                }
                .into(),
            ),
            SystemIndicatorEvent::ImeChinese(active) => (
                2,
                "输入法",
                if active {
                    "中文输入"
                } else {
                    "英文输入"
                }
                .into(),
            ),
            SystemIndicatorEvent::Volume { level, muted } => {
                if let Some(device) = scene
                    .state
                    .render_devices
                    .iter_mut()
                    .find(|device| device.is_default)
                {
                    redraw = device.volume != level || device.muted != muted;
                    device.volume = level;
                    device.muted = muted;
                }
                (
                    4,
                    "音量",
                    if muted {
                        "静音".into()
                    } else {
                        format!("{:.0}%", level * 100.0)
                    },
                )
            }
            SystemIndicatorEvent::Power {
                on_ac,
                battery_percent,
            } => {
                let source = if on_ac {
                    "已接通电源"
                } else {
                    "使用电池"
                };
                let detail = battery_percent
                    .map_or_else(|| source.into(), |value| format!("{source} · {value}%"));
                (8, "电源", detail)
            }
        };
        // The initial readings establish a baseline without showing startup toasts.
        let known = self.seen_indicators & mask != 0;
        self.seen_indicators |= mask;
        if known
            && scene
                .state
                .toast
                .as_ref()
                .is_none_or(|toast| toast.title == title)
        {
            scene.show_toast(host, config, title, detail)?;
            redraw = true;
        }
        Ok(redraw)
    }
}


pub fn companion_publish(thread: u32, sender: mpsc::Sender<LumiEvent>) -> impl Fn(LumiEvent) {
    move |event| {
        if sender.send(event).is_ok() {
            let _ = unsafe { PostThreadMessageW(thread, COMPANION_EVENTS, WPARAM(0), LPARAM(0)) };
        }
    }
}

pub fn pack_roots(config_path: &Path) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(appdata) = std::env::var_os("APPDATA") {
        roots.push(PathBuf::from(appdata).join("Lumi/packs"));
    }
    roots.push(config_path.with_file_name("packs"));
    roots.push(config_path.with_file_name("assets"));
    if let Ok(exe) = std::env::current_exe() {
        roots.push(exe.with_file_name("assets"));
        if let Some(project) = exe.ancestors().skip(1).take(5).find(|dir| dir.join("Cargo.toml").is_file()) {
            roots.push(project.join("assets"));
        }
    }
    if let Ok(current) = std::env::current_dir() {
        roots.push(current.join("assets"));
    }
    let mut unique = std::collections::HashSet::new();
    roots.retain(|path| unique.insert(path.clone()));
    roots
}

pub fn companion_asset(config_path: &Path, relative: &str) -> PathBuf {
    let installed = config_path.with_file_name("assets").join(relative);
    if installed.exists() {
        return installed;
    }
    if let Ok(exe) = std::env::current_exe() {
        let beside_exe = exe.with_file_name("assets").join(relative);
        if beside_exe.exists() {
            return beside_exe;
        }
    }
    let local = Path::new("assets").join(relative);
    if local.exists() { local } else { installed }
}

/// 频谱专属采集的活跃消费者快照；最后一个消费者关闭或全部暂停后立即释放 WASAPI 回环。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LoopbackDemand {
    pub(crate) desktop_spectrum: bool,
    pub(crate) island_media: bool,
    pub(crate) dock_spectrum: bool,
    pub(crate) widget_music: bool,
}

impl LoopbackDemand {
    fn needs_notifications(self, island: bool, dock_audio: bool) -> bool {
        island || dock_audio || self.needs_capture()
    }

    pub(crate) fn needs_capture(self) -> bool {
        self.desktop_spectrum || self.island_media || self.dock_spectrum || self.widget_music
    }
}

#[cfg(test)]
mod tests {
    use super::LoopbackDemand;

    #[test]
    fn loopback_releases_only_after_the_last_active_consumer_stops() {
        let mut demand = LoopbackDemand {
            desktop_spectrum: true,
            island_media: true,
            dock_spectrum: true,
            widget_music: true,
        };
        assert!(demand.needs_capture());
        demand.desktop_spectrum = false;
        assert!(demand.needs_capture());
        demand.island_media = false;
        assert!(demand.needs_capture());
        demand.dock_spectrum = false;
        assert!(demand.needs_capture());
        demand.widget_music = false;
        assert!(!demand.needs_capture());
        assert!(!demand.needs_notifications(false, false));
        assert!(demand.needs_notifications(true, false));
        assert!(demand.needs_notifications(false, true));
        demand.widget_music = true;
        assert!(demand.needs_notifications(false, false));
    }
}
