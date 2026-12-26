use std::sync::{Arc, Mutex};

use lumi_audio::{
    cycle_default, list_endpoints, loopback::LoopbackCapture, set_default_endpoint, set_mute,
    set_volume,
};
use lumi_core::{
    config::{AppConfig, Audio},
    event::{LumiEvent, AudioFlow},
};
use lumi_island::{IslandHit, IslandState};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::PostThreadMessageW,
    },
    core::Result as WinResult,
};

use crate::{
    host::{AUDIO_FLOWS, SPECTRUM_EVENT},
    modules::island::Scene,
};

pub struct SpectrumCapture {
    workers: Vec<(bool, LoopbackCapture)>,
    pending: Arc<Mutex<Option<LumiEvent>>>,
}

impl SpectrumCapture {
    pub fn start(thread: u32, config: &lumi_core::config::Visualizer) -> WinResult<Self> {
        let pending = Arc::new(Mutex::new(None));
        let mut workers = Vec::new();
        let sources = config.source.split(',').collect::<Vec<_>>();
        let frames = Arc::new(Mutex::new(vec![None::<[f32; 64]>; sources.len()]));
        for (index, source) in sources.into_iter().enumerate() {
            let is_system = source == "system";
            let mailbox = Arc::clone(&pending);
            let frames = Arc::clone(&frames);
            workers.push((is_system, LoopbackCapture::configured(
                source.into(), config.response.clone(), config.battery_saver, move |event| {
                    // 每个进程独立重连，取各频段最大值，单个播放器暂停不能清空其他音源。
                    let Ok(mut frames) = frames.lock() else { return };
                    frames[index] = match event {
                        LumiEvent::SpectrumReady(bars) => Some(bars),
                        LumiEvent::SpectrumIdle => None,
                        _ => return,
                    };
                    let mut active = frames.iter().flatten().copied();
                    let event = match active.next() {
                        Some(first) => LumiEvent::SpectrumReady(active.fold(first, |mut mix, bars| {
                            for (out, level) in mix.iter_mut().zip(bars) { *out = out.max(level); }
                            mix
                        })),
                        None => LumiEvent::SpectrumIdle,
                    };
                    let post = mailbox.lock().is_ok_and(|mut pending| pending.replace(event).is_none());
                    if post && unsafe { PostThreadMessageW(thread, SPECTRUM_EVENT, WPARAM(0), LPARAM(0)) }.is_err()
                        && let Ok(mut pending) = mailbox.lock() {
                        pending.take();
                    }
                },
            )?));
        }
        Ok(Self { workers, pending })
    }

    /// 仅对系统输出源响应默认播放设备变更；进程回环不绑定物理端点，避免误重连造成瞬断。
    pub fn reconnect(&self) {
        for (is_system, worker) in &self.workers {
            if *is_system {
                worker.reconnect();
            }
        }
    }

    pub fn take(&self) -> Option<LumiEvent> {
        self.pending.lock().ok()?.take()
    }
}

pub fn refresh_endpoints(state: &mut IslandState, config: &Audio) -> bool {
    let shortcuts = [&config.hotkey_cycle_output, &config.hotkey_cycle_input];
    let mut changed = false;
    for (hint, shortcut) in state.audio_shortcuts.iter_mut().zip(shortcuts) {
        if hint != shortcut {
            hint.clone_from(shortcut);
            changed = true;
        }
    }
    for flow in AUDIO_FLOWS {
        match list_endpoints(flow, config) {
            Ok(endpoints) => changed |= state.update_endpoints(flow, endpoints),
            Err(error) => eprintln!("Unable to enumerate {flow:?} endpoints: {error}"),
        }
    }
    changed
}

pub fn audio_title(flow: AudioFlow) -> &'static str {
    match flow {
        AudioFlow::Render => "播放设备",
        AudioFlow::Capture => "录音设备",
    }
}

pub fn cycle_audio(
    host: HWND,
    scene: &mut Scene,
    config: &AppConfig,
    flow: AudioFlow,
) -> WinResult<()> {
    let detail = match cycle_default(flow, &config.audio) {
        Ok(Some(endpoint)) => endpoint.display_name,
        Ok(None) => "没有其他可用设备".into(),
        Err(error) => {
            eprintln!("Unable to switch {flow:?} endpoint: {error}");
            "切换失败".into()
        }
    };
    scene.audio_endpoints_refreshed = true;
    if config.island.enabled {
        scene.refresh_endpoints(&config.audio);
        scene.show_toast(host, &config.island, audio_title(flow), detail)?;
        scene.redraw(host, &config.island)?;
    }
    Ok(())
}

pub fn select_endpoint(
    host: HWND,
    scene: &mut Scene,
    config: &AppConfig,
    flow: AudioFlow,
    id: &str,
) -> WinResult<()> {
    let Some(device) = scene
        .state
        .devices(flow)
        .iter()
        .find(|device| device.id == id)
    else {
        return Ok(());
    };
    let detail = match set_default_endpoint(id) {
        Ok(()) => device.display_name.clone(),
        Err(error) => {
            eprintln!("Unable to set the default {flow:?} endpoint: {error}");
            "切换失败".into()
        }
    };
    scene.refresh_endpoints(&config.audio);
    scene.show_toast(host, &config.island, audio_title(flow), detail)
}

pub fn toggle_output_mute(state: &mut IslandState) {
    if let Some(device) = state
        .devices_mut(AudioFlow::Render)
        .iter_mut()
        .find(|device| device.is_default)
    {
        match set_mute(&device.id, !device.muted) {
            Ok(()) => device.muted = !device.muted,
            Err(error) => eprintln!("Unable to toggle endpoint mute: {error}"),
        }
    }
}

pub fn set_output_volume(state: &mut IslandState, fraction: f32) -> bool {
    let Some(device) = state
        .devices_mut(AudioFlow::Render)
        .iter_mut()
        .find(|device| device.is_default)
    else {
        return false;
    };
    let volume = fraction.clamp(0.0, 1.0);
    let needs_unmute = volume > 0.0 && device.muted;
    let same_volume = (device.volume - volume).abs() < 0.002
        && !((volume == 0.0 && device.volume != 0.0) || (volume == 1.0 && device.volume != 1.0));
    if same_volume && !needs_unmute {
        return false;
    }
    if device.volume != volume {
        if let Err(error) = set_volume(&device.id, volume) {
            eprintln!("Unable to set endpoint volume: {error}");
            return false;
        }
        device.volume = volume;
    }
    if needs_unmute {
        let _ = set_mute(&device.id, false);
        device.muted = false;
    }
    true
}

pub fn wheel_volume(state: &mut IslandState, hit: Option<IslandHit>, delta: i16) -> bool {
    let device = match hit {
        Some(IslandHit::SelectEndpoint { flow, device_id }) => state
            .devices_mut(flow)
            .iter_mut()
            .find(|device| device.id == device_id),
        Some(IslandHit::ToggleOutputMute | IslandHit::SetOutputVolume { .. }) => state
            .devices_mut(AudioFlow::Render)
            .iter_mut()
            .find(|device| device.is_default),
        _ => None,
    };
    let Some(device) = device else {
        return false;
    };
    let volume = (device.volume + f32::from(delta) * (0.05 / 120.0)).clamp(0.0, 1.0);
    let needs_unmute = delta > 0 && volume > 0.0 && device.muted;
    if volume == device.volume && !needs_unmute {
        return false;
    }
    if volume != device.volume {
        if let Err(error) = set_volume(&device.id, volume) {
            eprintln!("Unable to adjust endpoint volume: {error}");
            return false;
        }
        device.volume = volume;
    }
    if needs_unmute {
        let _ = set_mute(&device.id, false);
        device.muted = false;
    }
    true
}
