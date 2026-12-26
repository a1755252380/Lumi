use std::sync::{Arc, Mutex};

use lumi_core::{
    config::AppConfig,
    event::{MediaProgress, MediaSessionInfo},
    lyrics::SharedLyrics,
};
use lumi_island::{
    IslandState,
    bridge::BridgeEvent,
    lyrics::{LyricQuery, LyricTimeline, LyricsWorker, TrackKey},
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostThreadMessageW,
};

use crate::host::{BRIDGE_EVENTS, LYRICS_READY};

pub type LyricResult = (TrackKey, Option<Arc<LyricTimeline>>);

/// 多消费者按需激活：任意一个歌词消费者启用时才启动后台请求与 Worker。
pub fn wants_lyrics(config: &AppConfig) -> bool {
    (config.island.enabled && config.island.show_lyrics)
        || config.lyrics.enabled
        || (config.widgets.enabled
            && (config.widgets.shows(1)
                || config
                    .widgets
                    .shows(lumi_core::desktop_layout::LYRICS_WIDGET_INDEX)))
}

#[derive(Default)]
pub struct LyricsSync {
    pub redraw: bool,
    pub broadcast: Option<Option<Arc<SharedLyrics>>>,
}

#[derive(Default)]
pub struct Lyrics {
    worker: Option<LyricsWorker>,
    result: Arc<Mutex<Option<LyricResult>>>,
    requested: Option<TrackKey>,
    requested_identity: Option<(String, String, String, Option<u64>)>,
    current_shared: Option<(TrackKey, Arc<SharedLyrics>)>,
}

impl Lyrics {
    pub fn sync_track(
        &mut self,
        state: &mut IslandState,
        config: &AppConfig,
        ui_thread: u32,
        supplied: Option<&Arc<LyricTimeline>>,
    ) -> LyricsSync {
        let active = wants_lyrics(config);
        if !active {
            let had_any = self.requested.is_some()
                || self.current_shared.is_some()
                || self.worker.is_some();
            self.requested = None;
            self.current_shared = None;
            self.requested_identity = None;
            // 无任何消费者启用时销毁 Worker，确保零空转常驻。
            self.worker = None;
            state.clear_lyrics();
            return LyricsSync {
                redraw: had_any,
                broadcast: had_any.then_some(None),
            };
        }

        let query = state.lyric_query();
        let track = query.as_ref().map(|q| q.track.clone());
        let supplied = track.as_ref().zip(supplied);
        if let Some((track, timeline)) = supplied {
            if self.requested.take().is_some()
                && let Some(worker) = &self.worker
            {
                worker.request_query(None);
            }
            self.requested_identity = None;
            let shared = timeline.to_shared(&track.title, &track.artist);
            let shared_changed = self
                .current_shared
                .as_ref()
                .is_none_or(|(t, s)| t != track || !Arc::ptr_eq(s, &shared) && **s != *shared);
            self.current_shared = Some((track.clone(), Arc::clone(&shared)));
            let redraw = state.set_lyrics(track, Some(Arc::clone(timeline)));
            return LyricsSync {
                redraw,
                broadcast: shared_changed.then_some(Some(shared)),
            };
        }

        let identity = query.as_ref().map(LyricQuery::identity_key);
        if self.requested_identity == identity {
            return LyricsSync::default();
        }
        let same_track = self.requested == track;
        let mut broadcast = None;
        if !same_track {
            state.clear_lyrics();
            if self.current_shared.take().is_some() {
                broadcast = Some(None);
            }
        }
        if self.worker.is_none() && query.is_some() {
            let mailbox = Arc::clone(&self.result);
            match LyricsWorker::start(move |track, timeline| {
                if let Ok(mut pending) = mailbox.lock() {
                    *pending = Some((track, timeline));
                    let _ = unsafe {
                        PostThreadMessageW(ui_thread, LYRICS_READY, WPARAM(0), LPARAM(0))
                    };
                }
            }) {
                Ok(worker) => self.worker = Some(worker),
                Err(error) => eprintln!("Unable to start lyrics worker: {error}"),
            }
        }
        self.requested = track;
        self.requested_identity = identity;
        if let Some(worker) = &self.worker {
            worker.request_query(query);
        }
        LyricsSync {
            redraw: true,
            broadcast,
        }
    }

    /// 供新开启的消费者立即获得当前曲目已缓存的共享歌词。
    pub fn current_shared(&self) -> Option<Arc<SharedLyrics>> {
        self.current_shared
            .as_ref()
            .map(|(_, shared)| Arc::clone(shared))
    }

    pub fn apply_result(&mut self, state: &mut IslandState) -> LyricsSync {
        let result = self
            .result
            .lock()
            .ok()
            .and_then(|mut pending| pending.take());
        if let Some((track, timeline)) = result
            && self.requested.as_ref() == Some(&track)
        {
            let shared = timeline
                .as_ref()
                .map(|tl| tl.to_shared(&track.title, &track.artist));
            self.current_shared = shared
                .as_ref()
                .map(|s| (track.clone(), Arc::clone(s)));
            let redraw = state.set_lyrics(&track, timeline);
            return LyricsSync {
                redraw,
                broadcast: Some(shared),
            };
        }
        LyricsSync::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wants_lyrics_activates_per_consumer_and_releases_when_all_off() {
        let mut config = AppConfig::default();
        config.island.enabled = false;
        config.island.show_lyrics = false;
        config.lyrics.enabled = false;
        config.widgets.enabled = false;
        assert!(!wants_lyrics(&config));

        config.lyrics.enabled = true;
        assert!(wants_lyrics(&config));

        config.lyrics.enabled = false;
        config.island.enabled = true;
        config.island.show_lyrics = true;
        assert!(wants_lyrics(&config));

        config.island.show_lyrics = false;
        config.widgets.enabled = true;
        config.widgets.lyrics_widget_enabled = true;
        assert!(wants_lyrics(&config));

        config.widgets.lyrics_widget_enabled = false;
        assert!(!wants_lyrics(&config));
    }
}

pub struct BridgeConnection<T> {
    pub server: T,
    pub(crate) events: Arc<crate::host::mailbox::Mailbox<BridgeEvent>>,
}

impl<T> BridgeConnection<T> {
    pub fn start(
        ui_thread: u32,
        start: impl FnOnce(Box<dyn FnMut(BridgeEvent) + Send>) -> std::io::Result<T>,
    ) -> std::io::Result<Self> {
        let events = Arc::new(crate::host::mailbox::Mailbox::new(
            ui_thread,
            BRIDGE_EVENTS,
            2,
        ));
        let sender = events.clone();
        let server = start(Box::new(move |event| {
            // 播放、切歌和清空共用一个最新快照，提示另保留一条。
            sender.send(
                event,
                |a, b| {
                    matches!(a, BridgeEvent::Toast { .. }) == matches!(b, BridgeEvent::Toast { .. })
                },
                |_| true,
            );
        }))?;
        Ok(Self { server, events })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaSource {
    Pipe,
    Wnp,
    #[default]
    Smtc,
}

pub struct ExternalMedia {
    pub info: MediaSessionInfo,
    pub progress: Option<MediaProgress>,
    pub timeline: Option<Arc<LyricTimeline>>,
}

pub(crate) fn focus_player(media: &lumi_core::event::MediaSessionInfo) {
    use windows::{
        Win32::{
            Foundation::{BOOL, CloseHandle, HWND, LPARAM},
            Storage::Packaging::Appx::GetApplicationUserModelId,
            System::Threading::{OpenProcess, PROCESS_NAME_FORMAT, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
            UI::WindowsAndMessaging::{
                EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
                SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
            },
        },
        core::PWSTR,
    };

    struct Search<'a> {
        source: String,
        title: &'a str,
        window: HWND,
        score: u8,
    }

    unsafe extern "system" fn inspect(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data.0 as *mut Search<'_>) };
        if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
            return BOOL(1);
        }
        let mut title = [0u16; 512];
        let title_len = unsafe { GetWindowTextW(hwnd, &mut title) }.max(0) as usize;
        if title_len == 0 {
            return BOOL(1);
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return BOOL(1); };
        let mut app = [0u16; 512];
        let mut app_len = app.len() as u32;
        let app_matches = unsafe { GetApplicationUserModelId(process, &mut app_len, PWSTR(app.as_mut_ptr())) }.0 == 0
            && String::from_utf16_lossy(&app[..(app_len as usize).saturating_sub(1).min(app.len())]).eq_ignore_ascii_case(&search.source);
        let mut path = [0u16; 1024];
        let mut path_len = path.len() as u32;
        let found = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_FORMAT(0), PWSTR(path.as_mut_ptr()), &mut path_len) }.is_ok();
        let _ = unsafe { CloseHandle(process) };
        let path = String::from_utf16_lossy(&path[..(path_len as usize).min(path.len())]).to_ascii_lowercase();
        let exe = std::path::Path::new(&path).file_stem().and_then(|name| name.to_str()).unwrap_or("");
        let known = match search.source.as_str() {
            "网易云音乐" | "netease cloud music" | "netease" => "cloudmusic",
            "qq 音乐" | "qq音乐" => "qqmusic",
            "酷狗音乐" => "kugou",
            "酷我音乐" => "kuwo",
            "google chrome" => "chrome",
            "microsoft edge" => "msedge",
            "mozilla firefox" => "firefox",
            name => name.trim_end_matches(".exe"),
        };
        if app_matches || (found && !exe.is_empty() && (known == exe || search.source.split(['.', '!', '_']).any(|part| part == exe))) {
            let track_matches = !search.title.is_empty() && String::from_utf16_lossy(&title[..title_len]).contains(search.title);
            let score = 1 + u8::from(app_matches) + u8::from(track_matches);
            if score > search.score {
                search.window = hwnd;
                search.score = score;
            }
        }
        BOOL(1)
    }

    if media.source_app.is_empty() {
        return;
    }
    let mut search = Search { source: media.source_app.to_ascii_lowercase(), title: &media.title, window: HWND::default(), score: 0 };
    unsafe {
        let _ = EnumWindows(Some(inspect), LPARAM((&mut search as *mut Search<'_>) as isize));
        if search.score > 0 {
            if IsIconic(search.window).as_bool() {
                let _ = ShowWindowAsync(search.window, SW_RESTORE);
            }
            let _ = SetForegroundWindow(search.window);
        }
    }
}

#[cfg(test)]
mod bridge_tests {
    use super::*;

    #[test]
    fn slow_ui_sees_last_media_and_latest_toast() {
        let mut bridge = BridgeConnection::start(0, Ok).unwrap();
        for i in 0..10000 {
            (bridge.server)(BridgeEvent::MediaUpdated(
                MediaSessionInfo {
                    title: i.to_string(),
                    ..Default::default()
                },
                None,
                None,
            ));
            (bridge.server)(BridgeEvent::Toast {
                title: i.to_string(),
                detail: String::new(),
                duration_ms: 1000,
            });
        }
        (bridge.server)(BridgeEvent::MediaCleared);
        assert!(matches!(bridge.events.take().as_slice(),
            [BridgeEvent::Toast { title, .. }, BridgeEvent::MediaCleared] if title == "9999"));
    }
}
