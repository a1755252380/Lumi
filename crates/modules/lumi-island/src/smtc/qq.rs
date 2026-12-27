//! QQ 音乐经典版与网易云音乐未提供有效时间轴时，仅在本机读取播放器时间栏与原生桌面歌词。
//! 网易云仅在已有原生进度读取/逐字歌词缺失时作为兜底启用；使用独立限并发线程，位图不写盘、不发送。
use super::{WinRtApartment, await_winrt};
use crate::music::{Lane, NowPlaying, player_process};
use std::{
    sync::{Mutex, atomic::AtomicBool, mpsc},
    time::{Duration, Instant},
};
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        UI::WindowsAndMessaging::*,
    },
    core::HSTRING,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlayerKind {
    Qq,
    Netease,
}

impl PlayerKind {
    fn from_source(source: &str) -> Option<Self> {
        if crate::music::is_qqmusic(source) {
            Some(Self::Qq)
        } else if source.eq_ignore_ascii_case("cloudmusic.exe") {
            Some(Self::Netease)
        } else {
            None
        }
    }
}

struct Frame {
    w: usize,
    pixels: Vec<u32>,
}

fn windows_for(kind: PlayerKind, title: &str) -> (Option<HWND>, Option<HWND>) {
    struct Found<'a> {
        kind: PlayerKind,
        title: &'a str,
        main: Option<HWND>,
        lyric: Option<HWND>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, arg: LPARAM) -> BOOL {
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                return BOOL(1);
            }
            let mut buf = [0; 512];
            let n = GetClassNameW(hwnd, &mut buf);
            let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
            let found = &mut *(arg.0 as *mut Found<'_>);
            match found.kind {
                PlayerKind::Qq => {
                    if class != "TXGuiFoundation" {
                        return BOOL(1);
                    }
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if !player_process::image_is(pid, "QQMusic.exe") {
                        return BOOL(1);
                    }
                    let n = GetWindowTextW(hwnd, &mut buf);
                    let text = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
                    if text == "桌面歌词" {
                        found.lyric = Some(hwnd);
                    } else if !found.title.is_empty() && text.contains(found.title) {
                        found.main = Some(hwnd);
                    }
                }
                PlayerKind::Netease => {
                    if class != "DesktopLyrics" && class != "OrpheusBrowserHost" {
                        return BOOL(1);
                    }
                    let mut pid = 0;
                    GetWindowThreadProcessId(hwnd, Some(&mut pid));
                    if !player_process::image_is(pid, "cloudmusic.exe") {
                        return BOOL(1);
                    }
                    if class == "DesktopLyrics" {
                        found.lyric = Some(hwnd);
                    } else if class == "OrpheusBrowserHost" {
                        found.main = Some(hwnd);
                    }
                }
            }
        }
        BOOL(1)
    }
    let mut found = Found {
        kind,
        title,
        main: None,
        lyric: None,
    };
    unsafe {
        let _ = EnumWindows(Some(visit), LPARAM(&mut found as *mut _ as isize));
    }
    (found.main, found.lyric)
}

fn frame(hwnd: HWND, kind: PlayerKind, timer: bool) -> Option<Frame> {
    // 限定主窗底部计时条，桌面歌词使用独立窗口的客户区。禁止读取屏幕 DC。
    unsafe {
        let mut rect = RECT::default();
        GetWindowRect(hwnd, &mut rect).ok()?;
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if !(200..=8192).contains(&width)
            || height < 82
            || height > 4096
            || width * height > 12_000_000
            || (!timer && height > 600)
        {
            return None;
        }
        let (h, w, x) = match (kind, timer) {
            (PlayerKind::Qq, true) => {
                let h = height.min(82);
                let w = width.min(900);
                let x = ((width - w) / 2 + 80).min(width - w);
                (h, w, x)
            }
            (PlayerKind::Netease, true) => {
                let h = height.min(96);
                let w = width.min(1920);
                (h, w, 0)
            }
            (_, false) => (height, width, 0),
        };
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut ptr = std::ptr::null_mut();
        let result = (|| {
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut ptr, None, 0).ok()?;
            let old = SelectObject(dc, bmp);
            let _ = IntersectClipRect(dc, x, height - h, x + w, height);
            let ok = PrintWindow(hwnd, dc, PRINT_WINDOW_FLAGS(2)).as_bool();
            let _ = GdiFlush();
            let data = if ok && !ptr.is_null() {
                let rows = std::slice::from_raw_parts(
                    (ptr as *const u32).add(((height - h) * width) as usize),
                    (width * h) as usize,
                );
                Some(Frame {
                    w: w as usize,
                    pixels: rows
                        .chunks_exact(width as usize)
                        .flat_map(|row| row[x as usize..(x + w) as usize].iter().copied())
                        .collect(),
                })
            } else {
                None
            };
            SelectObject(dc, old);
            let _ = DeleteObject(bmp);
            data
        })();
        let _ = DeleteDC(dc);
        result
    }
}

fn recognize(engine: &OcrEngine, gray: &[u8], width: usize) -> Option<String> {
    let writer = DataWriter::new().ok()?;
    writer.WriteBytes(gray).ok()?;
    let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
        &writer.DetachBuffer().ok()?,
        BitmapPixelFormat::Gray8,
        width as i32,
        (gray.len() / width) as i32,
    )
    .ok()?;
    let result = await_winrt(engine.RecognizeAsync(&bitmap).ok()?, &AtomicBool::new(false)).ok()?;
    Some(result.Text().ok()?.to_string())
}

fn times(text: &str) -> Option<(u32, u32)> {
    let text = text.replace([' ', '\t'], "").replace('：', ":");
    static TIME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = TIME.get_or_init(|| regex::Regex::new(r"([0-9]{2}):([0-5][0-9])").unwrap());
    let mut values = re
        .captures_iter(&text)
        .map(|m| m[1].parse::<u32>().unwrap() * 60 + m[2].parse::<u32>().unwrap());
    let (t, d) = (values.next()?, values.next()?);
    (d > 0 && t <= d && values.next().is_none()).then_some((t, d))
}

fn timer(engine: &OcrEngine, f: &Frame) -> Option<(u32, u32)> {
    // 识别播放条和两端时间，跳过曲名、列表和其他数字。
    let w = f.w;
    let h = f.pixels.len().checked_div(w)?;
    if h < 67 || w < 190 {
        return None;
    }
    let mut best = (0, 0, 0);
    for y in h - 67..h - 14 {
        let mut start = 0;
        for x in 0..w {
            let center = f.pixels[y * w + x] & 0xffffff;
            let below = f.pixels[(y + 7) * w + x] & 0xffffff;
            if center == below || (center >> 16).abs_diff(below >> 16) < 20 {
                if start > 48 && x - start > 90 && x + 48 < w && x - start >= best.2 {
                    best = (start, y, x - start);
                }
                start = x + 1;
            }
        }
    }
    let (left, y, length) = best;
    if length == 0 || y < 11 || y + 10 >= h || left < 48 || left + length + 48 > w {
        return None;
    }
    let y = y - 1;
    let mut gray = vec![255; 600 * 120];
    for (index, start) in [left - 48, left + length].into_iter().enumerate() {
        let bg = (f.pixels[y * w + left - 3] >> 16) & 255;
        for j in 0..20 {
            for x in 0..48 {
                let r = (f.pixels[(y + j - 10) * w + start + x] >> 16) & 255;
                if r.abs_diff(bg) < 60 {
                    continue;
                }
                for k in 0..5 {
                    let i = (j * 5 + k + 10) * 600 + index * 280 + 40 + x * 5;
                    gray[i..i + 5].fill(0);
                }
            }
        }
    }
    let text = recognize(engine, &gray, 600)?;
    #[cfg(test)]
    eprintln!("bar={best:?}, clock OCR {text:?}");
    times(&text)
}

fn netease_timer(engine: &OcrEngine, f: &Frame) -> Option<(u32, u32)> {
    // 网易云底部播放条同时兼容深/浅色主题，统一转换为白底黑字并 2x 放大后识别。
    let w = f.w;
    let h = f.pixels.len().checked_div(w)?;
    if h < 24 || w < 120 || f.pixels.len() != w * h {
        return None;
    }
    let mut sum = 0u64;
    for p in &f.pixels {
        let r = (p >> 16) & 255;
        let g = (p >> 8) & 255;
        let b = p & 255;
        sum += u64::from((r * 77 + g * 150 + b * 29) >> 8);
    }
    let dark = (sum / f.pixels.len() as u64) < 128;
    let gw = w * 2;
    let gh = h * 2;
    let mut gray = vec![255u8; gw * gh];
    for y in 0..h {
        let row = &f.pixels[y * w..(y + 1) * w];
        for (x, p) in row.iter().enumerate() {
            let r = (p >> 16) & 255;
            let g = (p >> 8) & 255;
            let b = p & 255;
            let luma = ((r * 77 + g * 150 + b * 29) >> 8) as u8;
            let v = if dark { 255u8.saturating_sub(luma) } else { luma };
            // 轻度拉伸对比度，降低半透明抗锯齿噪点。
            let stretched = if v < 90 {
                0
            } else if v > 180 {
                255
            } else {
                (((v - 90) as u16) * 255 / 90) as u8
            };
            let i0 = (y * 2) * gw + x * 2;
            let i1 = i0 + gw;
            gray[i0] = stretched;
            gray[i0 + 1] = stretched;
            gray[i1] = stretched;
            gray[i1 + 1] = stretched;
        }
    }
    let text = recognize(engine, &gray, gw)?;
    times(&text)
}

#[inline]
fn is_netease_fg(p: u32) -> bool {
    let a = (p >> 24) & 255;
    let r = (p >> 16) & 255;
    let g = (p >> 8) & 255;
    let b = p & 255;
    a > 40 || r.max(g).max(b) > 90
}

#[inline]
fn color_dist(p: u32, rgb: [i32; 3]) -> i32 {
    let r = ((p >> 16) & 255) as i32;
    let g = ((p >> 8) & 255) as i32;
    let b = (p & 255) as i32;
    (r - rgb[0]).abs() + (g - rgb[1]).abs() + (b - rgb[2]).abs()
}

/// 检测双色从左到右单向扫过的歌词行，兼容网易云任意自定义桌面歌词配色。
fn detect_dual_color_sweep(band: &[u32], width: usize) -> Option<(usize, usize, f32)> {
    if width == 0 || band.is_empty() {
        return None;
    }
    let (mut left, mut right) = (width, 0usize);
    for (i, &p) in band.iter().enumerate() {
        if !is_netease_fg(p) {
            continue;
        }
        let x = i % width;
        left = left.min(x);
        right = right.max(x);
    }
    if right <= left || right - left <= 30 {
        return None;
    }
    let span = right - left + 1;
    let edge_w = (span * 15 / 100).max(4);
    let left_end = left + edge_w;
    let right_start = right.saturating_sub(edge_w);
    let (mut ls, mut lc) = ([0i64; 3], 0i64);
    let (mut rs, mut rc) = ([0i64; 3], 0i64);
    for (i, &p) in band.iter().enumerate() {
        if !is_netease_fg(p) {
            continue;
        }
        let x = i % width;
        let rgb = [
            ((p >> 16) & 255) as i64,
            ((p >> 8) & 255) as i64,
            (p & 255) as i64,
        ];
        if x < left_end {
            ls[0] += rgb[0];
            ls[1] += rgb[1];
            ls[2] += rgb[2];
            lc += 1;
        } else if x >= right_start {
            rs[0] += rgb[0];
            rs[1] += rgb[1];
            rs[2] += rgb[2];
            rc += 1;
        }
    }
    if lc == 0 || rc == 0 {
        return None;
    }
    let lcol = [(ls[0] / lc) as i32, (ls[1] / lc) as i32, (ls[2] / lc) as i32];
    let rcol = [(rs[0] / rc) as i32, (rs[1] / rc) as i32, (rs[2] / rc) as i32];
    let diff = (lcol[0] - rcol[0]).abs() + (lcol[1] - rcol[1]).abs() + (lcol[2] - rcol[2]).abs();
    if diff < 90 {
        return None;
    }
    let (mut edge, mut dim_min) = (0usize, width);
    for (i, &p) in band.iter().enumerate() {
        if !is_netease_fg(p) {
            continue;
        }
        let x = i % width;
        if color_dist(p, lcol) <= color_dist(p, rcol) {
            edge = edge.max(x + 1);
        } else {
            dim_min = dim_min.min(x);
        }
    }
    if edge > left && dim_min + 4 >= edge && dim_min < right {
        let fraction = (edge - left) as f32 / span as f32;
        Some((left, right, fraction.clamp(0.0, 1.0)))
    } else {
        None
    }
}

struct Highlight {
    text: String,
    fraction: f32,
    at: Instant,
}

#[derive(Default)]
struct LineReader {
    mask: Vec<u8>,
    text: String,
}

impl LineReader {
    fn read(&mut self, kind: PlayerKind, engine: &OcrEngine, frame: &Frame) -> Option<Highlight> {
        match kind {
            PlayerKind::Qq => self.read_qq(engine, frame),
            PlayerKind::Netease => self.read_netease(engine, frame),
        }
    }

    // 经典蓝色桌面歌词分两行交替。只接受同一行从左到右单向变色的字形。
    fn read_qq(&mut self, engine: &OcrEngine, frame: &Frame) -> Option<Highlight> {
        let width = frame.w;
        let mut begin = 0;
        for (y, row) in frame.pixels.chunks_exact(width).enumerate() {
            if row.iter().any(|p| p & 255 > 100) {
                continue;
            }
            if y - begin >= 12 && y - begin <= 130 {
                let band = &frame.pixels[begin * width..y * width];
                let (mut left, mut right, mut edge, mut dim) = (width, 0, 0, width);
                for (i, p) in band.iter().enumerate() {
                    let b = p & 255;
                    let r = (p >> 16) & 255;
                    if b < 110 {
                        continue;
                    }
                    let x = i % width;
                    left = left.min(x);
                    right = right.max(x);
                    if r * 4 < b {
                        edge = edge.max(x + 1);
                    } else {
                        dim = dim.min(x);
                    }
                }
                if edge > left && dim >= edge && dim < right && right - left > 30 {
                    let w = right - left + 25;
                    let mut mask = vec![255; w * (y - begin + 24)];
                    for (j, line) in band.chunks_exact(width).enumerate() {
                        for (i, p) in line[left..=right].iter().enumerate() {
                            if p & 255 >= 95 {
                                mask[(j + 12) * w + 12 + i] = 0;
                            }
                        }
                    }
                    if mask != self.mask {
                        self.text = recognize(engine, &mask, w)?;
                        self.mask = mask;
                    }
                    if self.text.trim().is_empty() {
                        return None;
                    }
                    return Some(Highlight {
                        text: self.text.clone(),
                        fraction: (edge - left) as f32 / (right - left + 1) as f32,
                        at: Instant::now(),
                    });
                }
            }
            begin = y + 1;
        }
        None
    }

    fn read_netease(&mut self, engine: &OcrEngine, frame: &Frame) -> Option<Highlight> {
        let width = frame.w;
        let mut begin = 0;
        for (y, row) in frame.pixels.chunks_exact(width).enumerate() {
            if row.iter().any(|&p| is_netease_fg(p)) {
                continue;
            }
            if y - begin >= 12 && y - begin <= 150 {
                let band = &frame.pixels[begin * width..y * width];
                if let Some((left, right, fraction)) = detect_dual_color_sweep(band, width) {
                    let w = right - left + 25;
                    let mut mask = vec![255; w * (y - begin + 24)];
                    for (j, line) in band.chunks_exact(width).enumerate() {
                        for (i, &p) in line[left..=right].iter().enumerate() {
                            if is_netease_fg(p) {
                                mask[(j + 12) * w + 12 + i] = 0;
                            }
                        }
                    }
                    if mask != self.mask {
                        self.text = recognize(engine, &mask, w)?;
                        self.mask = mask;
                    }
                    if self.text.trim().is_empty() {
                        return None;
                    }
                    return Some(Highlight {
                        text: self.text.clone(),
                        fraction,
                        at: Instant::now(),
                    });
                }
            }
            begin = y + 1;
        }
        None
    }
}

#[derive(Default)]
struct Follow {
    requested: Option<(PlayerKind, Instant)>,
    latest: Option<(PlayerKind, String, String, Highlight)>,
}

static FOLLOW: Mutex<Follow> = Mutex::new(Follow {
    requested: None,
    latest: None,
});
static WORKER: Lane = Lane::new("qq-clock", 1);

/// 桌面歌词和组件仅在当前行缺少时间片时订阅。过期读数、其他歌曲或其他播放器均不可复用。
pub fn native_highlight(source: &str, title: &str, artist: &str) -> Option<(String, f32)> {
    let kind = PlayerKind::from_source(source)?;
    let mut state = FOLLOW.try_lock().ok()?;
    state.requested = Some((kind, Instant::now()));
    let (latest_kind, song, singer, line) = state.latest.as_ref()?;
    (*latest_kind == kind
        && song == title
        && singer == artist
        && line.at.elapsed() < Duration::from_millis(450))
    .then(|| (line.text.clone(), line.fraction))
}

/// QQ 音乐兼容入口。
pub fn qq_highlight(title: &str, artist: &str) -> Option<(String, f32)> {
    native_highlight("QQMusic.exe", title, artist)
}

struct Sample {
    position: u32,
    duration: u32,
    at: Instant,
    seen: Instant,
    pending: Option<(u32, Instant)>,
}

impl Sample {
    fn observe(&mut self, position: u32, duration: u32, now: Instant) {
        // 界面只显示整秒。连续读到相同数字保留原锚点，大跨度跳变需连续两帧确认以过滤 OCR 误读。
        self.seen = now;
        if self.duration != duration {
            self.position = position;
            self.duration = duration;
            self.at = now;
            self.pending = None;
        } else if position == self.position {
            self.pending = None;
        } else if position.abs_diff(self.position) <= 3 {
            self.position = position;
            self.at = now;
            self.pending = None;
        } else if let Some((cand, cand_at)) = self.pending
            && position.abs_diff(cand) <= 2
        {
            self.position = position;
            self.at = if position == cand { cand_at } else { now };
            self.pending = None;
        } else {
            self.pending = Some((position, now));
        }
    }
}

struct Request {
    kind: PlayerKind,
    title: String,
    artist: String,
    timer: bool,
    playing: bool,
}

#[derive(Default)]
pub(super) struct Reader {
    tx: Option<mpsc::SyncSender<Request>>,
    latest: std::sync::Arc<Mutex<Option<(PlayerKind, String, String, Sample)>>>,
}

impl Reader {
    pub(super) fn update(&mut self, np: &mut NowPlaying) {
        let Some(kind) = PlayerKind::from_source(&np.source) else {
            self.tx = None;
            return;
        };
        let timer = np.duration <= 0.0 || np.sampled_at.is_none();
        if !timer && !requested_for(kind) {
            self.tx = None;
            return;
        }
        if self.tx.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let latest = self.latest.clone();
            if WORKER.spawn(move || worker(rx, latest)).is_none() {
                return;
            }
            self.tx = Some(tx);
        }
        let request = Request {
            kind,
            title: np.title.clone(),
            artist: np.artist.clone(),
            timer,
            playing: np.playing,
        };
        if let Some(tx) = &self.tx
            && matches!(tx.try_send(request), Err(mpsc::TrySendError::Disconnected(_)))
        {
            self.tx = None;
        }
        if timer
            && let Ok(snapshot) = self.latest.lock()
            && let Some((k, title, artist, s)) = &*snapshot
            && *k == kind
            && *title == np.title
            && *artist == np.artist
            && s.seen.elapsed() < Duration::from_secs(2)
            && (!np.playing || s.at.elapsed() < Duration::from_secs(3))
        {
            np.position = f64::from(s.position);
            np.duration = f64::from(s.duration);
            np.sampled_at = Some(s.at);
        }
    }
}

fn requested_for(kind: PlayerKind) -> bool {
    FOLLOW.lock().is_ok_and(|s| {
        s.requested
            .is_some_and(|(k, t)| k == kind && t.elapsed() < Duration::from_secs(2))
    })
}

fn engine(lang: &str) -> Option<OcrEngine> {
    OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(lang)).ok()?).ok()
}

fn worker(
    rx: mpsc::Receiver<Request>,
    latest: std::sync::Arc<Mutex<Option<(PlayerKind, String, String, Sample)>>>,
) {
    let Ok(_apt) = WinRtApartment::initialize() else {
        return;
    };
    let en = engine("en-US").or_else(|| OcrEngine::TryCreateFromUserProfileLanguages().ok());
    let zh = engine("zh-Hans-CN");
    let mut reader = LineReader::default();
    let Ok(mut req) = rx.recv() else { return };
    let mut next_clock = Instant::now();
    let mut expires = Instant::now() + Duration::from_secs(2);
    loop {
        let now = Instant::now();
        if now > expires {
            break;
        }
        let need_line = requested_for(req.kind);
        let (main, native) = windows_for(req.kind, &req.title);
        if req.timer && now >= next_clock {
            next_clock = now + Duration::from_millis(if req.playing { 300 } else { 900 });
            if let (Some(hwnd), Some(engine)) = (main, &en)
                && let Some(f) = frame(hwnd, req.kind, true)
                && let Some((position, duration)) = match req.kind {
                    PlayerKind::Qq => timer(engine, &f),
                    PlayerKind::Netease => netease_timer(engine, &f),
                }
                && let Ok(mut out) = latest.lock()
            {
                if let Some((k, title, artist, last)) = out.as_mut()
                    && *k == req.kind
                    && *title == req.title
                    && *artist == req.artist
                {
                    last.observe(position, duration, now);
                } else {
                    *out = Some((
                        req.kind,
                        req.title.clone(),
                        req.artist.clone(),
                        Sample {
                            position,
                            duration,
                            at: now,
                            seen: now,
                            pending: None,
                        },
                    ));
                }
            }
        }
        if need_line
            && let (Some(hwnd), Some(ocr)) = (native, zh.as_ref().or(en.as_ref()))
            && let Some(f) = frame(hwnd, req.kind, false)
            && let Some(line) = reader.read(req.kind, ocr, &f)
            && let Ok(mut state) = FOLLOW.lock()
        {
            state.latest = Some((req.kind, req.title.clone(), req.artist.clone(), line));
        }
        let delay = if need_line && native.is_some() && req.playing {
            60
        } else {
            300
        };
        match rx.recv_timeout(Duration::from_millis(delay)) {
            Ok(new) => {
                expires = Instant::now() + Duration::from_secs(2);
                if new.kind != req.kind
                    || new.title != req.title
                    || new.artist != req.artist
                    || new.playing != req.playing
                {
                    if new.kind != req.kind || new.title != req.title || new.artist != req.artist {
                        reader.mask.clear();
                        reader.text.clear();
                    }
                    next_clock = Instant::now();
                    if let Ok(mut out) = latest.lock() {
                        *out = None;
                    }
                    if let Ok(mut state) = FOLLOW.lock() {
                        state.latest = None;
                    }
                }
                req = new;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    if let Ok(mut state) = FOLLOW.lock() {
        state.latest = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "需本机启动 QQ 音乐并显示播放窗口"]
    fn live_clock() {
        let _apt = WinRtApartment::initialize().unwrap();
        let en = OcrEngine::TryCreateFromLanguage(
            &Language::CreateLanguage(&HSTRING::from("en-US")).unwrap(),
        )
        .unwrap();
        let (main, native) = windows_for(PlayerKind::Qq, " - ");
        let f = frame(main.unwrap(), PlayerKind::Qq, true).unwrap();
        let result = timer(&en, &f);
        eprintln!("timer={result:?}, native={}", native.is_some());
        assert!(result.is_some());
        let zh = OcrEngine::TryCreateFromLanguage(
            &Language::CreateLanguage(&HSTRING::from("zh-Hans-CN")).unwrap(),
        )
        .unwrap();
        let line = LineReader::default()
            .read(
                PlayerKind::Qq,
                &zh,
                &frame(native.unwrap(), PlayerKind::Qq, false).unwrap(),
            )
            .unwrap();
        eprintln!(
            "lyric characters={} edge={}",
            line.text.chars().filter(|c| c.is_alphanumeric()).count(),
            line.fraction
        );
    }

    #[test]
    fn times_parses_valid_pairs_and_rejects_noise() {
        assert_eq!(times("01:18 04:05"), Some((78, 245)));
        assert_eq!(times("01:18 / 04:05"), Some((78, 245)));
        assert_eq!(times("01：18 04：05"), Some((78, 245)));
        assert_eq!(times("00:00 03:30"), Some((0, 210)));
        assert_eq!(times("04:05 03:30"), None);
        assert_eq!(times("00:00 00:00"), None);
        assert_eq!(times("01:18"), None);
        assert_eq!(times("01:18 02:00 04:05"), None);
    }

    #[test]
    fn detect_dual_color_sweep_tracks_red_white_progress_and_rejects_flat_line() {
        let width = 120usize;
        let height = 20usize;
        let mut band = vec![0u32; width * height];
        let red = 0xFF_EC_41_41;
        let white = 0xFF_FF_FF_FF;
        // 模拟网易云红/白双色桌面歌词：x=[10..60) 为已唱红色，[60..110) 为未唱白色。
        for y in 4..16 {
            for x in 10..60 {
                band[y * width + x] = red;
            }
            for x in 60..110 {
                band[y * width + x] = white;
            }
        }
        let (left, right, frac) = detect_dual_color_sweep(&band, width).unwrap();
        assert_eq!((left, right), (10, 109));
        assert!((frac - 0.5).abs() < 0.02);

        // 纯白单色未高亮行应被拒绝。
        let mut flat = vec![0u32; width * height];
        for y in 4..16 {
            for x in 10..110 {
                flat[y * width + x] = white;
            }
        }
        assert!(detect_dual_color_sweep(&flat, width).is_none());
    }

    #[test]
    fn sample_observe_keeps_anchor_on_same_second_and_snaps_on_seek() {
        let t0 = Instant::now();
        let mut s = Sample {
            position: 78,
            duration: 245,
            at: t0,
            seen: t0,
            pending: None,
        };
        let t1 = t0 + Duration::from_millis(350);
        s.observe(78, 245, t1);
        assert_eq!(s.at, t0);
        assert_eq!(s.seen, t1);
        // 正常推进 +1s 立即更新
        let t2 = t1 + Duration::from_millis(700);
        s.observe(79, 245, t2);
        assert_eq!(s.position, 79);
        assert_eq!(s.at, t2);
        // 单帧 OCR 误读为 00:00 被拦截，不跳回开头
        let t3 = t2 + Duration::from_millis(300);
        s.observe(0, 245, t3);
        assert_eq!(s.position, 79);
        let t4 = t3 + Duration::from_millis(300);
        s.observe(80, 245, t4);
        assert_eq!(s.position, 80);
        assert_eq!(s.pending, None);
        // 真实拖动跳转经连续两帧确认后定位
        let t5 = t4 + Duration::from_millis(300);
        s.observe(150, 245, t5);
        assert_eq!(s.position, 80);
        let t6 = t5 + Duration::from_millis(300);
        s.observe(151, 245, t6);
        assert_eq!(s.position, 151);
        assert_eq!(s.at, t6);
        assert_eq!(s.pending, None);
    }
}
