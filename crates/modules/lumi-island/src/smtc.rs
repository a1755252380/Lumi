use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::event::{LumiEvent, ArtworkBitmap, MediaProgress, MediaSessionInfo};
use windows::{
    Foundation::{
        AsyncOperationCompletedHandler, AsyncStatus, EventRegistrationToken, IAsyncOperation,
        TypedEventHandler,
    },
    Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat,
        BitmapTransform, ColorManagementMode, ExifOrientationMode,
    },
    Media::Control::{
        CurrentSessionChangedEventArgs, GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as MediaProperties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as PlaybackStatus,
        MediaPropertiesChangedEventArgs, PlaybackInfoChangedEventArgs, SessionsChangedEventArgs,
        TimelinePropertiesChangedEventArgs,
    },
    Win32::{
        Foundation::{E_ABORT, E_FAIL, ERROR_TIMEOUT},
        System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
    },
    core::{Error, Result, RuntimeType},
};

use crate::{
    indicators::{IndicatorMonitor, SAMPLE_INTERVAL},
    music::{
        MediaKind, MediaMemory, NowPlaying, PlaybackClock, Transport, apple_music, bodian,
        choose_media_for_source, cover_search, is_qqmusic, kugou_control, kugou_metadata, kuwo,
        media_rank, music_compat, music_gaps, music_log, music_volume, netease_playback,
        netease_timeline, player_seek, qq_seek_command, seek_arrived,
    },
};

mod qq;
pub use qq::{native_highlight, qq_highlight};

const CURRENT: u8 = 1;
const METADATA: u8 = 2;
const PLAYBACK: u8 = 4;
const TIMELINE: u8 = 8;
const OPERATION_TIMEOUT: Duration = Duration::from_secs(3);
const ARTWORK_EDGE: u32 = 96;

#[derive(Clone, Copy, Default)]
struct ColorBin {
    sum: [u64; 3],
    weight: u64,
}

impl ColorBin {
    fn add(&mut self, rgb: [u8; 3], weight: u64) {
        for (sum, channel) in self.sum.iter_mut().zip(rgb) {
            *sum += u64::from(channel) * weight;
        }
        self.weight += weight;
    }

    fn mean(self) -> Option<[u8; 3]> {
        (self.weight != 0).then(|| {
            self.sum
                .map(|sum| ((sum + self.weight / 2) / self.weight) as u8)
        })
    }
}

/// Extracts a vibrant accent from straight-alpha BGRA8 pixels in one pass.
pub fn extract_dominant_rgb(bgra_pixels: &[u8]) -> Option<[u8; 3]> {
    let mut bins = [ColorBin::default(); 64];
    let mut fallback = ColorBin::default();

    for &[b, g, r, alpha] in bgra_pixels.as_chunks::<4>().0 {
        if alpha < 32 {
            continue;
        }
        let rgb = [r, g, b];
        let weight = u64::from(alpha);
        fallback.add(rgb, weight);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let saturation = max - min;
        if max > 32 && min < 224 && saturation >= 32 {
            let bin = ((r >> 6) << 4) | ((g >> 6) << 2) | (b >> 6);
            bins[usize::from(bin)].add(rgb, weight * u64::from(saturation));
        }
    }

    bins.into_iter()
        .max_by_key(|bin| bin.weight)
        .and_then(ColorBin::mean)
        .or_else(|| fallback.mean())
}

fn track_pair(text: &str) -> Option<(&str, &str)> {
    if text.contains(['\n', '\r']) {
        return None;
    }
    [" - ", " – ", " — ", " － "]
        .into_iter()
        .find_map(|separator| {
            let (title, artist) = text.rsplit_once(separator)?;
            let (title, artist) = (title.trim(), artist.trim());
            (!title.is_empty() && !artist.is_empty()).then_some((title, artist))
        })
}

fn lyric_text(text: &str) -> Option<&str> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    let mut lyric = line
        .strip_prefix("歌词：")
        .or_else(|| line.strip_prefix("歌词:"))
        .or_else(|| line.strip_prefix('♪'))
        .unwrap_or(line)
        .trim();
    while let Some((tag, rest)) = lyric
        .strip_prefix('[')
        .and_then(|line| line.split_once(']'))
    {
        let Some((minutes, seconds)) = tag.split_once(':') else {
            break;
        };
        if minutes.is_empty()
            || !minutes.bytes().all(|byte| byte.is_ascii_digit())
            || seconds
                .parse::<f32>()
                .ok()
                .is_none_or(|seconds| !(0.0..60.0).contains(&seconds))
        {
            break;
        }
        lyric = rest.trim();
    }
    (!lyric.is_empty()).then_some(lyric)
}

/// Separates track credits and one lyric line from the SMTC fields of known domestic players.
pub fn parse_domestic_lyric(
    source_app: &str,
    title: &str,
    artist: &str,
    subtitle: &str,
) -> (String, String, Option<String>) {
    let (title, artist, subtitle) = (title.trim(), artist.trim(), subtitle.trim());
    let source = source_app.to_ascii_lowercase();
    if !["cloudmusic", "qqmusic", "kugou", "kuwo"]
        .into_iter()
        .any(|name| source.contains(name))
    {
        return (title.into(), artist.into(), None);
    }

    let (title, title_lyric) = title.split_once('\n').unwrap_or((title, ""));
    let title = title.trim();
    let title_pair = track_pair(title);
    let subtitle_pair = track_pair(subtitle).filter(|&(track, credit)| {
        title.is_empty()
            || title == track
            || artist == credit
            || (artist.is_empty() && title_pair.is_none())
    });
    let artist_pair = track_pair(artist).filter(|&(track, _)| title.is_empty() || title == track);
    let (track, credit, lyric) = if let Some((track, credit)) = subtitle_pair {
        (track, credit, [title_lyric, title, artist])
    } else if let Some((track, credit)) = title_pair {
        (track, credit, [subtitle, title_lyric, artist])
    } else if let Some((track, credit)) = artist_pair {
        (track, credit, [subtitle, title_lyric, ""])
    } else {
        (title, artist, [subtitle, title_lyric, ""])
    };
    let lyric = lyric
        .into_iter()
        .filter_map(lyric_text)
        .find(|&line| line != track && line != credit && track_pair(line) != Some((track, credit)));
    (track.into(), credit.into(), lyric.map(str::to_owned))
}

struct WinRtApartment;

impl WinRtApartment {
    fn initialize() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED)? };
        Ok(Self)
    }
}

impl Drop for WinRtApartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() };
    }
}

fn await_winrt<T: RuntimeType + 'static>(
    operation: IAsyncOperation<T>,
    stopping: &AtomicBool,
) -> Result<T> {
    let worker = thread::current();
    operation.SetCompleted(&AsyncOperationCompletedHandler::new(move |_, _| {
        worker.unpark();
        Ok(())
    }))?;
    let deadline = Instant::now() + OPERATION_TIMEOUT;
    loop {
        if stopping.load(Ordering::Acquire) {
            let _ = operation.Cancel();
            return Err(E_ABORT.into());
        }
        if operation.Status()? != AsyncStatus::Started {
            return operation.GetResults();
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            let _ = operation.Cancel();
            return Err(Error::new(
                ERROR_TIMEOUT.to_hresult(),
                "SMTC operation timed out",
            ));
        }
        thread::park_timeout(remaining);
    }
}

fn optional<T>(value: Result<T>) -> Result<Option<T>> {
    match value {
        Ok(value) => Ok(Some(value)),
        Err(error) if error.code() == Error::empty().code() => Ok(None),
        Err(error) => Err(error),
    }
}

fn thumbnail_artwork(
    properties: &MediaProperties,
    stopping: &AtomicBool,
) -> Result<Option<(ArtworkBitmap, Option<[u8; 3]>)>> {
    let Some(thumbnail) = optional(properties.Thumbnail())? else {
        return Ok(None);
    };
    let stream = await_winrt(thumbnail.OpenReadAsync()?, stopping)?;
    let decoder = await_winrt(BitmapDecoder::CreateAsync(&stream)?, stopping)?;
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(ARTWORK_EDGE)?;
    transform.SetScaledHeight(ARTWORK_EDGE)?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    let mut pixels = await_winrt(
        decoder.GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::ColorManageToSRgb,
        )?,
        stopping,
    )?
    .DetachPixelData()?
    .to_vec();
    let accent = extract_dominant_rgb(&pixels);
    for pixel in pixels.chunks_exact_mut(4) {
        let alpha = u16::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = ((u16::from(*channel) * alpha + 127) / 255) as u8;
        }
    }
    Ok(Some((
        ArtworkBitmap {
            width: ARTWORK_EDGE,
            height: ARTWORK_EDGE,
            pixels,
        },
        accent,
    )))
}

#[derive(Clone)]
struct ControlCommand {
    transport: Transport,
    source: String,
    created: Instant,
    reply: SyncSender<Result<bool>>,
}

struct ControlWorker {
    sender: SyncSender<ControlCommand>,
}

impl ControlWorker {
    fn start(stopping: Arc<AtomicBool>) -> Option<Self> {
        let (sender, receiver) = mpsc::sync_channel::<ControlCommand>(8);
        crate::music::CONTROL.spawn(move || {
            let _apartment = WinRtApartment::initialize().ok();
            while let Ok(first) = receiver.recv() {
                if stopping.load(Ordering::Acquire) {
                    let _ = first.reply.try_send(Err(E_ABORT.into()));
                    break;
                }
                let mut batch = vec![first];
                while let Ok(next) = receiver.try_recv() {
                    batch.push(next);
                }
                let mut iter = batch.into_iter().peekable();
                while let Some(cmd) = iter.next() {
                    let superseded = iter.peek().is_some_and(|next| {
                        next.source == cmd.source
                            && matches!(
                                (cmd.transport, next.transport),
                                (Transport::Seek(_), Transport::Seek(_))
                                    | (Transport::SetVolume(_), Transport::SetVolume(_))
                            )
                    });
                    let outcome = if superseded || cmd.created.elapsed() > Duration::from_secs(5) {
                        Ok(false)
                    } else {
                        Ok(execute_transport(cmd.transport, &cmd.source, &stopping))
                    };
                    let _ = cmd.reply.try_send(outcome);
                }
            }
        })?;
        Some(Self { sender })
    }

    fn submit(&self, transport: Transport, source: String, reply: SyncSender<Result<bool>>) {
        let cmd = ControlCommand {
            transport,
            source,
            created: Instant::now(),
            reply,
        };
        if let Err(mpsc::TrySendError::Full(cmd) | mpsc::TrySendError::Disconnected(cmd)) =
            self.sender.try_send(cmd)
        {
            let _ = cmd.reply.try_send(Ok(false));
        }
    }
}

fn find_smtc_session(source: &str, stopping: &AtomicBool) -> Option<Session> {
    let manager = await_winrt(Manager::RequestAsync().ok()?, stopping).ok()?;
    if !source.is_empty() {
        if let Ok(sessions) = manager.GetSessions() {
            for session in sessions {
                if session
                    .SourceAppUserModelId()
                    .ok()
                    .is_some_and(|id| id.to_string_lossy().eq_ignore_ascii_case(source))
                {
                    return Some(session);
                }
            }
        }
    }
    optional(manager.GetCurrentSession()).ok().flatten()
}

fn execute_transport(transport: Transport, source: &str, stopping: &AtomicBool) -> bool {
    match transport {
        Transport::SetVolume(percent) => music_volume::set_volume(source, percent),
        Transport::SetMute(muted) => music_volume::set_mute(source, muted),
        Transport::Seek(seconds) => execute_seek(seconds, source, stopping),
        Transport::Toggle | Transport::Next | Transport::Prev => {
            if source.eq_ignore_ascii_case("bodian_pc.exe") {
                return bodian::control(transport);
            }
            if source.eq_ignore_ascii_case("kwmusic.exe") {
                return kuwo::control(transport);
            }
            let Some(session) = find_smtc_session(source, stopping) else {
                if source.eq_ignore_ascii_case("cloudmusic.exe") {
                    return netease_playback::control(transport);
                }
                return false;
            };
            let op = match transport {
                Transport::Toggle => session.TryTogglePlayPauseAsync(),
                Transport::Next => session.TrySkipNextAsync(),
                Transport::Prev => session.TrySkipPreviousAsync(),
                _ => unreachable!(),
            };
            op.and_then(|op| await_winrt(op, stopping)).unwrap_or(false)
        }
    }
}

fn execute_seek(seconds: f64, source: &str, stopping: &AtomicBool) -> bool {
    if !seconds.is_finite() || seconds < 0.0 {
        return false;
    }
    static LOCK: Mutex<()> = Mutex::new(());
    let Ok(_guard) = LOCK.lock() else {
        return false;
    };
    if source.eq_ignore_ascii_case("kwmusic.exe") {
        return kuwo::seek(seconds);
    }
    if matches!(source.to_ascii_lowercase().as_str(), "kugou" | "kugou.exe") {
        let native = kugou_control::seek(seconds);
        music_log::state(
            "酷狗跳转",
            if native {
                "本机接口可用"
            } else {
                "本机接口不可用，改用系统跳转"
            },
        );
        music_compat::set(
            "KuGou.exe",
            music_compat::Item::Seek,
            if native {
                music_compat::Support::Ok
            } else {
                music_compat::Support::Unavailable("本机跳转接口不可用（较旧版本），改用系统跳转".into())
            },
        );
        if native {
            return true;
        }
    }
    let session = find_smtc_session(source, stopping);
    if apple_music::is_source(source) {
        return session
            .as_ref()
            .is_some_and(|session| seek_apple(session, source, seconds, stopping));
    }
    let native_qq = is_qqmusic(source);
    let timeline = || -> Option<(f64, f64, i64)> {
        let tl = session.as_ref()?.GetTimelineProperties().ok()?;
        let start = tl.StartTime().ok().map(|t| t.Duration).unwrap_or(0);
        let pos = tl.Position().ok()?.Duration.saturating_sub(start) as f64 / 10_000_000.0;
        let end = tl.EndTime().ok()?.Duration.saturating_sub(start) as f64 / 10_000_000.0;
        Some((pos, end, start))
    };
    let (_, duration, start_ticks) = timeline().unwrap_or((0.0, 0.0, 0));
    let target = if duration > 0.0 {
        seconds.min(duration)
    } else {
        seconds
    };
    let enabled = session
        .as_ref()
        .and_then(|s| s.GetPlaybackInfo().ok())
        .and_then(|i| i.Controls().ok())
        .and_then(|c| c.IsPlaybackPositionEnabled().ok())
        .unwrap_or(false);
    let paused_qq = native_qq
        && session
            .as_ref()
            .and_then(|s| s.GetPlaybackInfo().ok())
            .and_then(|info| info.PlaybackStatus().ok())
            .is_some_and(|status| status != PlaybackStatus::Playing);
    let accepted = (!native_qq || enabled)
        && session
            .as_ref()
            .and_then(|s| {
                s.TryChangePlaybackPositionAsync(
                    start_ticks.saturating_add((target * 10_000_000.0) as i64),
                )
                .and_then(|op| await_winrt(op, stopping))
                .ok()
            })
            == Some(true);
    if !native_qq {
        return accepted;
    }
    // QQ 音乐三级跳转：SMTC → 新版 /seekto 命令 → 旧版 UIA 进度条点击，每级回读位置确认。
    for stage in 0..3 {
        match stage {
            0 => {
                if !accepted {
                    continue;
                }
            }
            1 => {
                if !qq_seek_command(target) {
                    continue;
                }
            }
            _ => {
                if !player_seek::seek(source, target, duration) {
                    return false;
                }
            }
        }
        let start = Instant::now();
        let timeout = match stage {
            0 => Duration::from_millis(600),
            1 => Duration::from_secs(3),
            _ => Duration::from_secs(2),
        };
        let mut pause_requested = false;
        while start.elapsed() < timeout && !stopping.load(Ordering::Acquire) {
            thread::sleep(Duration::from_millis(100));
            if timeline().is_some_and(|(current, total, _)| {
                (total - duration).abs() < 1.5
                    && seek_arrived(current, target, start.elapsed().as_secs_f64())
            }) {
                if paused_qq
                    && session
                        .as_ref()
                        .and_then(|s| s.GetPlaybackInfo().ok())
                        .and_then(|i| i.PlaybackStatus().ok())
                        == Some(PlaybackStatus::Playing)
                {
                    if !pause_requested {
                        if session
                            .as_ref()
                            .and_then(|s| {
                                s.TryTogglePlayPauseAsync()
                                    .and_then(|op| await_winrt(op, stopping))
                                    .ok()
                            })
                            != Some(true)
                        {
                            return false;
                        }
                        pause_requested = true;
                    }
                    continue;
                }
                return true;
            }
        }
    }
    false
}

fn seek_apple(session: &Session, source: &str, seconds: f64, stopping: &AtomicBool) -> bool {
    let status = || session.GetPlaybackInfo().ok()?.PlaybackStatus().ok();
    let Some(before) = status() else {
        return false;
    };
    let paused = before != PlaybackStatus::Playing;
    let Some(duration) = session
        .GetTimelineProperties()
        .ok()
        .and_then(|tl| tl.EndTime().ok())
        .map(|time| time.Duration as f64 / 10_000_000.0)
    else {
        return false;
    };
    if duration <= 0.0 {
        return false;
    }
    let target = seconds.min(duration);
    let wait = |timeout: Duration, ready: &dyn Fn() -> bool| {
        let start = Instant::now();
        loop {
            if stopping.load(Ordering::Acquire) {
                return false;
            }
            if ready() {
                return true;
            }
            if start.elapsed() >= timeout {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
        }
    };
    let success = (|| {
        if paused
            && (session
                .TryPlayAsync()
                .and_then(|op| await_winrt(op, stopping))
                .ok()
                != Some(true)
                || !wait(Duration::from_secs(2), &|| {
                    status() == Some(PlaybackStatus::Playing)
                }))
        {
            return false;
        }
        for attempt in 0..2 {
            if !player_seek::seek(source, target, duration) {
                return false;
            }
            let start = Instant::now();
            let timeout = if attempt == 0 {
                Duration::from_millis(500)
            } else {
                Duration::from_secs(2)
            };
            if wait(timeout, &|| {
                session.GetTimelineProperties().ok().is_some_and(|tl| {
                    tl.EndTime().ok().is_some_and(|total| {
                        (total.Duration as f64 / 10_000_000.0 - duration).abs() < 1.5
                    }) && tl.Position().ok().is_some_and(|position| {
                        seek_arrived(
                            position.Duration as f64 / 10_000_000.0,
                            target,
                            start.elapsed().as_secs_f64(),
                        )
                    })
                })
            }) {
                return true;
            }
        }
        false
    })();
    if paused {
        let mut accepted = session
            .TryPauseAsync()
            .and_then(|op| await_winrt(op, stopping))
            .ok()
            == Some(true);
        let start = Instant::now();
        let mut paused_at = None;
        let mut seen_pause = false;
        let mut retried = false;
        while start.elapsed() < Duration::from_secs(3) && !stopping.load(Ordering::Acquire) {
            let current = status();
            if current == Some(PlaybackStatus::Paused) {
                seen_pause = true;
                let since = paused_at.get_or_insert_with(Instant::now);
                if since.elapsed() >= Duration::from_millis(500) {
                    return success && accepted;
                }
            } else {
                paused_at = None;
                if current == Some(PlaybackStatus::Playing) && seen_pause && !retried {
                    accepted &= session
                        .TryPauseAsync()
                        .and_then(|op| await_winrt(op, stopping))
                        .ok()
                        == Some(true);
                    retried = true;
                }
            }
            thread::sleep(Duration::from_millis(100));
        }
        return false;
    }
    success
}

enum Message {
    Changed,
    SetSource(String),
    Control(Transport, Option<String>, SyncSender<Result<bool>>),
    Stop,
}

struct Updates {
    pending: AtomicU8,
    sender: Sender<Message>,
}

impl Updates {
    fn mark(&self, flag: u8) {
        if self.pending.fetch_or(flag, Ordering::AcqRel) == 0 {
            let _ = self.sender.send(Message::Changed);
        }
    }
}

struct WatchedSession {
    session: Session,
    media_token: Option<EventRegistrationToken>,
    playback_token: Option<EventRegistrationToken>,
    timeline_token: Option<EventRegistrationToken>,
}

impl WatchedSession {
    fn new(session: Session, updates: &Arc<Updates>, watch_timeline: bool) -> Result<Self> {
        let mut watched = Self {
            session,
            media_token: None,
            playback_token: None,
            timeline_token: None,
        };
        let media = Arc::clone(updates);
        watched.media_token = Some(watched.session.MediaPropertiesChanged(
            &TypedEventHandler::<Session, MediaPropertiesChangedEventArgs>::new(move |_, _| {
                media.mark(METADATA);
                Ok(())
            }),
        )?);
        let playback = Arc::clone(updates);
        watched.playback_token =
            Some(watched.session.PlaybackInfoChanged(&TypedEventHandler::<
                Session,
                PlaybackInfoChangedEventArgs,
            >::new(move |_, _| {
                playback.mark(PLAYBACK);
                Ok(())
            }))?);
        if watch_timeline {
            let timeline = Arc::clone(updates);
            watched.timeline_token = watched
                .session
                .TimelinePropertiesChanged(&TypedEventHandler::<
                    Session,
                    TimelinePropertiesChangedEventArgs,
                >::new(move |_, _| {
                    timeline.mark(TIMELINE);
                    Ok(())
                }))
                .ok();
        }
        Ok(watched)
    }
}

impl Drop for WatchedSession {
    fn drop(&mut self) {
        if let Some(token) = self.media_token {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback_token {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
        if let Some(token) = self.timeline_token {
            let _ = self.session.RemoveTimelinePropertiesChanged(token);
        }
    }
}

#[derive(Default)]
struct CachedThumb {
    key: String,
    artwork: Option<Arc<ArtworkBitmap>>,
    accent_rgb: Option<[u8; 3]>,
    next_poll: Option<Instant>,
    unchanged: u8,
}

impl CachedThumb {
    fn read(
        &mut self,
        key: String,
        session: &Session,
        title: &str,
        stopping: &AtomicBool,
    ) -> (Option<Arc<ArtworkBitmap>>, Option<[u8; 3]>) {
        let now = Instant::now();
        if self.key != key {
            self.key = key;
            self.artwork = None;
            self.accent_rgb = None;
            self.next_poll = None;
            self.unchanged = 0;
        }
        if self.next_poll.is_none_or(|at| now >= at) {
            if let Ok(props) = session
                .TryGetMediaPropertiesAsync()
                .and_then(|op| await_winrt(op, stopping))
            {
                let current_title = props.Title().map(|t| t.to_string_lossy()).unwrap_or_default();
                let source = session
                    .SourceAppUserModelId()
                    .map(|s| s.to_string_lossy())
                    .unwrap_or_default();
                let (parsed_title, _, _) = parse_domestic_lyric(
                    &source,
                    &current_title,
                    &props.Artist().map(|a| a.to_string_lossy()).unwrap_or_default(),
                    &props
                        .Subtitle()
                        .map(|s| s.to_string_lossy())
                        .unwrap_or_default(),
                );
                if parsed_title == title || current_title.trim() == title {
                    if let Ok(Some((bitmap, accent))) = thumbnail_artwork(&props, stopping) {
                        if self.artwork.as_deref() == Some(&bitmap) {
                            self.unchanged = self.unchanged.saturating_add(1);
                        } else {
                            self.unchanged = 0;
                            self.artwork = Some(Arc::new(bitmap));
                            self.accent_rgb = accent;
                        }
                    }
                }
            }
            let interval = match (&self.artwork, self.unchanged) {
                (None, _) => 500,
                (Some(_), 0..=2) => 2000,
                (Some(_), _) => 30_000,
            };
            self.next_poll = Some(now + Duration::from_millis(interval));
        }
        (self.artwork.clone(), self.accent_rgb)
    }
}

struct Watcher {
    manager: Manager,
    current_token: EventRegistrationToken,
    sessions_token: Option<EventRegistrationToken>,
    updates: Arc<Updates>,
    sessions: Vec<WatchedSession>,
    kugou: kugou_metadata::Cache,
    thumb: CachedThumb,
    netease: netease_playback::Reader,
    bodian: bodian::Reader,
    kuwo: kuwo::Reader,
    cover_search: cover_search::CoverSearch,
    volume: music_volume::Reader,
    playback_clock: PlaybackClock,
    qq: qq::Reader,
    memory: MediaMemory,
    gaps: music_gaps::Tracker,
    source_filter: String,
    selected_source: String,
    media: Option<MediaSessionInfo>,
    published_media: Option<Option<MediaSessionInfo>>,
    progress: Option<MediaProgress>,
    published_progress: Option<Option<MediaProgress>>,
    watch_timeline: bool,
    controls: Option<ControlWorker>,
}

impl Watcher {
    fn new(
        updates: Arc<Updates>,
        stopping: &Arc<AtomicBool>,
        watch_timeline: bool,
    ) -> Result<Self> {
        let manager = await_winrt(Manager::RequestAsync()?, stopping)?;
        let changed = Arc::clone(&updates);
        let current_token = manager.CurrentSessionChanged(&TypedEventHandler::<
            Manager,
            CurrentSessionChangedEventArgs,
        >::new(move |_, _| {
            changed.mark(CURRENT);
            Ok(())
        }))?;
        let changed_sessions = Arc::clone(&updates);
        let sessions_token = manager
            .SessionsChanged(&TypedEventHandler::<Manager, SessionsChangedEventArgs>::new(
                move |_, _| {
                    changed_sessions.mark(CURRENT);
                    Ok(())
                },
            ))
            .ok();
        let controls = ControlWorker::start(Arc::clone(stopping));
        Ok(Self {
            manager,
            current_token,
            sessions_token,
            updates,
            sessions: Vec::new(),
            kugou: kugou_metadata::Cache::default(),
            thumb: CachedThumb::default(),
            netease: netease_playback::Reader::default(),
            bodian: bodian::Reader::default(),
            kuwo: kuwo::Reader::default(),
            cover_search: cover_search::CoverSearch::default(),
            volume: music_volume::Reader::default(),
            playback_clock: PlaybackClock::default(),
            qq: qq::Reader::default(),
            memory: MediaMemory::default(),
            gaps: music_gaps::Tracker::default(),
            source_filter: "system".into(),
            selected_source: String::new(),
            media: None,
            published_media: None,
            progress: None,
            published_progress: None,
            watch_timeline,
            controls,
        })
    }

    fn sync_sessions(&mut self) -> Vec<Session> {
        let current = optional(self.manager.GetCurrentSession()).ok().flatten();
        let mut active = current.into_iter().collect::<Vec<_>>();
        if let Ok(all) = self.manager.GetSessions() {
            for session in all {
                if !active.contains(&session) {
                    active.push(session);
                }
            }
        }
        self.sessions
            .retain(|watched| active.contains(&watched.session));
        for session in &active {
            if !self
                .sessions
                .iter()
                .any(|watched| &watched.session == session)
            {
                if let Ok(watched) =
                    WatchedSession::new(session.clone(), &self.updates, self.watch_timeline)
                {
                    self.sessions.push(watched);
                }
            }
        }
        active
    }

    fn read_smtc_session(&mut self, session: &Session, stopping: &AtomicBool) -> Option<NowPlaying> {
        let props = await_winrt(session.TryGetMediaPropertiesAsync().ok()?, stopping).ok()?;
        let source = session.SourceAppUserModelId().ok()?.to_string_lossy();
        let raw_title = props.Title().ok()?.to_string_lossy();
        let raw_artist = props.Artist().ok()?.to_string_lossy();
        let raw_subtitle = props
            .Subtitle()
            .unwrap_or_default()
            .to_string_lossy();
        let (title, mut artist, lyric) =
            parse_domestic_lyric(&source, &raw_title, &raw_artist, &raw_subtitle);
        if title.is_empty() {
            return None;
        }
        let mut album = props.AlbumTitle().ok()?.to_string_lossy();
        if apple_music::is_source(&source) {
            (artist, album) = apple_music::metadata(artist, album);
        }

        let mut playing = false;
        let mut can_seek = false;
        let mut playback_type = props.PlaybackType().ok().and_then(|kind| kind.Value().ok());
        if let Ok(info) = session.GetPlaybackInfo() {
            let info_type = info.PlaybackType().ok().and_then(|kind| kind.Value().ok());
            if playback_type.is_none() || info_type.is_some_and(|kind| kind.0 == 2) {
                playback_type = info_type;
            }
            if let Ok(status) = info.PlaybackStatus() {
                playing = status == PlaybackStatus::Playing;
            }
            can_seek = info
                .Controls()
                .and_then(|controls| controls.IsPlaybackPositionEnabled())
                .unwrap_or(false);
        }

        let mut position = 0.0;
        let mut duration = 0.0;
        let mut sampled_at = None;
        let mut event_time_ms = None;
        if let Ok(tl) = session.GetTimelineProperties() {
            event_time_ms = tl
                .LastUpdatedTime()
                .ok()
                .and_then(|at| at.UniversalTime.checked_sub(116_444_736_000_000_000))
                .filter(|at| *at > 0)
                .map(|at| at as u64 / 10_000);
            sampled_at = Some(Instant::now());
            let start = tl.StartTime().ok().map(|t| t.Duration).unwrap_or(0);
            if let Ok(p) = tl.Position() {
                position = p.Duration.saturating_sub(start) as f64 / 10_000_000.0;
            }
            if playing {
                if let Ok(at) = tl.LastUpdatedTime() {
                    if at.UniversalTime > 0 {
                        const WINDOWS_TO_UNIX_SECONDS: f64 = 11_644_473_600.0;
                        if let Ok(unix_now) = std::time::UNIX_EPOCH.elapsed() {
                            let lag = unix_now.as_secs_f64() + WINDOWS_TO_UNIX_SECONDS
                                - at.UniversalTime as f64 / 1e7;
                            if (0.0..86_400.0).contains(&lag) {
                                position += lag;
                            }
                        }
                    }
                }
            }
            if let Ok(e) = tl.EndTime() {
                duration = e.Duration.saturating_sub(start) as f64 / 10_000_000.0;
            }
        }

        let mut has_position = position > 0.0 || duration > 0.0 || event_time_ms.is_some();
        if source.eq_ignore_ascii_case("cloudmusic.exe") && duration <= 0.0 {
            if let Some((current, total)) = netease_timeline::timeline(playing) {
                position = current;
                if total > 0.0 {
                    duration = total;
                }
                sampled_at = Some(Instant::now());
                has_position = true;
            }
        }
        if source.to_ascii_lowercase().contains("kugou") {
            if let Some((singer, total)) = self.kugou.get(&title, &artist, duration <= 0.0) {
                artist = singer;
                if duration <= 0.0 {
                    duration = total;
                }
            }
            if let Some(current) = netease_timeline::kugou_position(playing) {
                position = current;
                sampled_at = Some(Instant::now());
                has_position = true;
            }
        }
        if !has_position {
            sampled_at = None;
        }
        let playback_type = match playback_type.map(|kind| kind.0) {
            Some(1) => MediaKind::Music,
            Some(2) => MediaKind::Video,
            _ => MediaKind::Unknown,
        };
        Some(NowPlaying {
            title,
            artist,
            album,
            lyric,
            source,
            song_id: None,
            playing,
            can_seek,
            position,
            sampled_at,
            event_time_ms,
            duration,
            artwork: None,
            accent_rgb: None,
            playback_type,
            volume: None,
        })
    }

    fn poll_all(&mut self, stopping: &AtomicBool) {
        let active_sessions = self.sync_sessions();
        let best_smtc = active_sessions
            .into_iter()
            .filter_map(|session| {
                let media = self.read_smtc_session(&session, stopping)?;
                if !lumi_core::config::Visualizer::source_matches_app(
                    &self.source_filter,
                    &media.source,
                ) {
                    return None;
                }
                Some((session, media))
            })
            .min_by_key(|(_, media)| media_rank(media));

        let system = best_smtc.map(|(session, mut media)| {
            music_log::player(&media.source);
            let key = format!(
                "{}|{}|{}|{}",
                media.source, media.title, media.artist, media.album
            );
            let (artwork, accent) = self.thumb.read(key, &session, &media.title, stopping);
            media.artwork = artwork;
            media.accent_rgb = accent;
            media
        });

        let native = self
            .netease
            .poll()
            .into_iter()
            .chain(self.bodian.poll())
            .chain(self.kuwo.poll())
            .filter(|media| {
                lumi_core::config::Visualizer::source_matches_app(
                    &self.source_filter,
                    &media.source,
                )
            })
            .min_by_key(media_rank);
        let native_pending = self.netease.pending();

        let mut np = choose_media_for_source(system, native, &self.selected_source, native_pending)
            .unwrap_or_default();
        let now = Instant::now();
        if self.watch_timeline
            && np.is_music()
            && (is_qqmusic(&np.source) || np.source.eq_ignore_ascii_case("cloudmusic.exe"))
        {
            self.qq.update(&mut np);
        } else {
            self.qq = qq::Reader::default();
        }
        self.memory.update(&mut np, now);
        if !np.source.is_empty() {
            music_log::player(&np.source);
            self.selected_source = np.source.clone();
        }
        np.volume = self.volume.poll(&np.source);
        self.netease.fill_artwork(&mut np);
        if np.artwork.is_none() {
            if let Some((art, accent)) = self.cover_search.fill(&np, now) {
                np.artwork = Some(art);
                np.accent_rgb = accent;
            }
        }
        self.playback_clock.update(&mut np);
        if let Some(line) = self.gaps.observe(&np, now) {
            music_gaps::record(&line, &np.source);
        }

        self.media = np.to_session_info();
        self.progress = if self.watch_timeline {
            np.to_progress()
        } else {
            None
        };
    }

    fn publish(&mut self, callback: &mut impl FnMut(LumiEvent)) {
        if self.published_media.as_ref() != Some(&self.media) {
            self.published_media = Some(self.media.clone());
            callback(LumiEvent::MediaUpdated(self.media.clone()));
        }
        if self.watch_timeline && self.published_progress.as_ref() != Some(&self.progress) {
            self.published_progress = Some(self.progress);
            callback(LumiEvent::MediaProgressUpdated(self.progress));
        }
    }

    fn poll_interval(&self) -> Duration {
        let Some(media) = &self.media else {
            return Duration::from_millis(1000);
        };
        let memory_player = matches!(
            media.source_app.to_ascii_lowercase().as_str(),
            "kugou" | "kugou.exe" | "cloudmusic.exe" | "bodian_pc.exe" | "kwmusic.exe"
        );
        if media.is_playing && (memory_player || media.artwork.is_none() || is_qqmusic(&media.source_app)) {
            Duration::from_millis(250)
        } else if media.is_playing {
            Duration::from_millis(500)
        } else {
            Duration::from_millis(1000)
        }
    }

    fn run(
        &mut self,
        messages: Receiver<Message>,
        stopping: &AtomicBool,
        mut callback: impl FnMut(LumiEvent),
        watch_indicators: bool,
    ) {
        let mut indicators = watch_indicators.then(IndicatorMonitor::new);
        let mut next_indicator = Instant::now();
        let mut next_media = Instant::now();
        self.updates.mark(CURRENT);

        while !stopping.load(Ordering::Acquire) {
            let now = Instant::now();
            if let Some(indicators) = &mut indicators {
                if now >= next_indicator {
                    indicators.poll(&mut callback);
                    next_indicator = now + SAMPLE_INTERVAL;
                }
            }
            if now >= next_media {
                self.poll_all(stopping);
                if !stopping.load(Ordering::Acquire) {
                    self.publish(&mut callback);
                }
                next_media = Instant::now() + self.poll_interval();
            }

            let wake_at = if indicators.is_some() {
                next_indicator.min(next_media)
            } else {
                next_media
            };
            let wait = wake_at.saturating_duration_since(Instant::now());
            let message = match messages.recv_timeout(wait) {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            };
            match message {
                Message::Changed => {
                    let _ = self.updates.pending.swap(0, Ordering::AcqRel);
                    self.poll_all(stopping);
                    if !stopping.load(Ordering::Acquire) {
                        self.publish(&mut callback);
                    }
                    next_media = Instant::now() + self.poll_interval();
                }
                Message::SetSource(source) => {
                    if self.source_filter != source {
                        self.source_filter = source;
                        if !self.selected_source.is_empty()
                            && !lumi_core::config::Visualizer::source_matches_app(
                                &self.source_filter,
                                &self.selected_source,
                            )
                        {
                            self.selected_source.clear();
                            self.memory = MediaMemory::default();
                        }
                        self.poll_all(stopping);
                        if !stopping.load(Ordering::Acquire) {
                            self.publish(&mut callback);
                        }
                        next_media = Instant::now() + self.poll_interval();
                    }
                }
                Message::Control(transport, source_override, reply) => {
                    let source = source_override.unwrap_or_else(|| {
                        self.media
                            .as_ref()
                            .map(|m| m.source_app.clone())
                            .unwrap_or_else(|| self.selected_source.clone())
                    });
                    if matches!(transport, Transport::SetVolume(_) | Transport::SetMute(_)) {
                        self.volume.invalidate();
                    }
                    if let Some(controls) = &self.controls {
                        controls.submit(transport, source, reply);
                    } else {
                        let _ = reply.send(Ok(execute_transport(transport, &source, stopping)));
                    }
                    // 控制命令发出后尽快回读状态。
                    next_media = Instant::now() + Duration::from_millis(120);
                }
                Message::Stop => break,
            }
        }
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.manager.RemoveCurrentSessionChanged(self.current_token);
        if let Some(token) = self.sessions_token {
            let _ = self.manager.RemoveSessionsChanged(token);
        }
    }
}

/// Watches all SMTC sessions plus native domestic player adapters on a background WinRT apartment.
pub struct SmtcMonitor {
    sender: Sender<Message>,
    stopping: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl SmtcMonitor {
    pub fn new(callback: impl FnMut(LumiEvent) + Send + 'static) -> Result<Self> {
        Self::start(callback, false, false)
    }

    /// Runs the system indicator sampler on the same worker as the media watcher.
    pub fn with_indicators(callback: impl FnMut(LumiEvent) + Send + 'static) -> Result<Self> {
        Self::for_island(callback, true)
    }

    pub fn for_island(
        callback: impl FnMut(LumiEvent) + Send + 'static,
        watch_indicators: bool,
    ) -> Result<Self> {
        Self::start(callback, watch_indicators, true)
    }

    fn start(
        callback: impl FnMut(LumiEvent) + Send + 'static,
        watch_indicators: bool,
        watch_timeline: bool,
    ) -> Result<Self> {
        let (sender, messages) = mpsc::channel();
        let (ready, initialized) = mpsc::sync_channel(1);
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stop = Arc::clone(&stopping);
        let updates = Arc::new(Updates {
            pending: AtomicU8::new(0),
            sender: sender.clone(),
        });
        let worker = thread::Builder::new()
            .name("aether-smtc".into())
            .spawn(move || {
                let startup: Result<_> = (|| {
                    let apartment = WinRtApartment::initialize()?;
                    let watcher = Watcher::new(updates, &worker_stop, watch_timeline)?;
                    Ok((apartment, watcher))
                })();
                match startup {
                    Ok((_apartment, mut watcher)) => {
                        if ready.send(Ok(())).is_ok() {
                            watcher.run(messages, &worker_stop, callback, watch_indicators);
                        }
                    }
                    Err(error) => {
                        let _ = ready.send(Err(error));
                    }
                }
            })?;
        let monitor = Self {
            sender,
            stopping,
            worker: Some(worker),
        };
        initialized
            .recv()
            .map_err(|_| Error::new(E_FAIL, "SMTC worker exited during startup"))??;
        Ok(monitor)
    }

    /// Syncs the allowed media source filter (`Visualizer::source`) to the SMTC watcher.
    pub fn set_source(&self, source: impl Into<String>) {
        let _ = self.sender.send(Message::SetSource(source.into()));
    }

    /// Queues play/pause. The reply reports whether the active player accepted it.
    pub fn toggle_play_pause(&self) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::Toggle, None)
    }

    /// Queues a skip to the next track and returns the player's result.
    pub fn next_track(&self) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::Next, None)
    }

    /// Queues a skip to the previous track and returns the player's result.
    pub fn previous_track(&self) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::Prev, None)
    }

    /// Seeks to a position measured in seconds from the start of the media.
    pub fn seek(&self, position_secs: f64) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::Seek(position_secs), None)
    }

    /// Sets the active player's per-app mixer volume (0..=100).
    pub fn set_player_volume(&self, percent: u32) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::SetVolume(percent.min(100)), None)
    }

    /// Sets the active player's per-app mixer mute state.
    pub fn set_player_mute(&self, muted: bool) -> Result<Receiver<Result<bool>>> {
        self.control(Transport::SetMute(muted), None)
    }

    fn control(
        &self,
        transport: Transport,
        source: Option<String>,
    ) -> Result<Receiver<Result<bool>>> {
        let (reply, result) = mpsc::sync_channel(1);
        self.sender
            .send(Message::Control(transport, source, reply))
            .map_err(|_| Error::new(E_ABORT, "SMTC worker has stopped"))?;
        Ok(result)
    }
}

impl Drop for SmtcMonitor {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let _ = self.sender.send(Message::Stop);
        if let Some(worker) = self.worker.take() {
            worker.thread().unpark();
            if worker.thread().id() != thread::current().id() {
                let _ = worker.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vibrant_accent_beats_a_neutral_background() {
        let mut pixels = [16, 16, 16, 255, 120, 120, 120, 255, 252, 252, 252, 255].repeat(20);
        pixels.extend_from_slice(&[40, 80, 230, 255, 42, 83, 228, 255, 255, 0, 0, 10]);

        assert_eq!(extract_dominant_rgb(&pixels), Some([229, 81, 41]));
    }

    #[test]
    fn neutral_artwork_falls_back_to_mean_and_empty_artwork_has_no_accent() {
        assert_eq!(
            extract_dominant_rgb(&[32, 32, 32, 255, 96, 96, 96, 255]),
            Some([64, 64, 64])
        );
        assert_eq!(extract_dominant_rgb(&[]), None);
        assert_eq!(
            extract_dominant_rgb(&[255, 0, 0, 0, 0, 255, 0, 16, 17]),
            None
        );
    }

    #[test]
    fn netease_extracts_combined_credits_and_the_first_lrc_line() {
        assert_eq!(
            parse_domestic_lyric(
                "CloudMusic.exe",
                "晴天 - 周杰伦",
                "",
                "[01:03.25]灯影落在旧窗台\n夜风吹过石板路",
            ),
            (
                "晴天".into(),
                "周杰伦".into(),
                Some("灯影落在旧窗台".into())
            )
        );
    }

    #[test]
    fn qq_music_recovers_track_credits_from_subtitle() {
        assert_eq!(
            parse_domestic_lyric(
                "Tencent.QQMusic",
                "灯影落在旧窗台",
                "周杰伦",
                "晴天 – 周杰伦"
            ),
            (
                "晴天".into(),
                "周杰伦".into(),
                Some("灯影落在旧窗台".into())
            )
        );
    }

    #[test]
    fn kugou_and_kuwo_recover_shifted_fields() {
        assert_eq!(
            parse_domestic_lyric("KuGou.exe", "晴天 - 周杰伦", "歌词：灯影落在旧窗台", ""),
            (
                "晴天".into(),
                "周杰伦".into(),
                Some("灯影落在旧窗台".into())
            )
        );
        assert_eq!(
            parse_domestic_lyric("KuwoMusic", "晴天\n♪ 灯影落在旧窗台", "晴天 - 周杰伦", ""),
            (
                "晴天".into(),
                "周杰伦".into(),
                Some("灯影落在旧窗台".into())
            )
        );
    }

    #[test]
    fn standard_players_keep_original_tags_and_domestic_credits_are_not_lyrics() {
        assert_eq!(
            parse_domestic_lyric("Spotify.exe", "Song - Live", "Singer", "Deluxe Edition"),
            ("Song - Live".into(), "Singer".into(), None)
        );
        assert_eq!(
            parse_domestic_lyric("qqmusic.exe", "晴天", "周杰伦", "晴天 - 周杰伦"),
            ("晴天".into(), "周杰伦".into(), None)
        );
    }
}
