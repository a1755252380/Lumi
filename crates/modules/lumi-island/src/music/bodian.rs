//! 波点 1.1.7：只读已验证播放引擎的属性缓存与本机歌曲数据库。
use std::{
    ffi::{CString, c_char, c_void},
    io::Read,
    path::PathBuf,
    time::{Duration, Instant},
};

use super::{CoverArt, MediaKind, NowPlaying};

type Handle = *mut c_void;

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
    fn K32EnumProcessModules(
        handle: Handle,
        modules: *mut usize,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn K32GetModuleBaseNameW(handle: Handle, module: usize, name: *mut u16, size: u32) -> u32;
}

struct Process(Handle);
impl Drop for Process {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

impl Process {
    fn open(pid: u32) -> Option<Self> {
        if !super::player_process::image_is(pid, "bodian_pc.exe") {
            return None;
        }
        let handle = unsafe { OpenProcess(0x410, 0, pid) };
        (!handle.is_null()).then_some(Self(handle))
    }

    fn read<const N: usize>(&self, address: usize) -> Option<[u8; N]> {
        let mut bytes = [0; N];
        let mut count = 0;
        (unsafe {
            ReadProcessMemory(
                self.0,
                address,
                bytes.as_mut_ptr().cast(),
                N,
                &mut count,
            )
        } != 0
            && count == N)
            .then_some(bytes)
    }

    fn pointer(&self, address: usize) -> Option<usize> {
        Some(u64::from_le_bytes(self.read(address)?) as usize)
    }

    fn string(&self, address: usize) -> Option<String> {
        let mut bytes = Vec::new();
        for offset in (0..4096).step_by(16) {
            let chunk = self.read::<16>(address.checked_add(offset)?)?;
            if let Some(end) = chunk.iter().position(|b| *b == 0) {
                bytes.extend_from_slice(&chunk[..end]);
                return String::from_utf8(bytes).ok();
            }
            bytes.extend_from_slice(&chunk);
        }
        None
    }

    fn stamp(&self, base: usize) -> Option<u32> {
        let pe = self
            .read::<4>(base + 60)
            .map(u32::from_le_bytes)
            .filter(|offset| *offset < 4096)?;
        self.read::<4>(base + pe as usize + 8).map(u32::from_le_bytes)
    }

    fn module(&self, base: usize, stamp: u32, size: u32) -> bool {
        let Some(pe) = self
            .read::<4>(base + 60)
            .map(u32::from_le_bytes)
            .filter(|offset| *offset < 4096)
        else {
            return false;
        };
        self.read::<4>(base + pe as usize + 8).map(u32::from_le_bytes) == Some(stamp)
            && self
                .read::<4>(base + pe as usize + 80)
                .map(u32::from_le_bytes)
                == Some(size)
    }

    fn node(&self, address: usize, depth: u8) -> Option<serde_json::Value> {
        if depth > 5 {
            return None;
        }
        let data = self.read::<16>(address)?;
        let pointer = u64::from_le_bytes(data[..8].try_into().ok()?) as usize;
        match u32::from_le_bytes(data[8..12].try_into().ok()?) {
            1 => Some(self.string(pointer)?.into()),
            3 => Some((pointer != 0).into()),
            4 => Some((pointer as u64).into()),
            8 => {
                let count = u32::from_le_bytes(self.read(pointer)?) as usize;
                if count > 64 {
                    return None;
                }
                let values = self.pointer(pointer + 8)?;
                let keys = self.pointer(pointer + 16)?;
                let mut map = serde_json::Map::new();
                for i in 0..count {
                    let key = self.string(self.pointer(keys + i * 8)?)?;
                    if matches!(key.as_str(), "title" | "current" | "playing" | "id") {
                        map.insert(key, self.node(values + i * 16, depth + 1)?);
                    }
                }
                Some(map.into())
            }
            _ => None,
        }
    }

    fn current_track(&self, address: usize, cursor: &mut usize) -> Option<serde_json::Value> {
        let node = self.read::<16>(address)?;
        if u32::from_le_bytes(node[8..12].try_into().ok()?) != 7 {
            return None;
        }
        let list = u64::from_le_bytes(node[..8].try_into().ok()?) as usize;
        let count = usize::try_from(i32::from_le_bytes(self.read(list)?)).ok()?;
        if count == 0 {
            return None;
        }
        let entries = self.pointer(list.checked_add(8)?)?;
        *cursor %= count;
        for _ in 0..count.min(128) {
            let entry = self.node(entries.checked_add(*cursor * 16)?, 0)?;
            if entry["current"].as_bool() == Some(true) {
                return Some(entry);
            }
            *cursor = (*cursor + 1) % count;
        }
        None
    }
}

#[derive(Clone, Copy)]
struct Target {
    pid: u32,
    events: usize,
    mpv: usize,
    main: usize,
    keys: usize,
}

impl Target {
    fn verified(&self, process: &Process) -> bool {
        process.module(self.events, 0x69fea10a, 0xe000)
            && process.module(self.mpv, 0x650fea09, 0x2108000)
    }

    fn discover() -> Option<Self> {
        for pid in super::player_process::pids_named("bodian_pc.exe") {
            let Some(process) = Process::open(pid) else {
                continue;
            };
            let mut modules = [0usize; 1024];
            let mut needed = 0;
            if unsafe {
                K32EnumProcessModules(
                    process.0,
                    modules.as_mut_ptr(),
                    std::mem::size_of_val(&modules) as u32,
                    &mut needed,
                )
            } == 0
            {
                continue;
            }
            let mut target = Self {
                pid,
                events: 0,
                mpv: 0,
                main: modules[0],
                keys: 0,
            };
            for base in modules.into_iter().take((needed as usize / 8).min(1024)) {
                let mut text = [0u16; 260];
                let n =
                    unsafe { K32GetModuleBaseNameW(process.0, base, text.as_mut_ptr(), 260) } as usize;
                match String::from_utf16_lossy(&text[..n]).as_str() {
                    "media_kit_native_event_loop.dll" => target.events = base,
                    "libmpv-2.dll" => target.mpv = base,
                    "hotkey_manager_windows_plugin.dll" => target.keys = base,
                    _ => {}
                }
            }
            if target.events != 0 && target.mpv != 0 && target.verified(&process) {
                super::music_compat::set(
                    "bodian_pc.exe",
                    super::music_compat::Item::Reader,
                    super::music_compat::Support::Ok,
                );
                return Some(target);
            }
            if target.events != 0 && target.mpv != 0 {
                super::music_compat::set(
                    "bodian_pc.exe",
                    super::music_compat::Item::Reader,
                    super::music_compat::Support::Unavailable(
                        "播放组件版本不在适配表里（已适配波点 1.1.7）".into(),
                    ),
                );
                if process
                    .stamp(target.events)
                    .is_some_and(|stamp| stamp < 0x69fea10a)
                {
                    super::music_compat::outdated("bodian_pc.exe");
                }
            }
        }
        None
    }
}

fn snapshot(values: &serde_json::Value) -> Option<(String, u64, f64, f64, bool)> {
    let position = values["time-pos"].as_f64()?;
    let duration = values["duration"].as_f64()?;
    if !position.is_finite()
        || !duration.is_finite()
        || !(0.0..86400.0).contains(&position)
        || !(0.0..86400.0).contains(&duration)
        || duration <= 0.0
        || position > duration + 0.5
    {
        return None;
    }
    let current = &values["playlist"];
    if current["current"].as_bool() != Some(true) {
        return None;
    }
    let title = current["title"].as_str().unwrap_or_default().trim();
    if title.len() > 4096 {
        return None;
    }
    let playing = !values["pause"].as_bool()?
        && !values["core-idle"].as_bool()?
        && !values["idle-active"].as_bool()?;
    Some((
        title.into(),
        current["id"].as_u64()?,
        position.min(duration),
        duration,
        playing,
    ))
}

fn playback(
    process: &Process,
    target: Target,
    cursor: &mut usize,
) -> Option<(String, u64, f64, f64, bool)> {
    let head = process.pointer(target.events + 0xa1d8)?;
    let mut node = process.pointer(head)?;
    for _ in 0..8 {
        if node == head {
            return None;
        }
        let client = process.pointer(node + 16)?;
        if process.string(client)? == "main" {
            let properties = process.pointer(client + 0x148)?;
            let count = u32::from_le_bytes(process.read(client + 0x150)?) as usize;
            if count > 64 {
                return None;
            }
            let mut values = serde_json::Map::new();
            let mut playlist = None;
            for i in 0..count {
                let property = process.pointer(properties + i * 8)?;
                let name = process.string(process.pointer(property + 8)?)?;
                if !matches!(
                    name.as_str(),
                    "time-pos" | "duration" | "pause" | "core-idle" | "idle-active" | "playlist"
                ) {
                    continue;
                }
                let bytes = process.read::<104>(property)?;
                if bytes[80] != 1 {
                    return None;
                }
                let format = u32::from_le_bytes(bytes[40..44].try_into().ok()?);
                let value = match (name.as_str(), format) {
                    ("playlist", 6) => {
                        playlist = Some((property, process.pointer(property + 88)?));
                        process.current_track(property + 88, cursor)?
                    }
                    ("time-pos" | "duration", 5) => {
                        serde_json::Value::from(f64::from_le_bytes(bytes[88..96].try_into().ok()?))
                    }
                    ("pause" | "core-idle" | "idle-active", 3) => {
                        serde_json::Value::from(u32::from_le_bytes(bytes[88..92].try_into().ok()?) != 0)
                    }
                    _ => return None,
                };
                values.insert(name, value);
            }
            let (property, pointer) = playlist?;
            if process.pointer(property + 88)? != pointer {
                return None;
            }
            return snapshot(&values.into());
        }
        node = process.pointer(node)?;
    }
    None
}

#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        name: *const c_char,
        db: *mut *mut c_void,
        flags: i32,
        vfs: *const c_char,
    ) -> i32;
    fn sqlite3_close(db: *mut c_void) -> i32;
    fn sqlite3_busy_timeout(db: *mut c_void, milliseconds: i32) -> i32;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        len: i32,
        statement: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> i32;
    fn sqlite3_step(statement: *mut c_void) -> i32;
    fn sqlite3_column_text(statement: *mut c_void, column: i32) -> *const u8;
    fn sqlite3_column_bytes(statement: *mut c_void, column: i32) -> i32;
    fn sqlite3_finalize(statement: *mut c_void) -> i32;
}

struct Database(*mut c_void);
impl Drop for Database {
    fn drop(&mut self) {
        unsafe {
            sqlite3_close(self.0);
        }
    }
}
struct Statement(*mut c_void);
impl Drop for Statement {
    fn drop(&mut self) {
        unsafe {
            sqlite3_finalize(self.0);
        }
    }
}

fn data_root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("cn.wenyu.bodian/bodian_pc"))
}

fn metadata(value: &serde_json::Value, title: &str, duration: f64) -> Option<(NowPlaying, String)> {
    if value["name"].as_str()? != title || !same_length(duration, value["duration"].as_f64()?) {
        return None;
    }
    let artist = value["artist"].as_str()?;
    let album = value["album"].as_str().unwrap_or_default();
    if artist.is_empty() || artist.len() > 4096 || album.len() > 4096 {
        return None;
    }
    let song_id = value["id"].as_u64().filter(|id| *id > 0)?;
    let cover = value["albumPic120"]
        .as_str()
        .or_else(|| value["albumPic"].as_str())
        .and_then(cover_url)
        .unwrap_or_default();
    Some((
        NowPlaying {
            source: "bodian_pc.exe".into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            song_id: Some(song_id),
            playback_type: MediaKind::Music,
            ..Default::default()
        },
        cover,
    ))
}

fn log_metadata(title: Option<&str>, duration: f64) -> Option<(NowPlaying, String)> {
    use std::io::{Seek, SeekFrom};
    const TAIL: u64 = 1024 * 1024;
    let mut file = std::fs::File::open(data_root()?.join("bdlog/log_0.log")).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size.saturating_sub(TAIL))).ok()?;
    let mut bytes = Vec::new();
    file.take(TAIL).read_to_end(&mut bytes).ok()?;
    parse_log_metadata(&String::from_utf8_lossy(&bytes), title, duration)
}

fn parse_log_metadata(
    log: &str,
    title: Option<&str>,
    duration: f64,
) -> Option<(NowPlaying, String)> {
    static LINE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let line = LINE.get_or_init(|| {
        regex::Regex::new(r"歌曲的完整参数信息:\{id: (\d+), name: (.*?), albumId: -?\d+, album: (.*?), albumPic: [^,]*, albumPic120: ([^,]*), artist: (.*?), artistId: .*?duration: (\d+)").unwrap()
    });
    let entries = line
        .captures_iter(log)
        .filter(|c| title.is_none_or(|title| &c[2] == title));
    let entries: Vec<_> = if title.is_some() {
        entries.collect()
    } else {
        entries.last().into_iter().collect()
    };
    entries
        .into_iter()
        .filter_map(|c| {
            let (id, name, album, cover, artist, length) = (
                c[1].parse::<u64>().ok()?,
                &c[2],
                &c[3],
                &c[4],
                &c[5],
                c[6].parse::<f64>().ok()?,
            );
            if name.trim().is_empty()
                || name.len() > 4096
                || !same_length(duration, length)
                || id == 0
                || artist.is_empty()
                || artist.len() > 4096
                || album.len() > 4096
            {
                return None;
            }
            Some((
                NowPlaying {
                    source: "bodian_pc.exe".into(),
                    title: name.trim().into(),
                    artist: artist.into(),
                    album: album.into(),
                    song_id: Some(id),
                    playback_type: MediaKind::Music,
                    ..Default::default()
                },
                cover_url(cover).unwrap_or_default(),
            ))
        })
        .last()
}

fn track_code(title: &str) -> bool {
    static CODE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    CODE.get_or_init(|| {
        regex::Regex::new(r"^[A-Za-z]{1,8}_[A-Za-z0-9]+(?:_[A-Za-z0-9]+)*$").unwrap()
    })
    .is_match(title)
        && title.chars().any(|c| c.is_ascii_digit())
}

fn same_length(engine: f64, full: f64) -> bool {
    (engine - full).abs() <= 2.0 || (engine > 0.0 && engine <= 60.0 && engine + 1.0 < full)
}

fn pending(title: &str) -> (NowPlaying, String) {
    (
        NowPlaying {
            source: "bodian_pc.exe".into(),
            title: title.into(),
            playback_type: MediaKind::Music,
            ..Default::default()
        },
        String::new(),
    )
}

fn read_metadata(title: &str, duration: f64) -> Option<(NowPlaying, String)> {
    let path = CString::new(data_root()?.join("database/songDB.db").to_str()?).ok()?;
    unsafe {
        let mut db = std::ptr::null_mut();
        let result = sqlite3_open_v2(path.as_ptr(), &mut db, 1, std::ptr::null());
        if db.is_null() {
            return None;
        }
        let db = Database(db);
        if result != 0 {
            return None;
        }
        sqlite3_busy_timeout(db.0, 50);
        let mut statement = std::ptr::null_mut();
        if sqlite3_prepare_v2(
            db.0,
            c"SELECT json FROM hist_song ORDER BY time DESC LIMIT 32".as_ptr(),
            -1,
            &mut statement,
            std::ptr::null_mut(),
        ) != 0
        {
            return None;
        }
        let statement = Statement(statement);
        while sqlite3_step(statement.0) == 100 {
            let length = sqlite3_column_bytes(statement.0, 0);
            if !(1..=65536).contains(&length) {
                continue;
            }
            let data = sqlite3_column_text(statement.0, 0);
            if data.is_null() {
                continue;
            }
            let Ok(value) = serde_json::from_slice(std::slice::from_raw_parts(data, length as usize))
            else {
                continue;
            };
            if let Some(track) = metadata(&value, title, duration) {
                return Some(track);
            }
        }
    }
    None
}

fn cover_url(value: &str) -> Option<String> {
    if value.len() > 4096 {
        return None;
    }
    let mut url = url::Url::parse(value).ok()?;
    let host = url.host_str()?;
    if !matches!(url.scheme(), "http" | "https") || !host.ends_with(".kuwo.cn") {
        return None;
    }
    url.set_scheme("https").ok()?;
    Some(url.into())
}

fn fetch_cover(url: &str) -> Option<CoverArt> {
    let url = cover_url(url)?;
    let bytes = super::http::get_bytes(&url, &[], Duration::from_secs(5), 2 * 1024 * 1024, false)
        .ok()?;
    super::decode_artwork_bytes(&bytes)
}

#[derive(Default)]
pub struct Reader {
    target: Option<Target>,
    discovered: Option<Instant>,
    key: Option<(String, u64)>,
    metadata: Option<(NowPlaying, String)>,
    playlist_cursor: usize,
    lookup: Option<Instant>,
    cover: super::netease_playback::CoverCache,
}

impl Reader {
    pub fn poll(&mut self) -> Option<NowPlaying> {
        if self.target.is_none() && discovery_due(self.discovered, window_hint) {
            self.discovered = Some(Instant::now());
            self.target = Target::discover();
        }
        let target = self.target?;
        let process = Process::open(target.pid).filter(|process| target.verified(process));
        let Some(process) = process else {
            self.target = None;
            self.key = None;
            self.metadata = None;
            return None;
        };
        let (title, id, position, duration, playing) =
            playback(&process, target, &mut self.playlist_cursor)?;
        let sampled_at = Instant::now();
        if title.is_empty() {
            let key = (String::new(), id);
            if self.key.as_ref() != Some(&key)
                || (self.metadata.is_none()
                    && self
                        .lookup
                        .is_none_or(|at| at.elapsed() >= Duration::from_secs(1)))
            {
                self.key = Some(key);
                self.lookup = Some(Instant::now());
                self.metadata = log_metadata(None, duration);
            }
            let (mut media, url) = self.metadata.clone()?;
            media.position = position;
            media.duration = duration;
            media.playing = playing;
            media.sampled_at = Some(sampled_at);
            if let Some((art, accent)) = self.cover.get_with(&url, fetch_cover) {
                media.artwork = Some(art);
                media.accent_rgb = accent;
            }
            return Some(media);
        }
        let key = (title.clone(), id);
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            self.metadata = None;
            self.lookup = None;
        }
        if self.metadata.is_none()
            && self
                .lookup
                .is_none_or(|at| at.elapsed() >= Duration::from_secs(1))
        {
            self.lookup = Some(Instant::now());
            self.metadata = read_metadata(&title, duration)
                .or_else(|| log_metadata(Some(&title), duration))
                .or_else(|| track_code(&title).then(|| log_metadata(None, duration)).flatten());
        }
        let (mut media, url) = self.metadata.clone().unwrap_or_else(|| pending(&title));
        media.position = position;
        media.duration = duration;
        media.playing = playing;
        media.sampled_at = Some(sampled_at);
        if let Some((art, accent)) = self.cover.get_with(&url, fetch_cover) {
            media.artwork = Some(art);
            media.accent_rgb = accent;
        }
        Some(media)
    }
}

pub fn control(command: super::Transport) -> bool {
    use windows::{
        Win32::{
            Foundation::{LPARAM, WPARAM},
            UI::WindowsAndMessaging::{
                FindWindowW, GetWindowThreadProcessId, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT,
                SendMessageTimeoutW, WM_HOTKEY,
            },
        },
        core::w,
    };
    let id = match command {
        super::Transport::Toggle => 1,
        super::Transport::Next => 3,
        super::Transport::Prev => 4,
        _ => return false,
    };
    (|| -> Option<()> {
        let target = Target::discover()?;
        let process = Process::open(target.pid)?;
        if !process.module(target.main, 0x69fea107, 0x57000)
            || !process.module(target.keys, 0x69fea0d4, 0x1e000)
        {
            return None;
        }
        let manager = process.pointer(target.keys + 0x19510)?;
        let registrars = process.pointer(manager)?;
        let registrar = process.pointer(process.pointer(registrars)? + 40)?;
        let plugins = process.pointer(registrar + 0x20)?;
        let plugin = process.pointer(process.pointer(plugins)? + 32)?;
        if u32::from_le_bytes(process.read(plugin + 0x60)?) != 4
            || process.pointer(plugin + 0x30)? != 4
        {
            return None;
        }
        let head = process.pointer(plugin + 0x28)?;
        let mut node = process.pointer(head)?;
        let mut ids = 0u32;
        for _ in 0..4 {
            if node == head {
                return None;
            }
            let registered = u32::from_le_bytes(process.read(node + 48)?);
            if !(1..=4).contains(&registered) {
                return None;
            }
            ids |= 1 << registered;
            node = process.pointer(node)?;
        }
        if ids != 0x1e || node != head {
            return None;
        }
        unsafe {
            let window = FindWindowW(w!("BODIAN_FLUTTER_WIN32_WINDOW"), None).ok()?;
            let mut pid = 0;
            GetWindowThreadProcessId(window, Some(&mut pid));
            if pid != target.pid {
                return None;
            }
            (SendMessageTimeoutW(
                window,
                WM_HOTKEY,
                WPARAM(id),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                500,
                None,
            )
            .0 != 0)
                .then_some(())
        }
    })()
    .is_some()
}

fn decode_lyrics(bytes: &[u8]) -> Option<crate::lyrics::Lyrics> {
    if bytes.len() > 1024 * 1024 {
        return None;
    }
    let raw = std::str::from_utf8(bytes).ok()?;
    let key = b"BD1BYDH79nXZ";
    let decoded = String::from_utf16(
        &raw.encode_utf16()
            .enumerate()
            .map(|(i, c)| c ^ key[i % key.len()] as u16)
            .collect::<Vec<_>>(),
    )
    .ok()?;
    if !decoded.starts_with("[kuwo:") {
        return None;
    }
    static WORD: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let clean = WORD
        .get_or_init(|| regex::Regex::new(r"<\d+,-?\d+>").unwrap())
        .replace_all(&decoded, "");
    let mut lyrics = crate::lyrics::parse_lrc_without_file_offset(&clean);
    let offset = decoded
        .lines()
        .find_map(|line| {
            line.strip_prefix("[offset:")?
                .strip_suffix(']')?
                .parse::<f32>()
                .ok()
        })
        .unwrap_or(0.0);
    if !offset.is_finite() || offset.abs() > 86_400_000.0 {
        return None;
    }
    for line in &mut lyrics.lines {
        line.t = (line.t + offset / 1000.0).max(0.0);
    }
    lyrics.synced.then_some(lyrics)
}

pub fn read_lyrics(id: u64) -> Option<crate::lyrics::Lyrics> {
    if id == 0 {
        return None;
    }
    let file = std::fs::File::open(data_root()?.join("cache/lyric").join(format!("{id}.lrc"))).ok()?;
    if file.metadata().ok()?.len() > 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(1024 * 1024 + 1).read_to_end(&mut bytes).ok()?;
    decode_lyrics(&bytes)
}

const DISCOVER_HINTED: Duration = Duration::from_secs(3);
const DISCOVER_FALLBACK: Duration = Duration::from_secs(30);

fn discovery_due(last: Option<Instant>, hint: impl FnOnce() -> bool) -> bool {
    let since = last.map(|at| at.elapsed());
    since.is_none_or(|since| since >= DISCOVER_FALLBACK)
        || (since.is_some_and(|since| since >= DISCOVER_HINTED) && hint())
}

fn window_hint() -> bool {
    use windows::{
        Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId},
        },
        core::{PCWSTR, w},
    };
    for class in [
        w!("BODIAN_FLUTTER_WIN32_WINDOW"),
        w!("FLUTTER_RUNNER_WIN32_WINDOW"),
    ] {
        let mut after = HWND::default();
        for _ in 0..16 {
            let Ok(window) = (unsafe { FindWindowExW(HWND::default(), after, class, PCWSTR::null()) })
            else {
                break;
            };
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(window, Some(&mut pid));
            }
            if super::player_process::image_is(pid, "bodian_pc.exe") {
                return true;
            }
            after = window;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_lyrics_decode_word_tags_and_preserve_text_and_offset() {
        let raw = "[kuwo:115]\r\n[offset:200]\r\n[00:01.500]<100,-50>我<200,50>怀念的 [合唱]\r\n[00:03.000]第二句";
        let key = b"BD1BYDH79nXZ";
        let encoded = String::from_utf16(
            &raw.encode_utf16()
                .enumerate()
                .map(|(i, c)| c ^ key[i % key.len()] as u16)
                .collect::<Vec<_>>(),
        )
        .unwrap();
        let lyrics = decode_lyrics(encoded.as_bytes()).unwrap();
        assert_eq!(lyrics.lines[0].text, "我怀念的 [合唱]");
        assert!((lyrics.lines[0].t - 1.7).abs() < 0.001);
        assert_eq!(lyrics.lines.len(), 2);
    }
}
