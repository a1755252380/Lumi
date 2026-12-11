//! 音乐识别缺口记录：一首歌播放一段时间后，歌手、时长、封面、类型等仍缺哪一样，就在
//! `diagnostics/music-gaps.log` 记一行（每首歌最多一行，信息齐全的歌不记）。
use std::time::{Duration, Instant};

use super::{MediaKind, NowPlaying};

pub(crate) const SETTLE: Duration = Duration::from_secs(15);

pub(crate) fn origin(media: &NowPlaying) -> &'static str {
    if media.song_id.is_some() {
        "播放器本地记录"
    } else {
        "系统媒体会话"
    }
}

fn looks_like_program(title: &str) -> bool {
    let lower = title.to_lowercase();
    ["电台", "广播", "fm", "radio", "podcast", "播客", "节目", "dj", "有声"]
        .iter()
        .any(|word| lower.contains(word))
}

pub(crate) fn gaps(media: &NowPlaying) -> Vec<&'static str> {
    let mut gaps = Vec::new();
    if media.artist.trim().is_empty() {
        gaps.push("歌手");
    }
    if media.duration <= 0.0 {
        gaps.push("时长");
    }
    if media.artwork.is_none() {
        gaps.push("封面");
    }
    if media.kind() != MediaKind::Music {
        gaps.push(if media.playback_type == MediaKind::Video {
            "类型为视频"
        } else {
            "类型未标明"
        });
    }
    if media.sampled_at.is_none() {
        gaps.push("进度");
    }
    if looks_like_program(&media.title) {
        gaps.push("标题疑似节目名");
    }
    gaps
}

#[derive(Default)]
pub(crate) struct Tracker {
    key: String,
    since: Option<Instant>,
    done: bool,
}

impl Tracker {
    pub(crate) fn observe(&mut self, media: &NowPlaying, now: Instant) -> Option<String> {
        if media.title.is_empty() {
            *self = Self::default();
            return None;
        }
        let key = format!(
            "{}|{}|{}|{:?}",
            media.source, media.title, media.artist, media.song_id
        );
        if key != self.key {
            *self = Self {
                key,
                since: Some(now),
                done: false,
            };
            return None;
        }
        if self.done
            || !media.playing
            || self.since.is_none_or(|since| now.duration_since(since) < SETTLE)
        {
            return None;
        }
        self.done = true;
        let gaps = gaps(media);
        if gaps.is_empty() {
            return None;
        }
        if !media.is_music() {
            return Some(format!(
                "{} · 来源 {} · 缺 {}",
                media.source,
                origin(media),
                gaps.join("、")
            ));
        }
        let id = media
            .song_id
            .map(|id| format!(" ID={id}"))
            .unwrap_or_default();
        Some(format!(
            "{} · {} - {}{id} · 来源 {} · 缺 {}",
            media.source,
            media.title,
            if media.artist.is_empty() {
                "（无歌手）"
            } else {
                &media.artist
            },
            origin(media),
            gaps.join("、")
        ))
    }
}

pub(crate) fn record(line: &str, source: &str) {
    if cfg!(test) {
        return;
    }
    let version = super::music_log::player_exe(source)
        .and_then(|exe| {
            let pid = *super::player_process::pids_named(exe).first()?;
            Some(format!(
                " · {exe} {}",
                super::music_log::file_version(&super::player_process::image_path(pid)?)
            ))
        })
        .unwrap_or_default();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    super::append_log(
        &lumi_core::config::AppConfig::data_dir().join("diagnostics"),
        "music-gaps.log",
        &format!("{now} {line}{version}\n"),
    );
}
