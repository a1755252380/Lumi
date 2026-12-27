//! 多平台音乐兼容层（移植自 xiaotang-daozai，MIT License）：
//! 覆盖 QQ 音乐、网易云音乐、酷狗音乐、汽水音乐、波点音乐、酷我音乐、Apple Music、Spotify 等。

pub mod apple_music;
pub mod bodian;
pub mod cover_search;
pub mod http;
pub mod kugou_cache;
pub mod kugou_control;
pub mod kugou_metadata;
pub mod kuwo;
pub mod music_compat;
pub mod music_gaps;
pub mod music_log;
pub mod music_volume;
pub mod netease_playback;
pub mod netease_timeline;
pub mod player_process;
pub mod player_seek;
pub mod qqmusic_cache;
pub mod soda_cache;

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use lumi_core::event::{ArtworkBitmap, MediaProgress, MediaSessionInfo};

pub type CoverArt = (Arc<ArtworkBitmap>, Option<[u8; 3]>);

/// 并发受限的后台线程通道，避免阻塞或慢接口导致线程无限累积。
pub struct Lane {
    name: &'static str,
    limit: usize,
    active: AtomicUsize,
}

pub struct Permit(&'static Lane);

impl Drop for Permit {
    fn drop(&mut self) {
        self.0.active.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Lane {
    pub const fn new(name: &'static str, limit: usize) -> Self {
        Self {
            name,
            limit,
            active: AtomicUsize::new(0),
        }
    }

    pub fn acquire(&'static self) -> Option<Permit> {
        let mut current = self.active.load(Ordering::Acquire);
        loop {
            if current >= self.limit {
                return None;
            }
            match self.active.compare_exchange_weak(
                current,
                current + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(Permit(self)),
                Err(actual) => current = actual,
            }
        }
    }

    pub fn spawn(
        &'static self,
        job: impl FnOnce() + Send + 'static,
    ) -> Option<std::thread::JoinHandle<()>> {
        let permit = self.acquire()?;
        std::thread::Builder::new()
            .name(format!("aether-{}", self.name))
            .spawn(move || {
                let _permit = permit;
                job();
            })
            .ok()
    }
}

pub static COVER: Lane = Lane::new("music-cover", 2);
pub static VOLUME: Lane = Lane::new("music-volume", 1);
pub static CONTROL: Lane = Lane::new("music-control", 1);

const LOG_LIMIT: u64 = 1024 * 1024;

pub fn append_log(dir: &Path, name: &str, line: &str) {
    if cfg!(test) {
        return;
    }
    if fs::create_dir_all(dir).is_err() {
        return;
    }
    let path = dir.join(name);
    if fs::metadata(&path).is_ok_and(|meta| meta.len() > LOG_LIMIT) {
        let backup = path.with_extension("log.old");
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(&path, &backup);
    }
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MediaKind {
    Music,
    Video,
    #[default]
    Unknown,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Transport {
    Toggle,
    Next,
    Prev,
    Seek(f64),
    SetVolume(u32),
    SetMute(bool),
}

#[derive(Clone, Debug, Default)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: String,
    pub lyric: Option<String>,
    pub source: String,
    pub song_id: Option<u64>,
    pub playing: bool,
    pub can_seek: bool,
    pub position: f64,
    pub sampled_at: Option<Instant>,
    pub event_time_ms: Option<u64>,
    pub duration: f64,
    pub artwork: Option<Arc<ArtworkBitmap>>,
    pub accent_rgb: Option<[u8; 3]>,
    pub playback_type: MediaKind,
    pub volume: Option<(u32, bool)>,
}

/// QQ 音乐在系统媒体会话里的身份名：22.76 及以前是 `QQMusic.exe`，22.82 起改为 `Tencent.QQMusic`。
pub fn is_qqmusic(source: &str) -> bool {
    matches!(
        source.to_ascii_lowercase().as_str(),
        "qqmusic" | "qqmusic.exe" | "tencent.qqmusic"
    )
}

impl NowPlaying {
    pub fn kind(&self) -> MediaKind {
        if self.title.trim().is_empty() {
            return MediaKind::Unknown;
        }
        if self.playback_type == MediaKind::Video {
            return MediaKind::Video;
        }
        let title = self.title.trim().to_lowercase();
        if [" - 抖音", " - youtube", "_哔哩哔哩_bilibili", " - 哔哩哔哩"]
            .iter()
            .any(|suffix| title.ends_with(suffix))
        {
            return MediaKind::Video;
        }
        let source = self.source.to_lowercase();
        if (matches!(
            source.as_str(),
            "kugou"
                | "kugou.exe"
                | "cloudmusic.exe"
                | "汽水音乐"
                | "sodamusic.exe"
                | "spotify"
                | "spotify.exe"
                | "kwmusic.exe"
                | "bodian_pc.exe"
        ) || is_qqmusic(&source)
            || apple_music::is_source(&source))
            && self.playback_type == MediaKind::Music
        {
            return MediaKind::Music;
        }
        if ["chrome", "msedge", "firefox", "brave", "opera"]
            .iter()
            .any(|name| source.contains(name))
        {
            let album = self.album.trim().to_lowercase();
            if ["youtube", "bilibili", "抖音", "哔哩哔哩"].contains(&album.as_str()) {
                return MediaKind::Video;
            }
            if album.is_empty() {
                return MediaKind::Unknown;
            }
        }
        if self.artist.trim().is_empty() {
            MediaKind::Unknown
        } else {
            MediaKind::Music
        }
    }

    pub fn is_music(&self) -> bool {
        self.kind() == MediaKind::Music
    }

    pub fn to_session_info(&self) -> Option<MediaSessionInfo> {
        if self.title.trim().is_empty() {
            return None;
        }
        let fallback_seek = is_qqmusic(&self.source)
            || apple_music::is_source(&self.source)
            || matches!(
                self.source.to_ascii_lowercase().as_str(),
                "kugou" | "kugou.exe" | "kwmusic.exe"
            );
        Some(MediaSessionInfo {
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            lyric: self.lyric.clone(),
            is_playing: self.playing,
            is_video: self.kind() == MediaKind::Video,
            can_seek: self.can_seek || fallback_seek,
            accent_rgb: self.accent_rgb,
            artwork: self.artwork.clone(),
            source_app: self.source.clone(),
            song_id: self.song_id,
            volume: self.volume,
        })
    }

    pub fn to_progress(&self) -> Option<MediaProgress> {
        let sampled_at = self.sampled_at?;
        if self.duration.is_finite() && self.duration > 0.0 {
            Some(MediaProgress {
                position_seconds: self.position.clamp(0.0, self.duration),
                duration_seconds: self.duration,
                sampled_at,
            })
        } else {
            None
        }
    }
}

pub fn media_rank(media: &NowPlaying) -> u8 {
    match (media.is_music(), media.playing) {
        (true, true) => 0,
        (true, false) => 1,
        (false, true) => 2,
        _ => 3,
    }
}

pub fn choose_media(system: Option<NowPlaying>, native: Option<NowPlaying>) -> Option<NowPlaying> {
    if let (Some(system), Some(native)) = (&system, &native) {
        if system.source.eq_ignore_ascii_case("cloudmusic.exe")
            && native.source.eq_ignore_ascii_case("cloudmusic.exe")
        {
            let same = crate::lyrics::song_relation(
                &system.title,
                &system.artist,
                &native.title,
                &native.artist,
            )
            .is_some();
            let newer = match (native.event_time_ms, system.event_time_ms) {
                (Some(n), Some(s)) => Some(n > s),
                _ => None,
            };
            let use_native = newer.unwrap_or(same && system.playing == native.playing);
            let mut media = if use_native {
                native.clone()
            } else {
                system.clone()
            };
            if same {
                let fallback = if use_native { system } else { native };
                if media.artist.is_empty() {
                    media.artist = fallback.artist.clone();
                }
                if media.duration <= 0.0 {
                    media.duration = fallback.duration;
                }
                if media.song_id.is_none() {
                    media.song_id = fallback.song_id;
                }
                if media.lyric.is_none() {
                    media.lyric = fallback.lyric.clone();
                }
                if media.artwork.is_none() {
                    media.artwork = system.artwork.clone().or_else(|| native.artwork.clone());
                    media.accent_rgb = system.accent_rgb.or(native.accent_rgb);
                }
                media.can_seek |= fallback.can_seek;
            }
            return Some(media);
        }
    }
    if system.as_ref().is_some_and(|m| m.playing && m.is_music()) {
        system
    } else if native.as_ref().is_some_and(|m| m.playing && m.is_music()) {
        native
    } else if system.as_ref().is_some_and(NowPlaying::is_music) {
        system
    } else {
        native.or(system)
    }
}

pub fn choose_media_for_source(
    system: Option<NowPlaying>,
    native: Option<NowPlaying>,
    previous: &str,
    native_pending: bool,
) -> Option<NowPlaying> {
    if previous.eq_ignore_ascii_case("cloudmusic.exe")
        && !system.as_ref().is_some_and(|m| m.playing && m.is_music())
        && (native.is_some() || native_pending)
    {
        if native.is_some()
            && system
                .as_ref()
                .is_some_and(|m| m.source.eq_ignore_ascii_case(previous))
        {
            return choose_media(system, native);
        }
        return native;
    }
    choose_media(system, native)
}

pub fn seek_arrived(current: f64, target: f64, elapsed: f64) -> bool {
    current.is_finite()
        && target.is_finite()
        && current >= target - 3.0
        && current <= target + elapsed + 3.0
}

/// QQ 音乐 22.82+ 专用 `/seekto <秒>` 单实例跳转命令。
pub fn qq_seek_command(seconds: f64) -> bool {
    let Some(path) = player_process::pids_named("QQMusic.exe")
        .into_iter()
        .find_map(player_process::image_path)
    else {
        return false;
    };
    let directory = Path::new(&path).parent().map(Path::to_path_buf);
    let mut command = std::process::Command::new(&path);
    if let Some(directory) = directory {
        command.current_dir(directory);
    }
    command
        .arg("/seekto")
        .arg((seconds.max(0.0).round() as u64).to_string())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

/// 避免客户端重复上报同一播放位置时重置采样时间、卡住歌词推进。
#[derive(Default)]
pub struct PlaybackClock {
    previous: Option<NowPlaying>,
}

impl PlaybackClock {
    pub fn update(&mut self, media: &mut NowPlaying) {
        if !media.is_music() || media.sampled_at.is_none() {
            self.previous = None;
            return;
        }
        if let Some(previous) = &self.previous {
            if media.playing
                && previous.playing
                && media.source == previous.source
                && media.title == previous.title
                && media.artist == previous.artist
                && media.album == previous.album
                && media.song_id == previous.song_id
                && media.position == previous.position
                && previous.sampled_at.is_some()
            {
                media.sampled_at = previous.sampled_at;
            }
        }
        self.previous = Some(media.clone());
    }
}

/// 短暂会话重建、字段闪烁时在 2 秒内保留已完整识别的曲目信息。
#[derive(Default)]
pub struct MediaMemory {
    last: Option<(NowPlaying, Instant)>,
}

impl MediaMemory {
    pub fn update(&mut self, media: &mut NowPlaying, now: Instant) {
        if media.playback_type == MediaKind::Video {
            self.last = None;
            return;
        }
        if media.title.trim().is_empty() {
            if let Some((old, at)) = &self.last {
                if now.duration_since(*at) <= Duration::from_secs(2)
                    && (media.source.is_empty() || media.source == old.source)
                {
                    *media = old.clone();
                    return;
                }
            }
            self.last = None;
            return;
        }
        let complete = !media.artist.trim().is_empty() && media.duration > 0.0;
        if let Some((old, at)) = &self.last {
            let same = media.source == old.source
                && media.title == old.title
                && (media.song_id.is_none()
                    || old.song_id.is_none()
                    || media.song_id == old.song_id)
                && (media.artist.trim().is_empty()
                    || crate::lyrics::artist_set(&media.artist)
                        == crate::lyrics::artist_set(&old.artist));
            if same && now.duration_since(*at) <= Duration::from_secs(2) {
                if media.artist.trim().is_empty() {
                    media.artist = old.artist.clone();
                }
                if media.song_id.is_none() {
                    media.song_id = old.song_id;
                }
                if media.duration <= 0.0 {
                    media.duration = old.duration;
                }
                if (media.duration - old.duration).abs() <= 1.0 {
                    media.duration = old.duration;
                }
                if media.artwork.is_none() {
                    media.artwork = old.artwork.clone();
                    media.accent_rgb = old.accent_rgb;
                }
            } else if !same {
                self.last = None;
            }
        }
        if complete {
            self.last = Some((media.clone(), now));
        }
    }
}

/// 通过 WinRT BitmapDecoder 将下载的图片字节解码为 96×96 预乘 BGRA8 封面与主色调。
pub fn decode_artwork_bytes(bytes: &[u8]) -> Option<CoverArt> {
    use windows::{
        Graphics::Imaging::{
            BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
            BitmapTransform, ColorManagementMode, ExifOrientationMode,
        },
        Storage::Streams::{DataWriter, InMemoryRandomAccessStream},
        Win32::System::Com::{CoDecrementMTAUsage, CoIncrementMTAUsage},
    };
    const ARTWORK_EDGE: u32 = 96;
    if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let cookie = unsafe { CoIncrementMTAUsage() }.ok()?;
    struct Guard(windows::Win32::System::Com::CO_MTA_USAGE_COOKIE);
    impl Drop for Guard {
        fn drop(&mut self) {
            let _ = unsafe { CoDecrementMTAUsage(self.0) };
        }
    }
    let _guard = Guard(cookie);
    let stream = InMemoryRandomAccessStream::new().ok()?;
    let writer = DataWriter::CreateDataWriter(&stream).ok()?;
    writer.WriteBytes(bytes).ok()?;
    writer.StoreAsync().ok()?.get().ok()?;
    writer.FlushAsync().ok()?.get().ok()?;
    let _ = writer.DetachStream();
    stream.Seek(0).ok()?;

    let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.get().ok()?;
    let transform = BitmapTransform::new().ok()?;
    transform.SetScaledWidth(ARTWORK_EDGE).ok()?;
    transform.SetScaledHeight(ARTWORK_EDGE).ok()?;
    transform
        .SetInterpolationMode(BitmapInterpolationMode::Fant)
        .ok()?;
    let mut pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )
        .ok()?
        .get()
        .ok()?
        .DetachPixelData()
        .ok()?
        .to_vec();
    let accent = crate::smtc::extract_dominant_rgb(&pixels);
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Some((
        Arc::new(ArtworkBitmap {
            width: ARTWORK_EDGE,
            height: ARTWORK_EDGE,
            pixels,
        }),
        accent,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_music_wins_over_video_and_stale_paused_sessions() {
        let music = NowPlaying {
            source: "QQMusic.exe".into(),
            title: "歌".into(),
            playback_type: MediaKind::Music,
            playing: true,
            ..Default::default()
        };
        let video = NowPlaying {
            source: "Chrome".into(),
            title: "视频".into(),
            playback_type: MediaKind::Video,
            playing: true,
            ..Default::default()
        };
        let paused = NowPlaying {
            playing: false,
            ..music.clone()
        };
        for sessions in [
            vec![video.clone(), paused.clone(), music.clone()],
            vec![paused.clone(), music.clone(), video.clone()],
        ] {
            let selected = sessions.iter().min_by_key(|m| media_rank(m)).unwrap();
            assert!(selected.is_music() && selected.playing);
        }
        assert!(choose_media(Some(video), Some(paused)).unwrap().is_music());
    }

    #[test]
    fn seek_confirmation_rejects_unchanged_position_and_accepts_playback_advance() {
        assert!(!seek_arrived(14.0, 27.0, 2.0));
        assert!(!seek_arrived(180.0, 60.0, 2.0));
        assert!(seek_arrived(60.0, 60.0, 0.2));
        assert!(seek_arrived(62.0, 60.0, 2.0));
        assert!(!seek_arrived(f64::NAN, 60.0, 2.0));
    }

    #[test]
    fn old_and_new_qqmusic_identifiers_are_recognized() {
        for source in ["qqmusic", "QQMusic.exe", "Tencent.QQMusic"] {
            assert!(is_qqmusic(source));
        }
        assert!(!is_qqmusic("cloudmusic.exe"));
    }

    #[test]
    fn memory_restored_duration_without_sample_does_not_emit_zero_progress() {
        let now = Instant::now();
        let mut memory = MediaMemory::default();
        let mut good = NowPlaying {
            source: "QQMusic.exe".into(),
            title: "雨天".into(),
            artist: "孙燕姿".into(),
            playback_type: MediaKind::Music,
            playing: true,
            position: 78.0,
            duration: 245.0,
            sampled_at: Some(now),
            ..Default::default()
        };
        memory.update(&mut good, now);
        assert_eq!(good.to_progress().unwrap().position_seconds, 78.0);

        let mut blank = NowPlaying {
            source: "QQMusic.exe".into(),
            title: "雨天".into(),
            artist: "孙燕姿".into(),
            playback_type: MediaKind::Music,
            playing: true,
            position: 0.0,
            duration: 0.0,
            sampled_at: None,
            ..Default::default()
        };
        memory.update(&mut blank, now + Duration::from_millis(250));
        assert_eq!(blank.duration, 245.0);
        assert!(blank.to_progress().is_none());
    }
}
