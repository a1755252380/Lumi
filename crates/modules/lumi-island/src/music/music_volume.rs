//! Windows 音量混合器中的播放器音量；只操作匹配的应用会话。
use std::{
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

type Job = Box<dyn FnOnce() + Send>;

fn submit(job: Job) -> bool {
    static WORKER: Mutex<Option<mpsc::SyncSender<Job>>> = Mutex::new(None);
    let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if worker.is_none() {
        let (tx, rx) = mpsc::sync_channel::<Job>(2);
        if super::VOLUME
            .spawn(move || {
                while let Ok(job) = rx.recv() {
                    job();
                }
            })
            .is_none()
        {
            return false;
        }
        *worker = Some(tx);
    }
    worker.as_ref().is_some_and(|tx| tx.try_send(job).is_ok())
}

fn run(job: impl FnOnce(Instant) -> bool + Send + 'static) -> bool {
    let (tx, rx) = mpsc::sync_channel(1);
    let deadline = Instant::now() + Duration::from_secs(2);
    if !submit(Box::new(move || {
        let _ = tx.send(Instant::now() < deadline && job(deadline));
    })) {
        return false;
    }
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .unwrap_or(false)
}

type Latest = Arc<Mutex<Option<(String, Option<(u32, bool)>)>>>;

/// 采样线程用：只取音量线程上次读到的结果，从不等待。
#[derive(Default)]
pub struct Reader {
    source: String,
    at: Option<Instant>,
    latest: Latest,
}

impl Reader {
    pub fn invalidate(&mut self) {
        self.at = None;
    }

    pub fn poll(&mut self, source: &str) -> Option<(u32, bool)> {
        if source.is_empty() {
            self.source.clear();
            self.at = None;
            return None;
        }
        if self.source != source
            || self
                .at
                .is_none_or(|at| at.elapsed() >= Duration::from_millis(500))
        {
            self.source = source.into();
            self.at = Some(Instant::now());
            let (latest, source) = (self.latest.clone(), source.to_string());
            submit(Box::new(move || {
                let value = read(&source);
                *latest.lock().unwrap_or_else(|e| e.into_inner()) = Some((source, value));
            }));
        }
        self.latest
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .filter(|(read_source, _)| read_source == source)
            .and_then(|(_, value)| *value)
    }
}

fn executable(source: &str) -> Option<String> {
    let source = source.to_lowercase();
    match source.as_str() {
        "kugou" => Some("kugou.exe".into()),
        // QQ 音乐 22.82 起系统媒体会话的身份名改为 Tencent.QQMusic。
        "qqmusic" | "tencent.qqmusic" => Some("qqmusic.exe".into()),
        "spotify" => Some("spotify.exe".into()),
        "汽水音乐" => Some("sodamusic.exe".into()),
        "chrome" => Some("chrome.exe".into()),
        "msedge" => Some("msedge.exe".into()),
        "firefox" => Some("firefox.exe".into()),
        "brave" => Some("brave.exe".into()),
        "opera" => Some("opera.exe".into()),
        "vivaldi" => Some("vivaldi.exe".into()),
        "potplayer" | "potplayermini64" => Some("potplayermini64.exe".into()),
        _ if source.ends_with(".exe") && !source.contains(['\\', '/']) => Some(source),
        _ => None,
    }
}

mod platform {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            Media::Audio::{
                AudioSessionStateExpired, DEVICE_STATE_ACTIVE, IAudioSessionControl2,
                IAudioSessionManager2, IMMDeviceEnumerator, ISimpleAudioVolume, MMDeviceEnumerator,
                eRender,
            },
            Storage::Packaging::Appx::GetApplicationUserModelId,
            System::{
                Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx},
                Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION},
            },
        },
        core::{Interface, PWSTR},
    };

    fn matches(pid: u32, source: &str) -> bool {
        if source.eq_ignore_ascii_case("kwmusic.exe")
            && super::super::player_process::image_is(pid, "KwService.exe")
        {
            return super::super::kuwo::is_service(pid);
        }
        if let Some(exe) = super::executable(source) {
            return super::super::player_process::image_is(pid, &exe);
        }
        if pid == 0 || !source.contains('!') {
            return false;
        }
        unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut id = [0u16; 512];
            let mut length = id.len() as u32;
            let result = GetApplicationUserModelId(process, &mut length, PWSTR(id.as_mut_ptr()));
            let _ = CloseHandle(process);
            result.is_ok()
                && length > 0
                && (length as usize) <= id.len()
                && String::from_utf16_lossy(&id[..length as usize - 1]).eq_ignore_ascii_case(source)
        }
    }

    pub fn sessions(source: &str) -> Vec<ISimpleAudioVolume> {
        if source.is_empty() {
            return Vec::new();
        }
        unsafe {
            thread_local! {
                static ENUMERATOR: Option<IMMDeviceEnumerator> = unsafe {
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()
                };
            }
            ENUMERATOR.with(|enumerator| {
                let mut volumes = Vec::new();
                let Some(enumerator) = enumerator else {
                    return volumes;
                };
                let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
                else {
                    return volumes;
                };
                for d in 0..devices.GetCount().unwrap_or(0) {
                    let Ok(device) = devices.Item(d) else {
                        continue;
                    };
                    let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)
                    else {
                        continue;
                    };
                    let Ok(sessions) = manager.GetSessionEnumerator() else {
                        continue;
                    };
                    for s in 0..sessions.GetCount().unwrap_or(0) {
                        let Ok(session) = sessions.GetSession(s) else {
                            continue;
                        };
                        if session.GetState().ok() == Some(AudioSessionStateExpired) {
                            continue;
                        }
                        let Ok(control) = session.cast::<IAudioSessionControl2>() else {
                            continue;
                        };
                        if !control
                            .GetProcessId()
                            .ok()
                            .is_some_and(|pid| matches(pid, source))
                        {
                            continue;
                        }
                        if let Ok(volume) = session.cast::<ISimpleAudioVolume>() {
                            volumes.push(volume);
                        }
                    }
                }
                volumes
            })
        }
    }
}

pub fn read(source: &str) -> Option<(u32, bool)> {
    platform::sessions(source)
        .iter()
        .filter_map(|session| unsafe {
            Some((
                (session.GetMasterVolume().ok()? * 100.0).round() as u32,
                session.GetMute().ok()?.as_bool(),
            ))
        })
        .reduce(|a, b| (a.0.max(b.0), a.1 && b.1))
}

pub fn set_volume(source: &str, percent: u32) -> bool {
    let source = source.to_string();
    run(move |deadline| {
        apply(&source, deadline, |session| unsafe {
            session
                .SetMasterVolume(percent.min(100) as f32 / 100.0, std::ptr::null())
                .is_ok()
                && Instant::now() < deadline
                && session.SetMute(false, std::ptr::null()).is_ok()
        })
    })
}

pub fn set_mute(source: &str, muted: bool) -> bool {
    let source = source.to_string();
    run(move |deadline| {
        apply(&source, deadline, |session| unsafe {
            session.SetMute(muted, std::ptr::null()).is_ok()
        })
    })
}

fn apply(
    source: &str,
    deadline: Instant,
    change: impl Fn(&windows::Win32::Media::Audio::ISimpleAudioVolume) -> bool,
) -> bool {
    let sessions = platform::sessions(source);
    let mut success = !sessions.is_empty();
    for session in &sessions {
        if Instant::now() >= deadline {
            return false;
        }
        success = change(session) && success;
    }
    success
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_names_require_an_exact_executable_or_packaged_identity() {
        for (source, exe) in [
            ("QQMusic.exe", "qqmusic.exe"),
            ("Tencent.QQMusic", "qqmusic.exe"),
            ("kugou", "kugou.exe"),
            ("汽水音乐", "sodamusic.exe"),
            ("Chrome", "chrome.exe"),
            ("MSEdge", "msedge.exe"),
        ] {
            assert_eq!(executable(source).as_deref(), Some(exe));
        }
        for source in [
            "",
            "music",
            "QQMusic.exe.bak",
            r"C:\QQMusic.exe",
            "SpotifyAB.SpotifyMusic_123!Spotify",
        ] {
            assert_eq!(executable(source), None);
        }
    }

    #[test]
    fn unknown_player_cannot_change_system_volume() {
        assert_eq!(read("aether-missing-player.exe"), None);
        assert!(!set_volume("aether-missing-player.exe", 100));
        assert!(!set_mute("", true));
    }
}
