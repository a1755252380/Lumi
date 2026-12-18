#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod host;
mod modules;
mod providers;
mod runtime;

use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::w,
};

use host::Instance;

fn main() {
    host::crash::install();
    if std::env::args().any(|arg| arg == "--update-dialog") {
        lumi_settings::run_update_dialog();
        return;
    }
    if std::env::args().any(|arg| {
        matches!(arg.as_str(), "--settings" | "--settings-salary" | "--settings-update")
    }) {
        lumi_settings::run_settings();
        return;
    }
    if std::env::args().any(|arg| arg == "--chat") {
        modules::chat::run();
        return;
    }
    if std::env::args().any(|arg| arg == "--mail") {
        modules::mail::run();
        return;
    }
    let instance = Instance::acquire(w!("Local\\Lumi.Singleton"));
    let result = match &instance {
        Ok(Some(_)) => runtime::app::run(),
        Ok(None) => {
            Instance::notify_existing();
            return;
        }
        Err(error) => Err(error.clone().into()),
    };
    if let Err(error) = result {
        eprintln!("Lumi: {error}");
        let message: Vec<_> = format!("Lumi 无法运行\n{error}")
            .encode_utf16()
            .chain([0])
            .collect();
        unsafe {
            MessageBoxW(
                None,
                windows::core::PCWSTR(message.as_ptr()),
                w!("Lumi 微光"),
                MB_OK | MB_ICONERROR,
            )
        };
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use lumi_core::{
        config::AppConfig,
        event::{LumiEvent, MediaProgress, MediaSessionInfo},
    };
    use windows::{
        Win32::Foundation::{HWND, RECT},
        core::PCWSTR,
    };

    use crate::{
        host::{ConfigFile, Instance, SAVE_DELAY},
        modules::{island::Scene, visualizer::SpectrumPlacement},
        providers::{MediaSource, Services},
    };

    #[test]
    fn spectrum_stays_inside_work_area_and_round_trips_position_at_nonstandard_dpi() {
        let work = RECT {
            left: -1920,
            top: 50,
            right: 0,
            bottom: 1010,
        };
        let visualizer = lumi_core::config::Visualizer::default();
        let default = SpectrumPlacement::for_config(work, work, 144, &visualizer);
        assert!(default.bounds.bottom < work.bottom);
        assert_eq!(
            default.bounds.left - work.left,
            work.right - default.bounds.right
        );

        let mut moved = default;
        moved.bounds = moved.at(work.left - 200, work.bottom + 200);
        assert_eq!(moved.bounds.left, work.left);
        assert_eq!(moved.bounds.bottom, work.bottom);
        assert_eq!(
            SpectrumPlacement::for_config(work, work, 144, &lumi_core::config::Visualizer {
                position: Some(moved.position()), ..visualizer
            }).bounds,
            moved.bounds
        );
    }

    #[test]
    fn config_file_ignores_unchanged_disk_state_without_cancelling_a_pending_edit() {
        let persisted = AppConfig::default();
        let pending = Some(Instant::now() + SAVE_DELAY);
        let mut file = ConfigFile {
            persisted: persisted.clone(),
            pending,
        };

        assert!(file.accept_external(persisted.clone()).is_none());
        assert_eq!(file.pending, pending);

        let mut external = persisted;
        external.island.enabled = !external.island.enabled;
        assert!(matches!(
            file.accept_external(external.clone()),
            Some(LumiEvent::ConfigReloaded(updated)) if *updated == external
        ));
        assert_eq!(file.pending, None);
        assert!(file.accept_external(external).is_none());
    }

    #[test]
    fn bridge_fallback_restores_smtc_progress_even_during_a_pending_seek() {
        let config = AppConfig::default();
        let (sender, _receiver) = std::sync::mpsc::channel();
        let events = crate::host::EventSink { sender, thread: 0 };
        let mut scene = Scene::new(HWND::default(), &config.island, events);
        let smtc = MediaSessionInfo {
            title: "Same track".into(),
            artist: "Artist".into(),
            album: String::new(),
            lyric: None,
            is_playing: false,
            can_seek: true,
            accent_rgb: None,
            artwork: None,
            source_app: "Native player".into(),
            ..Default::default()
        };
        let native_progress = MediaProgress {
            position_seconds: 12.0,
            duration_seconds: 180.0,
            sampled_at: Instant::now(),
        };
        let mut services = Services {
            smtc_snapshot: (Some(smtc.clone()), Some(native_progress)),
            media_source: MediaSource::Pipe,
            ..Services::default()
        };
        let bridge_media = MediaSessionInfo {
            source_app: "Bridge".into(),
            ..smtc.clone()
        };
        scene.update_media(Some(bridge_media), true, &config.visualizer);
        scene.state.update_progress(Some(MediaProgress {
            position_seconds: 40.0,
            ..native_progress
        }));
        assert!(scene.state.preview_seek(0.5));
        assert_eq!(scene.state.commit_seek(Instant::now()), Some(90.0));

        assert!(services.sync_media_source(&mut scene, &config, false, false));
        assert_eq!(services.media_source, MediaSource::Smtc);
        assert_eq!(scene.state.media, Some(smtc));
        assert_eq!(scene.state.progress, Some(native_progress));
    }

    #[test]
    fn singleton_rejects_second_handle_and_can_be_reacquired_after_drop() {
        let name: Vec<u16> = format!("Local\\Lumi.Singleton.Test.{}", std::process::id())
            .encode_utf16()
            .chain([0])
            .collect();
        let name = PCWSTR(name.as_ptr());
        let first = Instance::acquire(name).unwrap().unwrap();
        assert!(Instance::acquire(name).unwrap().is_none());
        drop(first);
        assert!(Instance::acquire(name).unwrap().is_some());
    }
}
