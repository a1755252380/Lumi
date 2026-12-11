//! 系统会话缺少曲长时，只读酷狗本机的歌曲元数据。
use std::{
    ffi::c_void,
    time::{Duration, Instant},
};

fn track(raw: &[u8], filename: &str) -> Option<(String, f64)> {
    let value = serde_json::Deserializer::from_slice(raw)
        .into_iter::<serde_json::Value>()
        .next()?
        .ok()?;
    if value.get("type")?.as_str()? != "song" || value.get("filename")?.as_str()? != filename {
        return None;
    }
    let hash = value.get("hash")?.as_str()?;
    if hash.len() != 32 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let duration = value.get("duration")?;
    let duration = duration
        .as_str()
        .and_then(|v| v.parse::<f64>().ok())
        .or_else(|| duration.as_f64())?
        / 1000.0;
    if !duration.is_finite() || duration <= 0.0 || duration >= 86400.0 {
        return None;
    }
    Some((filename.split_once(" - ")?.0.to_owned(), duration))
}

fn scan(bytes: &[u8], filename: &str) -> Option<(String, f64)> {
    static MARKER: std::sync::OnceLock<regex::bytes::Regex> = std::sync::OnceLock::new();
    let marker = MARKER.get_or_init(|| regex::bytes::Regex::new(r#""duration":"#).unwrap());
    for found in marker.find_iter(bytes) {
        let offset = found.start();
        let end = (offset + 8192).min(bytes.len());
        let mut raw = Vec::with_capacity(end - offset + 1);
        raw.push(b'{');
        raw.extend_from_slice(&bytes[offset..end]);
        if let Some(metadata) = track(&raw, filename) {
            return Some(metadata);
        }
    }
    None
}

type Handle = *mut c_void;

#[repr(C)]
#[derive(Default)]
struct Region {
    base: usize,
    allocation: usize,
    allocation_protect: u32,
    size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn OpenProcess(access: u32, inherit: i32, pid: u32) -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn ReadProcessMemory(
        handle: Handle,
        address: usize,
        buffer: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn VirtualQueryEx(handle: Handle, address: usize, region: *mut Region, size: usize) -> usize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn EnumWindows(
        callback: unsafe extern "system" fn(Handle, isize) -> i32,
        param: isize,
    ) -> i32;
    fn GetWindowTextW(window: Handle, text: *mut u16, size: i32) -> i32;
    fn GetWindowThreadProcessId(window: Handle, pid: *mut u32) -> u32;
}

struct Process(Handle);
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

fn window_filename(text: &str, title: &str, artist: &str) -> Option<String> {
    let filename = text.trim().strip_suffix(" - 酷狗音乐")?;
    let singer = filename.strip_suffix(&format!(" - {title}"))?;
    if singer.is_empty() {
        return None;
    }
    if !artist.trim().is_empty() && artist != singer {
        let separators = ['、', '/', '&', ',', '，', ';', '；'];
        let singers: Vec<_> = singer
            .split(separators)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let reported: Vec<_> = artist
            .split(separators)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        if reported.is_empty() || !reported.iter().all(|s| singers.contains(s)) {
            return None;
        }
    }
    Some(filename.to_owned())
}

fn current(title: &str, artist: &str) -> Option<(u32, String)> {
    struct Search<'a> {
        title: &'a str,
        artist: &'a str,
        result: Option<(u32, String)>,
    }
    unsafe extern "system" fn visit(window: Handle, param: isize) -> i32 {
        unsafe {
            let search = &mut *(param as *mut Search<'_>);
            let mut text = [0u16; 1024];
            let len = GetWindowTextW(window, text.as_mut_ptr(), 1024);
            if len <= 0 {
                return 1;
            }
            let text = String::from_utf16_lossy(&text[..len as usize]);
            let Some(filename) = window_filename(&text, search.title, search.artist) else {
                return 1;
            };
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if !super::player_process::image_is(pid, "KuGou.exe") {
                return 1;
            }
            search.result = Some((pid, filename));
            0
        }
    }
    let mut search = Search {
        title,
        artist,
        result: None,
    };
    unsafe {
        EnumWindows(visit, &mut search as *mut Search<'_> as isize);
    }
    search.result
}

fn kugou_windows() -> Vec<String> {
    unsafe extern "system" fn visit(window: Handle, param: isize) -> i32 {
        unsafe {
            let found = &mut *(param as *mut Vec<String>);
            let mut text = [0u16; 1024];
            let len = GetWindowTextW(window, text.as_mut_ptr(), 1024);
            if len <= 0 {
                return 1;
            }
            let text = String::from_utf16_lossy(&text[..len as usize]);
            let Some(song) = text.trim().strip_suffix(" - 酷狗音乐") else {
                return 1;
            };
            let mut pid = 0;
            GetWindowThreadProcessId(window, &mut pid);
            if found.len() < 4
                && super::player_process::image_is(pid, "KuGou.exe")
                && !found.iter().any(|s| s == song)
            {
                found.push(song.to_owned());
            }
            1
        }
    }
    let mut found = Vec::new();
    unsafe {
        EnumWindows(visit, &mut found as *mut Vec<String> as isize);
    }
    found
}

#[derive(Clone, Copy, Debug, Default)]
struct Scan {
    cursor: usize,
    start: usize,
    wrapped: bool,
    spent: Duration,
    bytes: u64,
}
impl Scan {
    fn from(cursor: usize) -> Self {
        Self {
            cursor,
            start: cursor,
            ..Default::default()
        }
    }
}

const SLICE: Duration = Duration::from_millis(250);
const ATTEMPT: Duration = Duration::from_secs(2);

enum Step {
    Found((String, f64), usize),
    Pending,
    Done,
}

fn read_slice(pid: u32, filename: &str, state: &mut Scan, slice: Duration) -> Step {
    read_slice_in(pid, "KuGou.exe", filename, state, slice)
}

fn read_slice_in(
    pid: u32,
    exe: &str,
    filename: &str,
    state: &mut Scan,
    slice: Duration,
) -> Step {
    if !super::player_process::image_is(pid, exe) {
        return Step::Done;
    }
    let process = Process(unsafe { OpenProcess(0x410, 0, pid) });
    if process.0.is_null() {
        return Step::Done;
    }
    let started = Instant::now();
    let mut bytes = Vec::new();
    let mut worked = false;
    let finish = |state: &mut Scan, started: Instant, step: Step| {
        state.spent += started.elapsed();
        step
    };
    loop {
        if state.spent + started.elapsed() >= ATTEMPT {
            return finish(state, started, Step::Done);
        }
        if worked && started.elapsed() >= slice {
            return finish(state, started, Step::Pending);
        }
        if state.wrapped && state.cursor >= state.start {
            return finish(state, started, Step::Done);
        }
        let mut region = Region::default();
        let end = (unsafe {
            VirtualQueryEx(
                process.0,
                state.cursor,
                &mut region,
                std::mem::size_of::<Region>(),
            )
        } != 0)
            .then(|| region.base.checked_add(region.size))
            .flatten();
        let Some(end) = end else {
            if state.wrapped || state.start == 0 {
                return finish(state, started, Step::Done);
            }
            state.wrapped = true;
            state.cursor = 0;
            continue;
        };
        if region.state != 0x1000 || region.kind != 0x20000 || region.protect != 4 {
            state.cursor = end;
            continue;
        }
        let offset = state.cursor.saturating_sub(region.base);
        if offset >= region.size {
            state.cursor = end;
            continue;
        }
        let size = (region.size - offset).min(1024 * 1024);
        let mut count = 0;
        if bytes.len() < size {
            bytes.resize(size, 0);
        }
        if unsafe {
            ReadProcessMemory(
                process.0,
                region.base + offset,
                bytes.as_mut_ptr().cast(),
                size,
                &mut count,
            )
        } != 0
        {
            if let Some(metadata) = scan(&bytes[..count], filename) {
                return finish(state, started, Step::Found(metadata, region.base));
            }
        }
        state.bytes += size as u64;
        worked = true;
        state.cursor = if size <= 8192 || offset + size >= region.size {
            end
        } else {
            region.base + offset + size - 8192
        };
    }
}

fn log_scan(filename: &str, outcome: &str, state: &Scan, round: usize) {
    if cfg!(test) {
        return;
    }
    let line = format!(
        "{} 酷狗曲长 · {filename} → {outcome} 第{round}轮 扫描{}MB 用时{}ms\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        state.bytes / 1024 / 1024,
        state.spent.as_millis()
    );
    super::append_log(
        &lumi_core::config::AppConfig::data_dir().join("diagnostics"),
        "lyrics.log",
        &line,
    );
}

const RETRY: [Duration; 3] = [Duration::from_secs(5), Duration::from_secs(30), Duration::MAX];
const WINDOW_RECHECK: Duration = Duration::from_secs(1);

#[derive(Default)]
pub struct Cache {
    key: Option<(u32, String)>,
    value: Option<(String, f64)>,
    checked: Option<Instant>,
    seen: Option<Instant>,
    failures: usize,
    looked: Option<(String, String, Instant, Option<(u32, String)>)>,
    scan: Option<Scan>,
    resume: usize,
    hint: Option<(u32, usize)>,
    missing: Option<(String, String, Instant, bool)>,
}

impl Cache {
    fn report_miss(&mut self, title: &str, artist: &str) {
        if !self
            .missing
            .as_ref()
            .is_some_and(|(t, a, ..)| t == title && a == artist)
        {
            self.missing = Some((title.to_owned(), artist.to_owned(), Instant::now(), false));
        }
        let Some((_, _, since, reported)) = self.missing.as_mut() else {
            return;
        };
        if *reported || since.elapsed() < Duration::from_secs(3) {
            return;
        }
        *reported = true;
        let windows = kugou_windows();
        let shown = if windows.is_empty() {
            "无".to_owned()
        } else {
            windows
                .iter()
                .map(|text| format!("{text}（{}字）", text.chars().count()))
                .collect::<Vec<_>>()
                .join("；")
        };
        let line = format!(
            "{} 酷狗曲长 · {title} - {artist}（{}字）→ 未匹配到酷狗窗口，窗口标题：{shown}\n",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            title.chars().count() + artist.chars().count() + 3
        );
        if !cfg!(test) {
            super::append_log(
                &lumi_core::config::AppConfig::data_dir().join("diagnostics"),
                "lyrics.log",
                &line,
            );
        }
    }

    fn recent_key(&self, title: &str, artist: &str) -> Option<(u32, String)> {
        if self.seen?.elapsed() > Duration::from_secs(2) {
            return None;
        }
        let key = self.key.as_ref()?;
        window_filename(&format!("{} - 酷狗音乐", key.1), title, artist)?;
        Some(key.clone())
    }

    fn window(&mut self, title: &str, artist: &str, fresh: bool) -> Option<(u32, String)> {
        if !fresh {
            if let Some((t, a, at, found)) = &self.looked {
                if t == title && a == artist && at.elapsed() < WINDOW_RECHECK {
                    return found.clone();
                }
            }
        }
        let found = current(title, artist);
        self.looked = Some((title.to_owned(), artist.to_owned(), Instant::now(), found.clone()));
        found
    }

    fn due(&self) -> bool {
        self.value.is_none()
            && self.failures < RETRY.len()
            && self
                .checked
                .is_none_or(|at| self.failures == 0 || at.elapsed() >= RETRY[self.failures - 1])
    }

    pub fn get(&mut self, title: &str, artist: &str, need_duration: bool) -> Option<(String, f64)> {
        let key = if let Some(key) = self.window(title, artist, false) {
            self.seen = Some(Instant::now());
            key
        } else if let Some(key) = self.recent_key(title, artist) {
            key
        } else {
            self.report_miss(title, artist);
            return None;
        };
        self.missing = None;
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key.clone());
            self.value = None;
            self.checked = None;
            self.failures = 0;
            self.scan = None;
            self.resume = self
                .hint
                .filter(|(pid, _)| *pid == key.0)
                .map_or(0, |(_, base)| base);
        }
        if need_duration && (self.scan.is_some() || self.due()) {
            let mut state = self.scan.take().unwrap_or_else(|| Scan::from(self.resume));
            match read_slice(key.0, &key.1, &mut state, SLICE) {
                Step::Found(value, base) => {
                    log_scan(&key.1, "命中", &state, self.failures + 1);
                    super::music_compat::set(
                        "KuGou.exe",
                        super::music_compat::Item::Duration,
                        super::music_compat::Support::Ok,
                    );
                    self.value = Some(value);
                    self.hint = Some((key.0, base));
                }
                Step::Pending => self.scan = Some(state),
                Step::Done => {
                    self.failures += 1;
                    self.checked = Some(Instant::now());
                    self.resume = state.cursor;
                    log_scan(&key.1, "未找到", &state, self.failures);
                    if self.failures >= RETRY.len() {
                        super::music_compat::set(
                            "KuGou.exe",
                            super::music_compat::Item::Duration,
                            super::music_compat::Support::Unavailable(
                                "这首歌在酷狗内存里没有找到时长".into(),
                            ),
                        );
                    }
                }
            }
            if self.window(title, artist, true).is_some_and(|next| next != key) {
                return None;
            }
        }
        let singer = key.1.strip_suffix(&format!(" - {title}"))?.to_owned();
        Some((
            singer,
            self.value.as_ref().map_or(0.0, |(_, duration)| *duration),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scan_finds_markers_anywhere_including_after_quotes() {
        let raw = br#""""duration":x "\"duration":"232000","filename":"A - B","type":"song","hash":"8c4c4839a9aa418f528ebb7a8ce42afe"}"#;
        assert_eq!(scan(raw, "A - B"), Some(("A".into(), 232.0)));
        assert!(scan(b"", "A - B").is_none());
    }
}
