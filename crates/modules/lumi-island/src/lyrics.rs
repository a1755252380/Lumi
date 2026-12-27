//! 歌词：按播放器与歌曲信息匹配本地原生缓存（酷狗 KRC / 汽水 LMDB / 波点 / 酷我）及
//! 在线来源（QQ 音乐 / 网易云 / LRCLIB），同步歌词成功后写入本地缓存。
use std::{
    collections::VecDeque,
    fmt::Write,
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

pub use lumi_core::lyrics::{LyricFormat, LyricsLine, SharedLyrics, TimedSpan};

use crate::music::{
    bodian, http, kugou_cache, kuwo, qqmusic_cache, soda_cache,
};

const MAX_TEXT: usize = 1024 * 1024;
const MAX_LINES: usize = 5000;
const MAX_LINE_TEXT: usize = 8192;
const NEGATIVE_TTL: Duration = Duration::from_secs(7 * 24 * 3600);
const MIN_FULL_DURATION_SECS: f64 = 60.0;
const TRACE_LIMIT: usize = 24;

#[derive(Debug, PartialEq, Eq, Clone)]
pub struct TrackKey {
    pub title: String,
    pub artist: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LyricQuery {
    pub track: TrackKey,
    pub source_app: String,
    pub duration_secs: f64,
    pub song_id: Option<u64>,
    pub manual: bool,
}

impl LyricQuery {
    pub fn from_track(track: TrackKey) -> Self {
        Self {
            track,
            source_app: String::new(),
            duration_secs: 0.0,
            song_id: None,
            manual: false,
        }
    }

    pub fn identity_key(&self) -> (String, String, String, Option<u64>) {
        (
            self.source_app.clone(),
            self.track.title.clone(),
            self.track.artist.clone(),
            self.song_id,
        )
    }
}

#[derive(Debug, PartialEq)]
pub struct LyricTimeline {
    timed: Vec<(f32, Arc<str>)>,
    plain: Vec<String>,
    rich_lines: Vec<LyricsLine>,
    format: LyricFormat,
}

impl LyricTimeline {
    pub fn parse(text: &str) -> Option<Self> {
        const MAX_LYRIC_BYTES: usize = 128 * 1024;
        const MAX_LYRIC_LINES: usize = 4096;
        if text.len() > MAX_LYRIC_BYTES {
            return None;
        }
        if timing::is_xml(text) {
            return Self::from_lyrics(&timing::parse_xml(text)?);
        }
        if text.contains('<') || text.contains('(') {
            let parsed = lyrics_from_text(text);
            if parsed.format == LyricFormat::WordSynced {
                return Self::from_lyrics(&parsed);
            }
        }
        let mut timed = Vec::new();
        let mut plain = Vec::new();
        let mut stamps = Vec::new();
        for line in text.trim_start_matches('\u{feff}').lines() {
            let mut rest = line.trim();
            if rest.is_empty() {
                continue;
            }
            stamps.clear();
            while let Some((tag, tail)) = rest.strip_prefix('[').and_then(|s| s.split_once(']')) {
                if let Some(stamp) = timestamp(tag) {
                    stamps.push(stamp);
                    rest = tail.trim_start();
                } else if stamps.is_empty()
                    && tag.split_once(':').is_some_and(|(name, _)| {
                        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphabetic())
                    })
                {
                    rest = "";
                    break;
                } else {
                    break;
                }
            }
            if rest.is_empty() {
                continue;
            }
            if timed.len() + plain.len() + stamps.len().max(1) > MAX_LYRIC_LINES {
                return None;
            }
            if stamps.is_empty() {
                plain.push(rest.to_owned());
            } else {
                let text: Arc<str> = Arc::from(rest);
                timed.extend(stamps.iter().map(|&time| (time, Arc::clone(&text))));
            }
        }
        timed.sort_by(|left, right| left.0.total_cmp(&right.0));
        if !timed.is_empty() {
            plain = Vec::new();
        }
        if timed.is_empty() && plain.is_empty() {
            return None;
        }
        let (rich_lines, format) = if !timed.is_empty() {
            (
                timed
                    .iter()
                    .map(|(t, text)| LyricsLine {
                        t: *t,
                        text: text.as_ref().to_owned(),
                        spans: Vec::new(),
                        translation: None,
                        bg_vocal: None,
                        bg_spans: Vec::new(),
                        is_duet: false,
                        is_interlude: false,
                    })
                    .collect(),
                LyricFormat::LineSynced,
            )
        } else {
            (
                plain
                    .iter()
                    .map(|text| LyricsLine {
                        t: 0.0,
                        text: text.clone(),
                        spans: Vec::new(),
                        translation: None,
                        bg_vocal: None,
                        bg_spans: Vec::new(),
                        is_duet: false,
                        is_interlude: false,
                    })
                    .collect(),
                LyricFormat::Plain,
            )
        };
        Some(Self {
            timed,
            plain,
            rich_lines,
            format,
        })
    }

    pub fn from_lyrics(lyrics: &Lyrics) -> Option<Self> {
        if lyrics.lines.is_empty() {
            return None;
        }
        if lyrics.synced {
            let mut rich_lines: Vec<LyricsLine> = lyrics
                .lines
                .iter()
                .filter(|line| line.is_interlude || !line.text.trim().is_empty())
                .cloned()
                .collect();
            timing::normalize(&mut rich_lines);
            rich_lines.sort_by(|a, b| a.t.total_cmp(&b.t));
            let mut timed: Vec<(f32, Arc<str>)> = rich_lines
                .iter()
                .filter(|line| !line.is_interlude && !line.text.trim().is_empty())
                .map(|line| (line.t, Arc::from(line.text.trim())))
                .collect();
            timed.sort_by(|a, b| a.0.total_cmp(&b.0));
            let format = if rich_lines.iter().any(|l| !l.spans.is_empty()) {
                LyricFormat::WordSynced
            } else {
                LyricFormat::LineSynced
            };
            (!timed.is_empty()).then_some(Self {
                timed,
                plain: Vec::new(),
                rich_lines,
                format,
            })
        } else {
            let plain: Vec<String> = lyrics
                .lines
                .iter()
                .map(|line| line.text.trim().to_owned())
                .filter(|text| !text.is_empty())
                .collect();
            let rich_lines: Vec<LyricsLine> = plain
                .iter()
                .map(|text| LyricsLine {
                    t: 0.0,
                    text: text.clone(),
                    spans: Vec::new(),
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                })
                .collect();
            (!plain.is_empty()).then_some(Self {
                timed: Vec::new(),
                plain,
                rich_lines,
                format: LyricFormat::Plain,
            })
        }
    }

    /// 导出给桌面歌词栏/桌面小组件共享的富歌词快照。
    pub fn to_shared(&self, title: &str, artist: &str) -> Arc<SharedLyrics> {
        Arc::new(SharedLyrics {
            title: title.to_owned(),
            artist: artist.to_owned(),
            lines: self.rich_lines.clone(),
            format: self.format,
        })
    }

    pub fn is_synced(&self) -> bool {
        !self.timed.is_empty()
    }

    pub fn last_timestamp(&self) -> Option<f32> {
        self.timed.last().map(|(time, _)| *time)
    }

    pub fn lines_at(&self, position_secs: f32) -> (Option<&str>, Option<&str>, Option<&str>) {
        if !self.is_synced() {
            return (
                None,
                self.plain.first().map(String::as_str),
                self.plain.get(1).map(String::as_str),
            );
        }
        let next = self
            .timed
            .partition_point(|(time, _)| *time <= position_secs);
        let text = |index| {
            self.timed
                .get(index)
                .map(|(_, line): &(_, Arc<str>)| line.as_ref())
        };
        if next == 0 {
            return (None, text(0), text(1));
        }
        (
            next.checked_sub(2).and_then(text),
            next.checked_sub(1).and_then(text),
            text(next),
        )
    }

    /// 返回当前歌词行及其前后各 `radius` 行（供标准 3 行 / 大 5 行 / 特大 7 行渐隐歌词流使用）。
    pub fn lines_window_at(&self, position_secs: f32, radius: usize) -> Vec<(i32, &str)> {
        let mut out = Vec::with_capacity(radius * 2 + 1);
        if !self.is_synced() {
            for (i, line) in self.plain.iter().take(radius + 1).enumerate() {
                out.push((i as i32, line.as_str()));
            }
            return out;
        }
        if self.timed.is_empty() {
            return out;
        }
        let next = self
            .timed
            .partition_point(|(time, _)| *time <= position_secs);
        let cur = next.saturating_sub(1);
        let r = radius as isize;
        for delta in -r..=r {
            let idx = cur as isize + delta;
            if idx >= 0
                && let Some((_, line)) = self.timed.get(idx as usize)
            {
                out.push((delta as i32, line.as_ref()));
            }
        }
        out
    }

    pub fn next_boundary(&self, position_secs: f32) -> Option<f32> {
        let next = self
            .timed
            .partition_point(|(time, _)| *time <= position_secs);
        self.timed.get(next).map(|(time, _)| *time)
    }
}

fn timestamp(tag: &str) -> Option<f32> {
    let (minutes, seconds) = tag.split_once(':')?;
    let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
    if whole.len() != 2
        || fraction.len() > 3
        || !minutes
            .bytes()
            .chain(whole.bytes())
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let minutes = minutes.parse::<u32>().ok()?;
    let seconds = whole.parse::<u8>().ok()?;
    let fraction_secs = if fraction.is_empty() {
        0.0
    } else {
        fraction.parse::<u16>().ok()? as f32 / 10_u16.pow(fraction.len() as u32) as f32
    };
    (seconds < 60).then_some(minutes as f32 * 60.0 + f32::from(seconds) + fraction_secs)
}

#[derive(Clone, Debug, Default)]
pub struct Lyrics {
    pub lines: Vec<LyricsLine>,
    pub synced: bool,
    pub format: LyricFormat,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    Unavailable(String),
    NotFound,
    InvalidResponse(String),
    IncompleteMetadata,
}

thread_local! {
    static TRACE: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    static SKIP_NEGATIVE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn trace(step: impl FnOnce() -> String) {
    TRACE.with(|trace| {
        let mut trace = trace.borrow_mut();
        if trace.len() < TRACE_LIMIT {
            trace.push(step());
        }
    });
}

fn take_trace() -> Vec<String> {
    TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

fn outcome(result: &Result<Lyrics, FetchError>) -> String {
    match result {
        Ok(lyrics) if lyrics.synced => format!(
            "同步{}行，逐字{}行",
            lyrics.lines.len(),
            lyrics
                .lines
                .iter()
                .filter(|line| !line.spans.is_empty())
                .count()
        ),
        Ok(lyrics) => format!("文本{}行", lyrics.lines.len()),
        Err(error) => match error {
            FetchError::NotFound => "未找到".into(),
            FetchError::IncompleteMetadata => "信息不完整".into(),
            FetchError::Unavailable(_) => "网络失败".into(),
            FetchError::InvalidResponse(_) => "响应异常".into(),
        },
    }
}

struct SkipNegative(bool);
impl SkipNegative {
    fn set(on: bool) -> Self {
        Self(SKIP_NEGATIVE.with(|skip| skip.replace(on)))
    }
}
impl Drop for SkipNegative {
    fn drop(&mut self) {
        SKIP_NEGATIVE.with(|skip| skip.set(self.0));
    }
}

fn is_native_script(c: char) -> bool {
    matches!(
        c,
        '\u{AC00}'..='\u{D7A3}'
            | '\u{1100}'..='\u{11FF}'
            | '\u{3130}'..='\u{318F}'
            | '\u{3040}'..='\u{30FF}'
    )
}

pub(crate) fn romanized(track: &str, lyrics: &Lyrics) -> bool {
    if !track.chars().any(is_native_script) {
        return false;
    }
    let (mut native, mut latin) = (0usize, 0usize);
    for line in lyrics.lines.iter().filter(|line| !is_credit(&line.text)) {
        for c in line.text.chars() {
            if is_native_script(c) {
                native += 1;
            } else if c.is_ascii_alphabetic() {
                latin += 1;
            }
        }
    }
    latin >= 40 && native * 20 < native + latin
}

fn parse_time(tag: &str) -> Option<f32> {
    let mut parts = tag.split(':');
    let m: u32 = parts.next()?.trim().parse().ok()?;
    let rest = parts.next()?.trim();
    let seconds = match parts.next() {
        Some(fraction) => format!("{rest}.{fraction}"),
        None => rest.replace(',', "."),
    };
    if parts.next().is_some() {
        return None;
    }
    let s: f32 = seconds.parse().ok()?;
    if !s.is_finite() || !(0.0..60.0).contains(&s) {
        return None;
    }
    Some(m as f32 * 60.0 + s)
}

pub fn parse_lrc(raw: &str) -> Lyrics {
    let mut lyrics = parse_lrc_without_file_offset(raw);
    shift_lyrics(&mut lyrics, -lrc_file_offset_ms(raw.trim_start_matches('\u{feff}')));
    lyrics
}

/// 来源决定偏移方向，主唱和和声按同一毫秒位移校正。
pub(crate) fn shift_lyrics(lyrics: &mut Lyrics, delta: i32) {
    if delta == 0 || !lyrics.synced {
        return;
    }
    for line in &mut lyrics.lines {
        line.t = (line.t + delta as f32 / 1000.0).max(0.0);
        timing::shift(&mut line.spans, delta);
        timing::shift(&mut line.bg_spans, delta);
    }
}

mod timing;

fn lrc_file_offset_ms(raw: &str) -> i32 {
    raw.lines()
        .find_map(|line| {
            let tag = line.trim().strip_prefix('[')?.strip_suffix(']')?;
            let (key, value) = tag.split_once(':')?;
            if !key.eq_ignore_ascii_case("offset") {
                return None;
            }
            let ms = value.trim().parse::<i32>().ok()?;
            (ms.unsigned_abs() <= 60_000).then_some(ms)
        })
        .unwrap_or_default()
}

/// 增强 LRC 使用绝对起点。末字缺少结束标签时仅借用下一行起点。
fn enhanced_line(line: &mut LyricsLine, next: Option<f32>) {
    if !line.text.contains('<') {
        return;
    }
    static TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let tags =
        TAG.get_or_init(|| regex::Regex::new(r"<[0-9]+:[0-9]{1,2}(?:[.,:][0-9]+)?>").unwrap());
    let mut text = String::new();
    let mut spans = Vec::new();
    let mut cursor = 0;
    let mut start_ms = (line.t * 1000.0).round() as u32;
    for tag in tags.find_iter(&line.text) {
        let Some(time) = parse_time(&line.text[tag.start() + 1..tag.end() - 1]) else {
            return;
        };
        let end_ms = (time * 1000.0).round() as u32;
        if end_ms < start_ms || end_ms > 86_400_000 {
            return;
        }
        let from = text.len();
        text.push_str(&line.text[cursor..tag.start()]);
        if text.len() > from && end_ms > start_ms {
            spans.push(TimedSpan {
                from,
                to: text.len(),
                start_ms,
                end_ms,
            });
        }
        start_ms = end_ms;
        cursor = tag.end();
    }
    if cursor == 0 {
        return;
    }
    let from = text.len();
    text.push_str(&line.text[cursor..]);
    if text.len() > from {
        let end_ms = next
            .map(|t| (t * 1000.0).round() as u32)
            .filter(|end| *end > start_ms)
            .unwrap_or_else(|| start_ms.saturating_add(1000));
        spans.push(TimedSpan {
            from,
            to: text.len(),
            start_ms,
            end_ms,
        });
    }
    line.text = text;
    line.spans = spans;
}

pub(crate) fn parse_lrc_without_file_offset(raw: &str) -> Lyrics {
    if raw.len() > MAX_TEXT {
        return Lyrics::default();
    }
    let raw = raw.trim_start_matches('\u{feff}');
    let mut lines = Vec::new();
    let mut copied = 0usize;
    for line in raw.lines() {
        let mut times = Vec::new();
        let mut text = line;
        while text.starts_with('[') {
            let Some(end) = text.find(']') else { break };
            let tag = &text[1..end];
            if let Some(t) = parse_time(tag) {
                times.push(t);
            } else if !times.is_empty() {
                break;
            }
            text = &text[end + 1..];
        }
        let body = text.trim();
        copied = copied.saturating_add(body.len().saturating_mul(times.len()));
        if body.len() > MAX_LINE_TEXT
            || copied > 2 * MAX_TEXT
            || lines.len() + times.len() > MAX_LINES
        {
            return Lyrics::default();
        }
        if body.is_empty() && times.is_empty() {
            continue;
        }
        for t in times {
            lines.push(LyricsLine {
                t,
                text: body.to_string(),
                spans: Vec::new(),
                translation: None,
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: false,
            });
        }
    }
    lines.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    let mut next = None;
    for line in lines.iter_mut().rev() {
        enhanced_line(line, next);
        next = Some(line.t);
    }
    let synced = !lines.is_empty();
    let mut lyrics = Lyrics {
        lines,
        synced,
        format: if synced {
            LyricFormat::LineSynced
        } else {
            LyricFormat::Plain
        },
    };
    if synced {
        if lyrics.lines.iter().any(|line| !line.spans.is_empty()) {
            lyrics.format = LyricFormat::WordSynced;
        }
        enrich_lyrics(&mut lyrics);
    }
    lyrics
}

pub fn from_plain(raw: &str) -> Lyrics {
    if raw.len() > MAX_TEXT
        || raw.lines().count() > MAX_LINES
        || raw.lines().any(|line| line.len() > MAX_LINE_TEXT)
    {
        return Lyrics::default();
    }
    let lines: Vec<LyricsLine> = raw
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| LyricsLine {
            t: 0.0,
            text: l.trim().to_string(),
            spans: Vec::new(),
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
        })
        .collect();
    Lyrics {
        lines,
        synced: false,
        format: LyricFormat::Plain,
    }
}

/// 根据原始文本与逐字标签正则构建单行文本与 `TimedSpan`（自动裁剪首尾空白并修正 UTF-8 字节边界）。
fn build_word_spans(
    body: &str,
    word_tag: &regex::Regex,
    base_ms: u32,
    relative: bool,
) -> (String, Vec<TimedSpan>) {
    let mut text = String::with_capacity(body.len());
    let mut spans = Vec::new();
    let mut matches = word_tag.captures_iter(body).peekable();
    while let Some(cap) = matches.next() {
        let Some(tag_match) = cap.get(0) else {
            continue;
        };
        let seg_start = tag_match.end();
        let seg_end = matches
            .peek()
            .and_then(|next| next.get(0))
            .map_or(body.len(), |m| m.start());
        let segment = &body[seg_start..seg_end];
        let (Ok(raw_start), Ok(dur)) = (cap[1].parse::<u32>(), cap[2].parse::<u32>()) else {
            text.push_str(segment);
            continue;
        };
        let from = text.len();
        text.push_str(segment);
        let to = text.len();
        if to > from {
            let start_ms = if relative {
                base_ms.saturating_add(raw_start)
            } else {
                raw_start
            };
            let end_ms = start_ms.saturating_add(dur);
            spans.push(TimedSpan {
                from,
                to,
                start_ms,
                end_ms,
            });
        }
    }
    let trim_start = text.len() - text.trim_start().len();
    let trimmed = text.trim().to_owned();
    let trim_end = trim_start + trimmed.len();
    if trim_start > 0 || trim_end < text.len() {
        let mut adjusted = Vec::with_capacity(spans.len());
        for span in spans {
            let from = span.from.max(trim_start).min(trim_end);
            let to = span.to.max(trim_start).min(trim_end);
            if to > from {
                let rel_from = from - trim_start;
                let rel_to = to - trim_start;
                if trimmed.is_char_boundary(rel_from) && trimmed.is_char_boundary(rel_to) {
                    adjusted.push(TimedSpan {
                        from: rel_from,
                        to: rel_to,
                        start_ms: span.start_ms,
                        end_ms: span.end_ms,
                    });
                }
            }
        }
        return (trimmed, adjusted);
    }
    (trimmed, spans)
}

/// 对唱标记与同时间戳括号和声提取（保持主行文本可读）。
fn enrich_lyrics(lyrics: &mut Lyrics) {
    let mut out = Vec::with_capacity(lyrics.lines.len());
    for mut line in lyrics.lines.drain(..) {
        if line.is_interlude {
            out.push(line);
            continue;
        }
        let trimmed = line.text.trim();
        let is_bg = ((trimmed.starts_with('(') && trimmed.ends_with(')'))
            || (trimmed.starts_with('（') && trimmed.ends_with('）')))
            && trimmed.len() >= 3;
        if is_bg
            && let Some(prev) = out.last_mut()
            && !prev.is_interlude
            && (line.t - prev.t).abs() < 0.05
            && prev.bg_vocal.is_none()
        {
            let inner = trimmed
                .trim_start_matches(['(', '（'])
                .trim_end_matches([')', '）'])
                .trim();
            if !inner.is_empty() {
                let offset = inner.as_ptr() as usize - line.text.as_ptr() as usize;
                prev.bg_spans = line.spans.iter().filter_map(|span| {
                    let from = span.from.max(offset) - offset;
                    let to = span.to.saturating_sub(offset).min(inner.len());
                    (from < to).then(|| TimedSpan { from, to, ..span.clone() })
                }).collect();
                prev.bg_vocal = Some(inner.to_owned());
                continue;
            }
        }
        if let Some(rest) = trimmed
            .strip_prefix("[duet]")
            .or_else(|| trimmed.strip_prefix("v2:"))
            .or_else(|| trimmed.strip_prefix("V2:"))
        {
            let cleaned = rest.trim();
            if !cleaned.is_empty() {
                line.is_duet = true;
                // 清理对唱标记时同步移动 UTF-8 边界，保留原始发声时间。
                let removed = line.text.trim_end().len() - cleaned.len();
                line.spans.retain_mut(|span| {
                    span.from = span.from.saturating_sub(removed);
                    span.to = span.to.saturating_sub(removed).min(cleaned.len());
                    span.from < span.to && cleaned.get(span.from..span.to).is_some()
                });
                line.text = cleaned.to_owned();
            }
        } else if trimmed.starts_with("女:")
            || trimmed.starts_with("女：")
            || trimmed.starts_with("男:")
            || trimmed.starts_with("男：")
        {
            line.is_duet = true;
        }
        out.push(line);
    }
    lyrics.lines = out;
}

/// 将双语译文按时间戳对齐合并至主歌词（容差 `<= 0.35s`）。
pub(crate) fn merge_translations(lyrics: &mut Lyrics, trans: &Lyrics) {
    if !lyrics.synced || !trans.synced {
        return;
    }
    let candidates: Vec<&LyricsLine> = trans
        .lines
        .iter()
        .filter(|l| !l.is_interlude && !l.text.trim().is_empty() && !is_credit(&l.text))
        .collect();
    if candidates.is_empty() {
        return;
    }
    for line in &mut lyrics.lines {
        if line.is_interlude || line.text.trim().is_empty() || line.translation.is_some() {
            continue;
        }
        if let Some(best) = candidates
            .iter()
            .filter(|c| (c.t - line.t).abs() <= 0.35)
            .min_by(|a, b| (a.t - line.t).abs().total_cmp(&(b.t - line.t).abs()))
        {
            line.translation = Some(best.text.trim().to_owned());
        }
    }
}

pub(crate) fn parse_krc(raw: &str) -> Lyrics {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES / 2 {
        return Lyrics::default();
    }
    static LINE_TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static WORD_TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let line_tag = LINE_TAG.get_or_init(|| regex::Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let word_tag = WORD_TAG.get_or_init(|| regex::Regex::new(r"<(\d+),(\d+),\d+>").unwrap());
    let mut timed = Vec::new();
    let mut any_span = false;
    for line in raw.lines() {
        let Some(c) = line_tag.captures(line) else {
            continue;
        };
        let (Ok(start), Ok(length)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        let Some(end) = start.checked_add(length).filter(|end| *end <= 86_400_000) else {
            continue;
        };
        let body = &line[c.get(0).unwrap().end()..];
        let (trimmed, spans) = if word_tag.is_match(body) {
            build_word_spans(body, word_tag, start, true)
        } else {
            (body.trim().to_owned(), Vec::new())
        };
        if trimmed.len() > MAX_LINE_TEXT {
            return Lyrics::default();
        }
        any_span |= !spans.is_empty();
        timed.push((start, end, trimmed, spans));
    }
    if timed.is_empty() {
        return parse_lrc_without_file_offset(raw);
    }
    finish_timed(timed, any_span)
}

/// 解析网易云 YRC 逐字歌词（词时间戳已是距曲目开头的绝对毫秒数）。
pub(crate) fn parse_yrc(raw: &str) -> Lyrics {
    if raw.len() > MAX_TEXT || raw.lines().count() > MAX_LINES / 2 {
        return Lyrics::default();
    }
    static LINE_TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static WORD_TAG: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let line_tag = LINE_TAG.get_or_init(|| regex::Regex::new(r"^\[(\d+),(\d+)\]").unwrap());
    let word_tag = WORD_TAG.get_or_init(|| regex::Regex::new(r"\((\d+),(\d+),\d+\)").unwrap());
    let mut timed = Vec::new();
    let mut any_span = false;
    for line in raw.trim_start_matches('\u{feff}').lines() {
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() || trimmed_line.starts_with('{') {
            continue;
        }
        let Some(c) = line_tag.captures(trimmed_line) else {
            continue;
        };
        let (Ok(start), Ok(length)) = (c[1].parse::<u32>(), c[2].parse::<u32>()) else {
            continue;
        };
        let Some(end) = start.checked_add(length).filter(|end| *end <= 86_400_000) else {
            continue;
        };
        let body = &trimmed_line[c.get(0).unwrap().end()..];
        let (trimmed, spans) = if word_tag.is_match(body) {
            build_word_spans(body, word_tag, start, false)
        } else {
            (body.trim().to_owned(), Vec::new())
        };
        if trimmed.len() > MAX_LINE_TEXT {
            return Lyrics::default();
        }
        if trimmed.is_empty() {
            continue;
        }
        any_span |= !spans.is_empty();
        timed.push((start, end, trimmed, spans));
    }
    if timed.is_empty() {
        return Lyrics::default();
    }
    finish_timed(timed, any_span)
}

fn finish_timed(mut timed: Vec<(u32, u32, String, Vec<TimedSpan>)>, any_span: bool) -> Lyrics {
    // 词尾晚于行标签时保留完整拖音，避免在演唱过程中插入间奏行。
    for (_, end, _, spans) in &mut timed {
        if let Some(last) = spans.last().filter(|s| s.end_ms <= 86_400_000) {
            *end = (*end).max(last.end_ms);
        }
    }
    timed.sort_by_key(|(start, ..)| *start);
    let mut lines = Vec::with_capacity(timed.len());
    for (i, (start, end, text, spans)) in timed.iter().enumerate() {
        lines.push(LyricsLine {
            t: *start as f32 / 1000.0,
            text: text.clone(),
            spans: spans.clone(),
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
        });
        if let Some((next_start, ..)) = timed.get(i + 1)
            && next_start.saturating_sub(*end) > 3500
        {
            lines.push(LyricsLine {
                t: *end as f32 / 1000.0,
                text: String::new(),
                spans: Vec::new(),
                translation: None,
                bg_vocal: None,
                bg_spans: Vec::new(),
                is_duet: false,
                is_interlude: true,
            });
        }
    }
    let synced = lines.iter().any(|line| !line.text.is_empty());
    let mut lyrics = Lyrics {
        lines,
        synced,
        format: if synced && any_span {
            LyricFormat::WordSynced
        } else if synced {
            LyricFormat::LineSynced
        } else {
            LyricFormat::Plain
        },
    };
    if synced {
        enrich_lyrics(&mut lyrics);
    }
    lyrics
}

pub fn is_soda(source: &str) -> bool {
    source == "汽水音乐" || source.to_ascii_lowercase().contains("sodamusic")
}

pub(crate) fn normalized(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub(crate) fn artist_set(artist: &str) -> Vec<String> {
    let mut parts = artist
        .split(['/', '、', ',', '，', '&', ';', '；'])
        .map(normalized)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>();
    parts.sort();
    parts.dedup();
    parts
}

fn split_feature(text: &str) -> (&str, &str) {
    static FEATURE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let pattern = FEATURE.get_or_init(|| {
        regex::Regex::new(r"(?i)\b(?:feat(?:uring)?|ft)(?:\.\s*|\s+)([^()（）\[\]]+)[)）\]]?\s*$")
            .unwrap()
    });
    match pattern.captures(text) {
        Some(c) => (
            text[..c.get(0).unwrap().start()].trim_end_matches([' ', '(', '（', '[']),
            c.get(1).unwrap().as_str().trim(),
        ),
        None => (text.trim(), ""),
    }
}

fn clean_title(track: &str) -> String {
    static SUFFIX: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let suffix = SUFFIX.get_or_init(|| {
        regex::Regex::new(
            r"(?i)\s*[\(\[（【]\s*(?:official(?:\s+music)?\s+(?:video|audio)|lyrics?|lyric\s+video)\s*[\)\]）】]",
        )
        .unwrap()
    });
    suffix
        .replace_all(track, "")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(crate) fn song_identity(title: &str, artist: &str) -> (String, Vec<String>) {
    let cleaned = clean_title(title);
    let (title, guests) = split_feature(&cleaned);
    let (lead, featured) = split_feature(artist);
    let artists = if artist.trim().is_empty() {
        Vec::new()
    } else {
        artist_set(&format!("{lead}/{featured}/{guests}"))
    };
    (normalized(title), artists)
}

pub(crate) fn same_song(title: &str, artist: &str, other_title: &str, other_artist: &str) -> bool {
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    !a.0.is_empty() && a.0 == b.0 && (a.1.is_empty() || b.1.is_empty() || a.1 == b.1)
}

pub(crate) fn song_relation(
    title: &str,
    artist: &str,
    other_title: &str,
    other_artist: &str,
) -> Option<bool> {
    if same_song(title, artist, other_title, other_artist) {
        return Some(true);
    }
    let (a, b) = (
        song_identity(title, artist),
        song_identity(other_title, other_artist),
    );
    if a.0.is_empty() || a.0 != b.0 {
        return None;
    }
    let within = |x: &[String], y: &[String]| x.iter().all(|s| y.contains(s));
    (within(&a.1, &b.1) || within(&b.1, &a.1)).then_some(false)
}

fn search_terms(track: &str, artist: &str) -> (String, String) {
    (
        split_feature(&clean_title(track)).0.to_owned(),
        split_feature(artist).0.to_owned(),
    )
}

fn split_title_artist(title: &str) -> Option<(String, String)> {
    for separator in [" - ", " – ", " — "] {
        if title.matches(separator).count() != 1 {
            continue;
        }
        let (left, right) = title.split_once(separator)?;
        let (left, right) = (left.trim(), right.trim());
        if !left.is_empty() && !right.is_empty() {
            return Some((left.to_owned(), right.to_owned()));
        }
    }
    None
}

fn bare_title(title: &str) -> String {
    static LEADING: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static TRAILING: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let leading =
        LEADING.get_or_init(|| regex::Regex::new(r"^\s*(?:【[^】]*】|\[[^\]]*\])\s*").unwrap());
    let trailing = TRAILING.get_or_init(|| {
        regex::Regex::new(r"\s*(?:\([^()]*\)|（[^（）]*）|\[[^\]]*\]|【[^】]*】)\s*$").unwrap()
    });
    let mut text = title.trim().to_owned();
    loop {
        let next = trailing
            .replace(&leading.replace(&text, ""), "")
            .trim()
            .to_owned();
        if next == text || next.is_empty() {
            return text;
        }
        text = next;
    }
}

fn is_credit(text: &str) -> bool {
    static CREDIT: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    CREDIT
        .get_or_init(|| {
            regex::Regex::new(
                r"^\s*(?:作词|作曲|编曲|词|曲|演唱|原唱|制作人|监制|混音|母带|和声|吉他|贝斯|鼓|弦乐|录音|出品|发行|OP|SP|Lyrics?|Lyricist|Composer|Arranger|Producer)\s*[:：]",
            )
            .unwrap()
        })
        .is_match(text)
}

/// 明文 QRC 将绝对时间放在字后。转成前置时间标签，复用 YRC 行与间奏处理。
fn parse_tagged_text(raw: &str) -> Option<Lyrics> {
    if raw.len() > MAX_TEXT || !raw.contains("]") || !raw.contains('(') {
        return None;
    }
    static HEADER: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    static WORD: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let header = HEADER.get_or_init(|| regex::Regex::new(r"^\[[0-9]+,[0-9]+\]").unwrap());
    let word = WORD.get_or_init(|| regex::Regex::new(r"\(([0-9]+),([0-9]+)\)").unwrap());
    let mut converted = String::new();
    for line in raw.trim_start_matches('\u{feff}').lines().map(str::trim) {
        let Some(tag) = header.find(line) else {
            continue;
        };
        converted.push_str(tag.as_str());
        let body = &line[tag.end()..];
        let mut cursor = 0;
        for stamp in word.captures_iter(body) {
            let token = stamp.get(0)?;
            converted.push_str(&format!("({},{},0)", &stamp[1], &stamp[2]));
            converted.push_str(&body[cursor..token.start()]);
            cursor = token.end();
        }
        converted.push_str(&body[cursor..]);
        converted.push('\n');
    }
    let mut result = parse_yrc(&converted);
    shift_lyrics(&mut result, -lrc_file_offset_ms(raw));
    (result.format == LyricFormat::WordSynced).then_some(result)
}

pub(crate) fn lyrics_from_text(raw: &str) -> Lyrics {
    if timing::is_xml(raw) {
        return timing::parse_xml(raw).unwrap_or_default();
    }
    if let Some(lyrics) = parse_tagged_text(raw) {
        return lyrics;
    }
    let lyrics = parse_lrc(raw);
    let body_timed = lyrics
        .lines
        .iter()
        .any(|line| !line.text.trim().is_empty() && !is_credit(&line.text));
    if lyrics.synced && body_timed {
        return lyrics;
    }
    let text = raw
        .lines()
        .filter(|line| !line.trim_start().starts_with("{\"t\""))
        .map(|line| {
            let mut rest = line.trim_start();
            while rest.starts_with('[') {
                match rest.find(']') {
                    Some(end) if parse_time(&rest[1..end]).is_some() => rest = &rest[end + 1..],
                    _ => break,
                }
            }
            rest
        })
        .collect::<Vec<_>>()
        .join("\n");
    from_plain(&text)
}

// ---- 本地磁盘缓存 ----

fn cache_path(track: &str, artist: &str, duration: f64) -> PathBuf {
    let key = format!("{}|{}|{duration:.0}", normalized(track), normalized(artist));
    let hash = key
        .bytes()
        .fold(14695981039346656037u64, |h, b| {
            (h ^ b as u64).wrapping_mul(1099511628211)
        });
    lumi_core::config::AppConfig::data_dir()
        .join("lyrics")
        .join(format!("{hash:016x}.lrc"))
}

fn negative_path(path: &Path) -> PathBuf {
    path.with_extension("none")
}

fn read_negative(path: &Path) -> Option<Result<Lyrics, FetchError>> {
    if cfg!(test) {
        return None;
    }
    if SKIP_NEGATIVE.with(|skip| skip.get()) {
        trace(|| "手动重试:跳过无歌词记录".into());
        return None;
    }
    let path = negative_path(path);
    let file = std::fs::File::open(&path).ok()?;
    let meta = file.metadata().ok()?;
    if meta.len() > MAX_TEXT as u64
        || meta
            .modified()
            .ok()?
            .elapsed()
            .map_or(true, |age| age > NEGATIVE_TTL)
    {
        return None;
    }
    let mut raw = String::new();
    file.take(MAX_TEXT as u64).read_to_string(&mut raw).ok()?;
    let lyrics = from_plain(&raw);
    Some(if lyrics.lines.is_empty() {
        Err(FetchError::NotFound)
    } else {
        Ok(lyrics)
    })
}

fn write_negative(path: &Path, plain: Option<&Lyrics>) {
    if cfg!(test) {
        return;
    }
    let raw = plain
        .map(|lyrics| {
            lyrics
                .lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    let _ = lumi_core::config::AppConfig::atomic_write(&negative_path(path), raw.as_bytes());
}

fn rich_cache_path(path: &Path) -> PathBuf {
    path.with_extension("rich.json")
}

fn read_cache(path: &Path) -> Option<Lyrics> {
    if cfg!(test) {
        return None;
    }
    if let Some(lyrics) = timing::sidecar(path) {
        return Some(lyrics);
    }
    let rich_path = rich_cache_path(path);
    if let Ok(file) = std::fs::File::open(&rich_path)
        && let Ok(meta) = file.metadata()
        && meta.len() <= (4 * MAX_TEXT) as u64
    {
        let mut raw = String::new();
        if file
            .take((4 * MAX_TEXT + 1) as u64)
            .read_to_string(&mut raw)
            .is_ok()
            && let Ok(shared) = serde_json::from_str::<SharedLyrics>(&raw)
            && !shared.lines.is_empty()
        {
            let synced = shared.is_synced();
            let lyrics = Lyrics {
                lines: shared.lines,
                synced,
                format: shared.format,
            };
            if lyrics.synced && lyrics.lines.iter().any(|l| !l.text.is_empty()) {
                return Some(lyrics);
            }
        }
    }
    let file = std::fs::File::open(path).ok()?;
    if file.metadata().ok()?.len() > (MAX_TEXT * 2) as u64 {
        return None;
    }
    let mut raw = String::new();
    file.take((MAX_TEXT * 2 + 1) as u64)
        .read_to_string(&mut raw)
        .ok()?;
    let lyrics = lyrics_from_text(&raw);
    (lyrics.synced && lyrics.lines.iter().any(|l| !l.text.is_empty())).then_some(lyrics)
}

fn write_cache(path: &Path, lyrics: &Lyrics) {
    if cfg!(test) {
        return;
    }
    let raw = lyrics
        .lines
        .iter()
        .filter(|line| !line.is_interlude)
        .map(|line| {
            let ms = (f64::from(line.t) * 1000.0).round() as u64;
            format!(
                "[{:02}:{:02}.{:03}]{}\n",
                ms / 60_000,
                ms / 1000 % 60,
                ms % 1000,
                line.text
            )
        })
        .collect::<String>();
    let _ = lumi_core::config::AppConfig::atomic_write(path, raw.as_bytes());
    let shared = SharedLyrics {
        title: String::new(),
        artist: String::new(),
        lines: lyrics.lines.clone(),
        format: lyrics.format,
    };
    if shared.has_rich_metadata()
        && let Ok(json) = serde_json::to_vec(&shared)
    {
        let _ = lumi_core::config::AppConfig::atomic_write(&rich_cache_path(path), &json);
    }
}

// ---- 在线歌词来源：网易云 / QQ 音乐 / LRCLIB ----

fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

fn credit_match(
    played: &(String, Vec<String>),
    track: &str,
    candidate: &(String, Vec<String>),
    lead_only: bool,
) -> bool {
    if played.1.is_empty() || played.0 != candidate.0 {
        return false;
    }
    if !lead_only {
        return played.1 == candidate.1;
    }
    played.1.len() == 1
        && split_feature(&clean_title(track)).1.is_empty()
        && candidate.1.contains(&played.1[0])
}

fn is_snippet_lyrics(lyrics: &Lyrics) -> bool {
    if lyrics
        .lines
        .iter()
        .take(3)
        .filter(|l| l.t <= 2.0)
        .any(|l| {
            ["片段版", "高潮版", "铃声", "试听版"]
                .iter()
                .any(|tag| l.text.contains(tag))
        })
    {
        return true;
    }
    let body_lines: Vec<&LyricsLine> = lyrics
        .lines
        .iter()
        .filter(|l| !l.is_interlude && !l.text.trim().is_empty() && !is_credit(&l.text))
        .collect();
    lyrics.synced
        && body_lines.len() <= 8
        && body_lines.last().is_some_and(|l| l.t < 30.0)
}

fn netease_candidates(items: &[Value], track: &str, artist: &str, duration: f64) -> Vec<u64> {
    let title = normalized(track);
    let identity = song_identity(track, artist);
    let mut matches = Vec::new();
    for lead_only in [false, true] {
        if !matches.is_empty() {
            break;
        }
        for item in items {
            let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
                continue;
            };
            let name = item.get("name").and_then(|v| v.as_str()).unwrap_or_default();
            let exact = normalized(name) == title;
            let Some(artists) = item
                .get("artists")
                .or_else(|| item.get("ar"))
                .and_then(|v| v.as_array())
            else {
                continue;
            };
            let names = artists
                .iter()
                .filter_map(|a| a.get("name")?.as_str())
                .collect::<Vec<_>>()
                .join("、");
            if !credit_match(&identity, track, &song_identity(name, &names), lead_only) {
                continue;
            }
            let candidate_duration = item
                .get("duration")
                .or_else(|| item.get("dt"))
                .and_then(|v| v.as_f64())
                .unwrap_or_default()
                / 1000.0;
            let difference = if duration > 0.0 {
                (candidate_duration - duration).abs()
            } else {
                0.0
            };
            if duration > 0.0 && difference > (duration * 0.03).max(10.0) {
                continue;
            }
            let is_short = duration <= 0.0
                && candidate_duration > 0.0
                && candidate_duration < MIN_FULL_DURATION_SECS;
            matches.push((id, is_short, !exact, difference));
        }
    }
    if duration <= 0.0 && matches.iter().any(|m| !m.1) {
        matches.retain(|m| !m.1);
    }
    matches.sort_by(|a, b| {
        a.1.cmp(&b.1)
            .then(a.2.cmp(&b.2))
            .then(a.3.total_cmp(&b.3))
    });
    matches.into_iter().map(|(id, _, _, _)| id).take(3).collect()
}

fn request_json(url: &str, referer: &str, retry: bool) -> Result<Value, FetchError> {
    http::get_json(url, referer, Duration::from_secs(5), 2 * MAX_TEXT, retry).map_err(|err| {
        match err {
            http::HttpError::TooLarge => FetchError::InvalidResponse(err.to_string()),
            _ => FetchError::Unavailable(err.to_string()),
        }
    })
}

fn fetch_netease_song(base: &str, id: u64) -> Result<Lyrics, FetchError> {
    let result = request_json(
        &format!("{base}/api/song/lyric?id={id}&lv=-1&kv=-1&tv=-1&yv=-1"),
        base,
        false,
    )?;
    if result.get("code").and_then(|v| v.as_i64()) != Some(200) {
        return Err(FetchError::Unavailable("网易云取词未成功".into()));
    }
    if result.get("nolyric").and_then(|v| v.as_bool()) == Some(true)
        || result.get("uncollected").and_then(|v| v.as_bool()) == Some(true)
    {
        return Err(FetchError::NotFound);
    }
    let mut lyrics = result
        .pointer("/yrc/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(parse_yrc)
        .filter(|l| l.synced);
    if lyrics.is_none() {
        let raw = result
            .pointer("/lrc/lyric")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
            .ok_or(FetchError::NotFound)?;
        lyrics = Some(lyrics_from_text(raw));
    }
    let mut lyrics = lyrics.ok_or(FetchError::NotFound)?;
    if let Some(trans_raw) = result
        .pointer("/tlyric/lyric")
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
    {
        let trans = parse_lrc(trans_raw);
        merge_translations(&mut lyrics, &trans);
    }
    Ok(lyrics)
}

fn fetch_netease(base: &str, track: &str, artist: &str, duration: f64) -> Result<Lyrics, FetchError> {
    let (query_title, query_artist) = search_terms(track, artist);
    let mut candidates = Vec::new();
    for (i, query) in [format!("{query_title} {query_artist}"), query_title.clone()]
        .into_iter()
        .enumerate()
    {
        let url = format!(
            "{base}/api/search/get/web?s={}&type=1&limit=30",
            encode(&query)
        );
        let result = match request_json(&url, base, false) {
            Ok(result) => result,
            Err(error) if i == 0 => return Err(error),
            Err(_) => break,
        };
        if result.get("code").and_then(|v| v.as_i64()) != Some(200) {
            if i == 0 {
                return Err(FetchError::Unavailable("网易云搜索未成功".into()));
            }
            break;
        }
        let items = result
            .pointer("/result/songs")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        candidates = netease_candidates(&items, track, artist, duration);
        if !candidates.is_empty() {
            break;
        }
    }
    let mut plain = None;
    let mut snippet = None;
    let mut failure = FetchError::NotFound;
    for id in candidates {
        match fetch_netease_song(base, id) {
            Ok(lyrics) if lyrics.synced => {
                if duration <= 0.0 && is_snippet_lyrics(&lyrics) {
                    if snippet.is_none() {
                        snippet = Some(lyrics);
                    }
                    continue;
                }
                return Ok(lyrics);
            }
            Ok(lyrics) => plain = Some(lyrics),
            Err(FetchError::NotFound) => {}
            Err(error) => failure = error,
        }
    }
    snippet.or(plain).ok_or(failure)
}

fn qq_candidates(items: &[Value], track: &str, artist: &str, duration: f64) -> Vec<String> {
    let candidates: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, item)| {
            serde_json::json!({
                "id": i,
                "name": item["songname"],
                "artists": item["singer"],
                "duration": item["interval"].as_f64().unwrap_or_default() * 1000.0,
            })
        })
        .collect();
    netease_candidates(&candidates, track, artist, duration)
        .into_iter()
        .filter_map(|i| {
            items[i as usize]["songmid"]
                .as_str()
                .filter(|mid| !mid.is_empty() && mid.bytes().all(|b| b.is_ascii_alphanumeric()))
                .map(str::to_owned)
        })
        .collect()
}

fn fetch_qqmusic(base: &str, track: &str, artist: &str, duration: f64) -> Result<Lyrics, FetchError> {
    if track.trim().is_empty() || artist.trim().is_empty() {
        return Err(FetchError::IncompleteMetadata);
    }
    let (query_title, query_artist) = search_terms(track, artist);
    let query = encode(&format!("{query_title} {query_artist}"));
    let result = request_json(
        &format!("{base}/soso/fcgi-bin/client_search_cp?w={query}&format=json&p=1&n=12"),
        "https://y.qq.com/",
        true,
    )?;
    if result["code"].as_i64() != Some(0) {
        return Err(FetchError::Unavailable("QQ 音乐搜索未成功".into()));
    }
    let items = result
        .pointer("/data/song/list")
        .and_then(|v| v.as_array())
        .ok_or_else(|| FetchError::InvalidResponse("QQ 音乐未返回歌曲列表".into()))?;
    let mut plain = None;
    let mut snippet = None;
    let mut failure = FetchError::NotFound;
    for mid in qq_candidates(items, track, artist, duration) {
        let result = match request_json(
            &format!("{base}/lyric/fcgi-bin/fcg_query_lyric_new.fcg?songmid={mid}&format=json&nobase64=1"),
            "https://y.qq.com/",
            true,
        ) {
            Ok(result) => result,
            Err(error) => {
                failure = error;
                continue;
            }
        };
        if result["code"].as_i64() != Some(0) {
            failure = FetchError::Unavailable("QQ 音乐取词未成功".into());
            continue;
        }
        let timed = result["qrc"].as_str().map(lyrics_from_text)
            .filter(|l| l.format == LyricFormat::WordSynced);
        if let Some(mut lyrics) = timed.or_else(|| result["lyric"].as_str()
            .filter(|raw| !raw.trim().is_empty()).map(lyrics_from_text)) {
            if let Some(trans_raw) = result["trans"].as_str().filter(|s| !s.trim().is_empty()) {
                let trans = parse_lrc(trans_raw);
                merge_translations(&mut lyrics, &trans);
            }
            if lyrics.synced {
                if duration <= 0.0 && is_snippet_lyrics(&lyrics) {
                    if snippet.is_none() {
                        snippet = Some(lyrics);
                    }
                    continue;
                }
                return Ok(lyrics);
            }
            if plain.is_none() {
                plain = Some(lyrics);
            }
        }
    }
    snippet.or(plain).ok_or(failure)
}

fn fetch_lrclib(
    base: &str,
    track: &str,
    artist: &str,
    duration_secs: f64,
) -> Result<Lyrics, FetchError> {
    if track.trim().is_empty() {
        return Err(FetchError::NotFound);
    }
    let identity = song_identity(track, artist);
    let (query_title, query_artist) = search_terms(track, artist);
    let url = format!(
        "{base}/api/search?track_name={}&artist_name={}",
        encode(&query_title),
        encode(&query_artist)
    );
    let result = request_json(&url, "", false)?;
    let items = result
        .as_array()
        .ok_or_else(|| FetchError::InvalidResponse("LRCLIB 响应格式异常".into()))?;
    let mut matched = Vec::new();
    for lead_only in [false, true] {
        if !matched.is_empty() {
            break;
        }
        for item in items {
            let Some(name) = item.get("trackName").and_then(|v| v.as_str()) else {
                continue;
            };
            let singer = item
                .get("artistName")
                .and_then(|v| v.as_str())
                .unwrap_or_default();
            if !credit_match(&identity, track, &song_identity(name, singer), lead_only) {
                continue;
            }
            let cand_dur = item.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0);
            if duration_secs > 0.0
                && cand_dur > 0.0
                && (cand_dur - duration_secs).abs() > (duration_secs * 0.03).max(10.0)
            {
                continue;
            }
            matched.push((item, (cand_dur - duration_secs).abs()));
        }
    }
    matched.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut plain = None;
    for (item, _) in matched {
        if item.get("instrumental").and_then(|v| v.as_bool()) == Some(true) {
            continue;
        }
        if let Some(synced) = item
            .get("syncedLyrics")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            let lyrics = lyrics_from_text(synced);
            if lyrics.synced {
                return Ok(lyrics);
            }
        }
        if plain.is_none() {
            if let Some(text) = item
                .get("plainLyrics")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                let lyrics = from_plain(text);
                if !lyrics.lines.is_empty() {
                    plain = Some(lyrics);
                }
            }
        }
    }
    plain.ok_or(FetchError::NotFound)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Skip {
    None,
    Netease,
    QqMusic,
}

fn fetch_with_sources_once(
    netease: Option<&str>,
    qq: Option<&str>,
    lrclib: Option<&str>,
    track: &str,
    artist: &str,
    duration: f64,
) -> (Result<Lyrics, FetchError>, bool) {
    let mut plain = None;
    let mut transliterated = None;
    let mut failure = None;
    let attempts: [(&str, Option<&str>, fn(&str, &str, &str, f64) -> Result<Lyrics, FetchError>);
        3] = [
        ("网易云", netease, fetch_netease),
        ("QQ音乐", qq, fetch_qqmusic),
        ("LRCLIB", lrclib, fetch_lrclib),
    ];
    for (name, base, fetch) in attempts {
        let Some(base) = base else { continue };
        let result = fetch(base, track, artist, duration);
        let roman = result
            .as_ref()
            .is_ok_and(|lyrics| lyrics.synced && romanized(track, lyrics));
        trace(|| format!("{name}:{}{}", outcome(&result), if roman { "(罗马音)" } else { "" }));
        match result {
            Ok(lyrics) if roman => {
                if transliterated.is_none() {
                    transliterated = Some(lyrics);
                }
            }
            Ok(lyrics) if lyrics.synced => return (Ok(lyrics), failure.is_some()),
            Ok(lyrics) => {
                if plain.is_none() {
                    plain = Some(lyrics);
                }
            }
            Err(FetchError::NotFound) => {}
            Err(error) => {
                if failure.is_none() {
                    failure = Some(error);
                }
            }
        }
    }
    let failed = failure.is_some();
    if let Some(lyrics) = transliterated {
        return (Ok(lyrics), failed);
    }
    (
        match (plain, failure) {
            (Some(lyrics), _) => Ok(lyrics),
            (None, Some(error)) => Err(error),
            (None, None) => Err(FetchError::NotFound),
        },
        failed,
    )
}

fn fetch_with_sources_detail(
    netease: Option<&str>,
    qq: Option<&str>,
    lrclib: Option<&str>,
    track: &str,
    artist: &str,
    duration: f64,
) -> (Result<Lyrics, FetchError>, bool) {
    let mut attempts = vec![(track.to_owned(), artist.to_owned())];
    if artist.trim().is_empty() {
        if let Some((left, right)) = split_title_artist(track) {
            attempts.push((left.clone(), right.clone()));
            attempts.push((right, left));
        }
    }
    let bare = bare_title(track);
    if duration > 0.0 && bare != track.trim() {
        attempts.push((bare, artist.to_owned()));
    }
    let mut best: Option<Result<Lyrics, FetchError>> = None;
    for (index, (title, singer)) in attempts.into_iter().enumerate() {
        if index > 0 {
            trace(|| {
                format!(
                    "兜底:{title} - {}",
                    if singer.is_empty() { "（无歌手）" } else { &singer }
                )
            });
        }
        let (result, failed) =
            fetch_with_sources_once(netease, qq, lrclib, &title, &singer, duration);
        if failed || result.as_ref().is_ok_and(|lyrics| lyrics.synced) {
            return (result, failed);
        }
        if best
            .as_ref()
            .is_none_or(|kept| kept.is_err() && result.is_ok())
        {
            best = Some(result);
        }
    }
    (best.unwrap_or(Err(FetchError::NotFound)), false)
}

fn fetch_online_detail(
    track: &str,
    artist: &str,
    duration_secs: f64,
    skip: Skip,
) -> (Result<Lyrics, FetchError>, bool) {
    if track.trim().is_empty() || artist.trim().is_empty() {
        return (Err(FetchError::IncompleteMetadata), true);
    }
    let path = cache_path(track, artist, duration_secs);
    if let Some(lyrics) = read_cache(&path).filter(|lyrics| !romanized(track, lyrics)) {
        trace(|| "本地缓存:命中".into());
        return (Ok(lyrics), false);
    }
    if let Some(remembered) = read_negative(&path) {
        trace(|| "近期已确认无同步歌词".into());
        return (remembered, false);
    }
    let netease = (skip != Skip::Netease).then_some("https://music.163.com");
    let qq = (skip != Skip::QqMusic).then_some("https://c.y.qq.com");
    let (result, failed) = fetch_with_sources_detail(
        netease,
        qq,
        Some("https://lrclib.net"),
        track,
        artist,
        duration_secs,
    );
    match &result {
        Ok(lyrics) if lyrics.synced => {
            if !romanized(track, lyrics) && !(duration_secs <= 0.0 && is_snippet_lyrics(lyrics)) {
                write_cache(&path, lyrics);
            }
        }
        Ok(lyrics) if !failed => write_negative(&path, Some(lyrics)),
        Err(FetchError::NotFound) if !failed => write_negative(&path, None),
        _ => {}
    }
    (result, failed)
}

pub fn fetch(track: &str, artist: &str, duration_secs: f64) -> Result<Lyrics, FetchError> {
    fetch_online_detail(track, artist, duration_secs, Skip::None).0
}

pub fn fetch_for_source(
    source: &str,
    track: &str,
    artist: &str,
    duration: f64,
    song_id: Option<u64>,
) -> Result<Lyrics, FetchError> {
    if source.eq_ignore_ascii_case("kwmusic.exe") {
        if let Some(lyrics) = kuwo::read_lyrics(track, artist) {
            trace(|| "酷我本地:命中".into());
            return Ok(lyrics);
        }
    }
    if source.eq_ignore_ascii_case("bodian_pc.exe") {
        if let Some(lyrics) = song_id.and_then(bodian::read_lyrics) {
            trace(|| "波点本地:命中".into());
            return Ok(lyrics);
        }
    }
    if source.to_ascii_lowercase().contains("qqmusic") {
        if let Some(lyrics) = qqmusic_cache::read(track, artist, duration) {
            trace(|| "QQ音乐本地:命中".into());
            return Ok(lyrics);
        }
        let common = cache_path(track, artist, duration);
        let path = common
            .parent()
            .unwrap()
            .join("qqmusic")
            .join(common.file_name().unwrap());
        if let Some(lyrics) = read_cache(&path).filter(|lyrics| !romanized(track, lyrics)) {
            trace(|| "本地缓存:命中".into());
            return Ok(lyrics);
        }
        if let Some(remembered) = read_negative(&path) {
            trace(|| "近期已确认无同步歌词".into());
            return remembered;
        }
        let preferred = fetch_qqmusic("https://c.y.qq.com", track, artist, duration);
        trace(|| format!("QQ音乐:{}", outcome(&preferred)));
        if let Ok(lyrics) = &preferred {
            if lyrics.synced && !romanized(track, lyrics) {
                if !(duration <= 0.0 && is_snippet_lyrics(lyrics)) {
                    write_cache(&path, lyrics);
                }
                return preferred;
            }
        }
        let (fallback, failed) = fetch_online_detail(track, artist, duration, Skip::QqMusic);
        if !failed
            && matches!(&preferred, Ok(_) | Err(FetchError::NotFound))
            && !fallback.as_ref().is_ok_and(|l| l.synced)
        {
            write_negative(&path, preferred.as_ref().ok().or(fallback.as_ref().ok()));
        }
        return match (preferred, fallback) {
            (_, Ok(lyrics)) if lyrics.synced => Ok(lyrics),
            (Ok(lyrics), _) | (_, Ok(lyrics)) => Ok(lyrics),
            (Err(FetchError::NotFound), Err(error)) | (Err(error), _) => Err(error),
        };
    }
    if source.to_ascii_lowercase().contains("kugou") {
        if let Some(lyrics) = kugou_cache::read(track, artist, duration) {
            return Ok(lyrics);
        }
    }
    if source.eq_ignore_ascii_case("cloudmusic.exe") {
        if let Some(id) = song_id.filter(|id| *id > 0) {
            let path = lumi_core::config::AppConfig::data_dir()
                .join("lyrics")
                .join(format!("netease-{id}.lrc"));
            if let Some(lyrics) = read_cache(&path).filter(|lyrics| !romanized(track, lyrics)) {
                trace(|| "本地缓存:命中".into());
                return Ok(lyrics);
            }
            if let Some(remembered) = read_negative(&path) {
                trace(|| "近期已确认无同步歌词".into());
                return remembered;
            }
            let by_id = fetch_netease_song("https://music.163.com", id);
            trace(|| format!("网易云按ID:{}", outcome(&by_id)));
            match by_id {
                Ok(lyrics) if lyrics.synced => {
                    write_cache(&path, &lyrics);
                    return Ok(lyrics);
                }
                Ok(plain) => {
                    let (other, failed) =
                        fetch_online_detail(track, artist, duration, Skip::Netease);
                    if let Ok(lyrics) = &other {
                        if lyrics.synced {
                            if !romanized(track, lyrics) {
                                write_cache(&path, lyrics);
                            }
                            return other;
                        }
                    }
                    if !failed {
                        write_negative(&path, Some(&plain));
                    }
                    return Ok(plain);
                }
                Err(_) => {}
            }
        }
    }
    if is_soda(source) {
        match soda_cache::read_detail(track, artist, duration) {
            Ok(raw) => {
                let lyrics = parse_krc(&raw);
                if lyrics.synced {
                    trace(|| "汽水本地:命中".into());
                    return Ok(lyrics);
                }
                trace(|| "汽水本地:无时间轴".into());
            }
            Err(miss) => trace(|| format!("汽水本地:{}", miss.label())),
        }
    }
    fetch(track, artist, duration)
}

pub fn fetch_for_display_with(
    source: &str,
    track: &str,
    artist: &str,
    duration: f64,
    song_id: Option<u64>,
    manual: bool,
) -> Result<(Lyrics, bool), FetchError> {
    take_trace();
    let _skip = SkipNegative::set(manual);
    let started = Instant::now();
    let mut result = (|| {
        if source.to_ascii_lowercase().contains("qqmusic") {
            if let Some(lyrics) = qqmusic_cache::read(track, artist, duration) {
                trace(|| "QQ音乐本地:命中".into());
                return Ok((lyrics, false));
            }
            trace(|| "QQ音乐本地:无".into());
            return fetch_for_source(source, track, artist, duration, song_id)
                .map(|lyrics| (lyrics, true));
        }
        if source.to_ascii_lowercase().contains("kugou") {
            if let Some(lyrics) = kugou_cache::read(track, artist, duration) {
                trace(|| "酷狗本地:命中".into());
                return Ok((lyrics, false));
            }
            trace(|| "酷狗本地:无".into());
            return fetch(track, artist, duration).map(|lyrics| (lyrics, true));
        }
        if source.eq_ignore_ascii_case("bodian_pc.exe") {
            if let Some(lyrics) = song_id.and_then(bodian::read_lyrics) {
                trace(|| "波点本地:命中".into());
                return Ok((lyrics, false));
            }
            return fetch(track, artist, duration).map(|lyrics| (lyrics, true));
        }
        if source.eq_ignore_ascii_case("kwmusic.exe") {
            if let Some(lyrics) = kuwo::read_lyrics(track, artist) {
                trace(|| "酷我本地:命中".into());
                return Ok((lyrics, false));
            }
            return fetch(track, artist, duration).map(|lyrics| (lyrics, true));
        }
        if is_soda(source) {
            match soda_cache::read_detail(track, artist, duration) {
                Ok(raw) => {
                    let lyrics = parse_krc(&raw);
                    if lyrics.synced {
                        trace(|| "汽水本地:命中".into());
                        return Ok((lyrics, false));
                    }
                    trace(|| "汽水本地:无时间轴".into());
                }
                Err(miss) => trace(|| format!("汽水本地:{}", miss.label())),
            }
            return fetch(track, artist, duration).map(|lyrics| (lyrics, true));
        }
        fetch_for_source(source, track, artist, duration, song_id).map(|lyrics| (lyrics, false))
    })();
    if let Ok((lyrics, _)) = &mut result {
        timing::normalize(&mut lyrics.lines);
        let mut total = 0;
        let mut timed = 0;
        for line in &lyrics.lines {
            if !line.is_interlude && !line.text.is_empty() && !is_credit(&line.text) {
                total += 1;
                timed += usize::from(!line.spans.is_empty());
            }
        }
        trace(|| format!("正文逐字覆盖 {timed}/{total}"));
    }
    let summary = outcome(
        &result
            .as_ref()
            .map(|(lyrics, _)| lyrics.clone())
            .map_err(Clone::clone),
    );
    let id = song_id.map(|id| format!(" ID={id}")).unwrap_or_default();
    let line = format!(
        "{} {source} · {track} - {artist}{id} → {} → 结果:{summary} 用时{}ms\n",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
        take_trace().join(" → "),
        started.elapsed().as_millis()
    );
    if !cfg!(test) {
        crate::music::append_log(
            &lumi_core::config::AppConfig::data_dir().join("diagnostics"),
            "lyrics.log",
            &line,
        );
    }
    result
}

fn read_native_now(query: &LyricQuery) -> Option<Lyrics> {
    let source = query.source_app.as_str();
    if source.to_ascii_lowercase().contains("qqmusic") {
        return qqmusic_cache::read(&query.track.title, &query.track.artist, query.duration_secs);
    }
    if source.to_ascii_lowercase().contains("kugou") {
        return kugou_cache::read(&query.track.title, &query.track.artist, query.duration_secs);
    }
    if source.eq_ignore_ascii_case("bodian_pc.exe") {
        return query.song_id.and_then(bodian::read_lyrics);
    }
    if source.eq_ignore_ascii_case("kwmusic.exe") {
        return kuwo::read_lyrics(&query.track.title, &query.track.artist);
    }
    if is_soda(source) {
        let raw = soda_cache::read_detail(
            &query.track.title,
            &query.track.artist,
            query.duration_secs,
        )
        .ok()?;
        let lyrics = parse_krc(&raw);
        return lyrics.synced.then_some(lyrics);
    }
    None
}

// ---- 后台歌词工作线程（保持 Lumi 现有回调接口） ----

type CacheKey = (String, String, String, Option<u64>);
type CachedEntry = (CacheKey, Option<Arc<LyricTimeline>>, Instant);

mod upgrade;

fn remember(cache: &mut VecDeque<CachedEntry>, entry: CachedEntry) {
    cache.retain(|item| item.0 != entry.0);
    cache.push_back(entry);
    // 逐字行远大于普通文本，按容量限制历史缓存。超大歌曲仅由当前播放持有。
    let mut bytes = 0;
    let keep = cache
        .iter()
        .rev()
        .take(32)
        .take_while(|(_, timeline, _)| {
            if let Some(t) = timeline {
                bytes += t.rich_lines.capacity() * size_of::<LyricsLine>()
                    + t.timed
                        .iter()
                        .map(|(_, text)| text.len() + 40)
                        .sum::<usize>()
                    + t.plain
                        .iter()
                        .map(|text| text.capacity() + 24)
                        .sum::<usize>()
                    + t.rich_lines
                        .iter()
                        .map(|l| {
                            l.text.capacity()
                                + l.translation.as_ref().map_or(0, String::capacity)
                                + l.bg_vocal.as_ref().map_or(0, String::capacity)
                                + (l.spans.capacity() + l.bg_spans.capacity()) * size_of::<TimedSpan>()
                        })
                        .sum::<usize>();
            }
            bytes <= 4 * 1024 * 1024
        })
        .count();
    cache.drain(..cache.len() - keep);
}

pub struct LyricsWorker {
    pending: Arc<Mutex<Option<Option<LyricQuery>>>>,
    wake: mpsc::SyncSender<()>,
}

impl LyricsWorker {
    pub fn start(
        mut publish: impl FnMut(TrackKey, Option<Arc<LyricTimeline>>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let (wake, events) = mpsc::sync_channel(1);
        let pending = Arc::new(Mutex::new(None::<Option<LyricQuery>>));
        let requests = Arc::clone(&pending);
        thread::Builder::new()
            .name("aether-lyrics".into())
            .spawn(move || {
                let mut cache = VecDeque::<CachedEntry>::new();
                let mut native_watch: Option<(LyricQuery, Instant, Option<(std::time::SystemTime, u64)>)> = None;

                loop {
                    let wait = if native_watch.is_some() {
                        Duration::from_millis(900)
                    } else {
                        Duration::from_secs(3600)
                    };
                    match events.recv_timeout(wait) {
                        Ok(()) => {}
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            if let Some((query, started, last_fp)) = &mut native_watch {
                                if started.elapsed() > Duration::from_secs(20) {
                                    native_watch = None;
                                    continue;
                                }
                                if is_soda(&query.source_app) {
                                    let fp = soda_cache::fingerprint();
                                    if fp == *last_fp {
                                        continue;
                                    }
                                    *last_fp = fp;
                                }
                                if let Some(native) = read_native_now(query) {
                                    if let Some(timeline) = LyricTimeline::from_lyrics(&native).map(Arc::new) {
                                        let key = query.identity_key();
                                        remember(
                                            &mut cache,
                                            (key, Some(Arc::clone(&timeline)), Instant::now()),
                                        );
                                        let track = query.track.clone();
                                        native_watch = None;
                                        publish(track, Some(timeline));
                                    }
                                }
                            }
                            continue;
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    }

                    let Some(next) = requests.lock().ok().and_then(|mut req| req.take()) else {
                        continue;
                    };
                    let Some(query) = next else {
                        native_watch = None;
                        continue;
                    };
                    native_watch = None;

                    let cache_key = query.identity_key();
                    let cached = (!query.manual)
                        .then(|| {
                            cache
                                .iter()
                                .position(|(k, _, _)| k == &cache_key)
                                .and_then(|index| cache.remove(index))
                                .filter(|(_, result, fetched)| {
                                    result.is_some() || fetched.elapsed() < Duration::from_secs(60)
                                })
                        })
                        .flatten();

                    let fresh = cached.is_none();
                    let (timeline, fetched, wait_native) = if let Some((_, result, fetched)) = cached {
                        (result, fetched, false)
                    } else {
                        let (timeline, wait_native) = match fetch_for_display_with(
                            &query.source_app,
                            &query.track.title,
                            &query.track.artist,
                            query.duration_secs,
                            query.song_id,
                            query.manual,
                        ) {
                            Ok((lyrics, wait_native)) => (
                                LyricTimeline::from_lyrics(&lyrics).map(Arc::new),
                                wait_native,
                            ),
                            Err(_) => {
                                let can_poll_native = query.source_app.to_ascii_lowercase().contains("qqmusic")
                                    || query.source_app.to_ascii_lowercase().contains("kugou")
                                    || query.source_app.eq_ignore_ascii_case("bodian_pc.exe")
                                    || query.source_app.eq_ignore_ascii_case("kwmusic.exe")
                                    || is_soda(&query.source_app);
                                (None, can_poll_native)
                            }
                        };
                        (timeline, Instant::now(), wait_native)
                    };

                    remember(&mut cache, (cache_key.clone(), timeline.clone(), fetched));

                    let superseded = requests.lock().is_ok_and(|queued| {
                        queued.as_ref().is_some_and(|next| {
                            next.as_ref().map(LyricQuery::identity_key) != Some(cache_key.clone())
                        })
                    });
                    if !superseded {
                        if wait_native {
                            let fp = is_soda(&query.source_app)
                                .then(soda_cache::fingerprint)
                                .flatten();
                            native_watch = Some((query.clone(), Instant::now(), fp));
                        }
                        publish(query.track.clone(), timeline.clone());
                        if fresh
                            && !wait_native
                            && let Some(current) = timeline
                            && let Some(upgraded) = upgrade::cached(&query, &current)
                            && requests.lock().is_ok_and(|queued| queued.is_none())
                        {
                            remember(
                                &mut cache,
                                (cache_key, Some(upgraded.clone()), Instant::now()),
                            );
                            publish(query.track, Some(upgraded));
                        }
                    }
                }
            })?;
        Ok(Self { pending, wake })
    }

    pub fn request(&self, track: Option<TrackKey>) {
        self.request_query(track.map(LyricQuery::from_track));
    }

    pub fn request_query(&self, query: Option<LyricQuery>) {
        if let Ok(mut pending) = self.pending.lock() {
            *pending = Some(query);
            let _ = self.wake.try_send(());
        }
    }
}

// ---- 保留兼容旧测试的辅助函数 ----

#[cfg(test)]
fn strip_title_suffix(title: &str) -> &str {
    let mut title = title.trim_end();
    loop {
        let bracket = [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')]
            .into_iter()
            .find_map(|(open, close)| title.strip_suffix(close)?.rsplit_once(open));
        let dash = title.rsplit_once(" - ").filter(|(_, version)| {
            let version = version.trim();
            version.eq_ignore_ascii_case("live") || version.eq_ignore_ascii_case("remix")
        });
        match bracket.or(dash) {
            Some((base, _)) if !base.trim().is_empty() => title = base.trim_end(),
            _ => return title,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_utf8_metadata_and_multiple_timestamps_in_order() {
        let timeline = LyricTimeline::parse(
            "\u{feff}[ti:歌名]\r\n[ar:歌手]\n[al:专辑]\n[by:署名]\n[offset:-100]\n\n[00:12.00][01:24.50]你好\n[00:03.125]开场\n[00:20.00]\n[00:18.500]晚安",
        )
        .unwrap();
        assert!(timeline.is_synced());
        assert_eq!(timeline.lines_at(0.0), (None, Some("开场"), Some("你好")));
        assert_eq!(timeline.lines_at(3.12), (None, Some("开场"), Some("你好")));
        assert_eq!(timeline.lines_at(3.125), (None, Some("开场"), Some("你好")));
        assert_eq!(
            timeline.lines_at(12.0),
            (Some("开场"), Some("你好"), Some("晚安"))
        );
        assert_eq!(timeline.next_boundary(12.0), Some(18.5));
        assert_eq!(timeline.lines_at(84.5), (Some("晚安"), Some("你好"), None));
        assert_eq!(timeline.next_boundary(84.5), None);
        assert_eq!(timeline.last_timestamp(), Some(84.5));
        assert!(LyricTimeline::parse("[ti:歌名]\n[00:01.00]").is_none());
    }

    #[test]
    fn qq_and_netease_candidate_matching_and_lrc_offset() {
        for title in [
            "世界末日 (Live)",
            "世界末日（Live）",
            "世界末日 [Live]",
            "世界末日【Live】",
            "世界末日 - Live",
            "世界末日 - Remix",
        ] {
            assert_eq!(strip_title_suffix(title), "世界末日");
        }
        let items = json!([
            {"songmid": "001", "songname": "晴天", "singer": [{"name": "周杰伦"}], "interval": 269},
            {"songmid": "002", "songname": "晴天", "singer": [{"name": "翻唱"}], "interval": 269},
        ]);
        assert_eq!(
            qq_candidates(items.as_array().unwrap(), "晴天", "周杰伦", 269.0),
            vec!["001".to_string()]
        );

        let lrc = parse_lrc("[offset:+350]\n[00:10.00]calibrated");
        assert!(lrc.synced);
        assert!((lrc.lines[0].t - 9.65).abs() < 0.001);
        let timeline = LyricTimeline::from_lyrics(&lrc).unwrap();
        assert_eq!(timeline.lines_at(10.0).1, Some("calibrated"));
        assert_eq!(encode("你好 &"), "%E4%BD%A0%E5%A5%BD%20%26");
    }

    #[test]
    fn repeated_track_changes_bound_history_by_count_and_bytes() {
        let mut history = VecDeque::new();
        for i in 0..100 {
            let track = TrackKey {
                title: i.to_string(),
                artist: String::new(),
            };
            let key = LyricQuery::from_track(track).identity_key();
            remember(&mut history, (key, None, Instant::now()));
        }
        assert_eq!(history.len(), 32);
        let mut timeline = LyricTimeline::parse("[00:01]test").unwrap();
        timeline.rich_lines[0].text = "x".repeat(4 * 1024 * 1024);
        let key = history.back().unwrap().0.clone();
        remember(
            &mut history,
            (key, Some(Arc::new(timeline)), Instant::now()),
        );
        assert!(history.is_empty());
    }

    #[test]
    fn plain_qrc_keeps_postfix_durations() {
        let text = "[1000,4500]星(1000,500)光(1500,4000)";
        let timeline = LyricTimeline::parse(text).unwrap();
        let line = &timeline.rich_lines[0];
        assert_eq!(line.text, "星光");
        assert_eq!(line.spans[1].end_ms - line.spans[1].start_ms, 4000);
    }

    #[test]
    fn krc_parses_line_timestamps_and_strips_word_tags() {
        let lyrics = parse_krc("[1000,2000]<0,500,0>第一<500,500,0>句\n[8000,1500]<0,500,0>第二句");
        assert!(lyrics.synced);
        assert_eq!(lyrics.lines[0].text, "第一句");
        assert!((lyrics.lines[0].t - 1.0).abs() < 0.001);
        let timeline = LyricTimeline::from_lyrics(&lyrics).unwrap();
        assert_eq!(timeline.lines_at(1.5).1, Some("第一句"));
        assert_eq!(timeline.lines_at(8.5).1, Some("第二句"));
    }

    #[test]
    fn quality_lyrics_keep_brackets_and_reject_romanized() {
        let parsed = parse_lrc("[00:01.00]唱到[副歌]这里\n[00:02.00][00:03.00]下一句");
        assert_eq!(parsed.lines[0].text, "唱到[副歌]这里");
        assert_eq!(parsed.lines.len(), 3);

        let romaji = parse_lrc("[00:01.00]kimi no na wa yume no naka de itsumo matteru yo\n[00:05.00]ashita mo mata aeru you ni negatteru");
        assert!(romanized("君の名は", &romaji));
        assert!(!romanized("Shape of You", &romaji));
    }

    #[test]
    fn krc_keeps_word_spans_and_marks_interlude() {
        let lyrics = parse_krc("[1000,2000]<0,500,0>第<500,500,0>一<1000,1000,0>句\n[8000,1500]<0,500,0>第二句");
        assert_eq!(lyrics.format, LyricFormat::WordSynced);
        assert_eq!(lyrics.lines[0].text, "第一句");
        assert_eq!(lyrics.lines[0].spans.len(), 3);
        let first = &lyrics.lines[0].spans[0];
        assert_eq!(&lyrics.lines[0].text[first.from..first.to], "第");
        assert_eq!((first.start_ms, first.end_ms), (1000, 1500));
        let last = &lyrics.lines[0].spans[2];
        assert_eq!(&lyrics.lines[0].text[last.from..last.to], "句");
        assert_eq!((last.start_ms, last.end_ms), (2000, 3000));
        assert!(lyrics.lines[1].is_interlude);
        assert_eq!(lyrics.lines[2].text, "第二句");
    }

    #[test]
    fn yrc_parses_absolute_word_spans_and_merges_translations() {
        let yrc = "{\"t\":0,\"c\":[{\"tx\":\"作词\"}]}\n[1000,2000](1000,400,0)星(1400,600,0)轨\n[7000,1000](7000,500,0)微光";
        let mut lyrics = parse_yrc(yrc);
        assert_eq!(lyrics.format, LyricFormat::WordSynced);
        assert_eq!(lyrics.lines[0].text, "星轨");
        assert_eq!(lyrics.lines[0].spans.len(), 2);
        assert_eq!(&lyrics.lines[0].text[lyrics.lines[0].spans[0].from..lyrics.lines[0].spans[0].to], "星");
        assert_eq!((lyrics.lines[0].spans[1].start_ms, lyrics.lines[0].spans[1].end_ms), (1400, 2000));
        assert!(lyrics.lines[1].is_interlude);

        let trans = parse_lrc("[00:01.05]Starlight\n[00:07.10]Faint glow");
        merge_translations(&mut lyrics, &trans);
        assert_eq!(lyrics.lines[0].translation.as_deref(), Some("Starlight"));
        assert_eq!(lyrics.lines[2].translation.as_deref(), Some("Faint glow"));

        let timeline = LyricTimeline::from_lyrics(&lyrics).unwrap();
        let shared = timeline.to_shared("星轨微光", "Lumi");
        assert_eq!(shared.format, LyricFormat::WordSynced);
        assert_eq!(shared.lines[0].translation.as_deref(), Some("Starlight"));
    }

    #[test]
    fn enrich_extracts_bg_vocal_and_duet_flag() {
        let lyrics = parse_lrc("[00:01.00]主旋律\n[00:01.02]（轻声和声）\n[00:04.00][duet]对唱句");
        assert_eq!(lyrics.lines.len(), 2);
        assert_eq!(lyrics.lines[0].bg_vocal.as_deref(), Some("轻声和声"));
        assert!(lyrics.lines[1].is_duet);
        assert_eq!(lyrics.lines[1].text, "对唱句");
    }

    #[test]
    fn qq_candidates_skip_short_snippet_when_duration_is_unknown() {
        let mixed = json!([
            {"songmid": "001full", "songname": "开始懂了", "singer": [{"name": "孙燕姿"}], "interval": 271},
            {"songmid": "002clip", "songname": "开始懂了", "singer": [{"name": "孙燕姿"}], "interval": 20},
        ]);
        assert_eq!(
            qq_candidates(mixed.as_array().unwrap(), "开始懂了", "孙燕姿", 0.0),
            vec!["001full".to_string()]
        );

        let only_clip = json!([
            {"songmid": "002clip", "songname": "开始懂了", "singer": [{"name": "孙燕姿"}], "interval": 20},
        ]);
        assert_eq!(
            qq_candidates(only_clip.as_array().unwrap(), "开始懂了", "孙燕姿", 0.0),
            vec!["002clip".to_string()]
        );

        let snippet = parse_lrc("[00:00.00]开始懂了 (片段版) - 孙燕姿\n[00:00.38]用心酸微笑去原谅了\n[00:16.36]快乐是选择");
        assert!(is_snippet_lyrics(&snippet));
        let full = parse_lrc("[00:00.00]开始懂了 - 孙燕姿\n[00:15.00]我竟然没有调头\n[00:25.00]最残忍那一刻\n[00:35.00]静静看你走\n[00:45.00]一点都不像我\n[01:05.00]原来人会变得温柔\n[01:15.00]是透彻的懂了\n[01:25.00]爱情是流动的\n[01:35.00]不由人的");
        assert!(!is_snippet_lyrics(&full));
    }
}
