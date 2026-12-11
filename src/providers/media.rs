use std::sync::{Arc, Mutex, mpsc};

use lumi_core::event::{MediaProgress, MediaSessionInfo};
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

#[derive(Default)]
pub struct Lyrics {
    worker: Option<LyricsWorker>,
    result: Arc<Mutex<Option<LyricResult>>>,
    requested: Option<TrackKey>,
    requested_identity: Option<(String, String, String, Option<u64>)>,
}

impl Lyrics {
    pub fn sync_track(
        &mut self,
        state: &mut IslandState,
        config: &lumi_core::config::Island,
        ui_thread: u32,
        supplied: Option<&Arc<LyricTimeline>>,
    ) -> bool {
        let query = (config.enabled && config.show_lyrics)
            .then(|| state.lyric_query())
            .flatten();
        let track = query.as_ref().map(|q| q.track.clone());
        let supplied = track.as_ref().zip(supplied);
        if let Some((track, timeline)) = supplied {
            if self.requested.take().is_some()
                && let Some(worker) = &self.worker
            {
                worker.request_query(None);
            }
            self.requested_identity = None;
            return state.set_lyrics(track, Some(Arc::clone(timeline)));
        }
        let identity = query.as_ref().map(LyricQuery::identity_key);
        if self.requested_identity == identity {
            return false;
        }
        let same_track = self.requested == track;
        if !same_track {
            state.clear_lyrics();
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
        true
    }

    pub fn apply_result(&self, state: &mut IslandState) -> bool {
        let result = self
            .result
            .lock()
            .ok()
            .and_then(|mut pending| pending.take());
        if let Some((track, timeline)) = result
            && self.requested.as_ref() == Some(&track)
        {
            return state.set_lyrics(&track, timeline);
        }
        false
    }
}

pub struct BridgeConnection<T> {
    pub server: T,
    pub events: mpsc::Receiver<BridgeEvent>,
}

impl<T> BridgeConnection<T> {
    pub fn start(
        ui_thread: u32,
        start: impl FnOnce(Box<dyn FnMut(BridgeEvent) + Send>) -> std::io::Result<T>,
    ) -> std::io::Result<Self> {
        let (sender, events) = mpsc::channel();
        let server = start(Box::new(move |event| {
            if sender.send(event).is_ok() {
                let _ =
                    unsafe { PostThreadMessageW(ui_thread, BRIDGE_EVENTS, WPARAM(0), LPARAM(0)) };
            }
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
