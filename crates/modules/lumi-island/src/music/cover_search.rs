//! 封面兜底：播放器没给封面（系统缩略图缺失、电台 / FM 等模式）时，按歌名和歌手在线找一张。
//! 与播放器、播放模式无关；只在等过一会儿仍没有封面时才请求，每首歌最多请求两次。
use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

use super::{CoverArt, NowPlaying};

const WAIT: Duration = Duration::from_secs(4);
const RETRY: Duration = Duration::from_secs(30);

type Found = Option<CoverArt>;

#[derive(Default)]
pub struct CoverSearch {
    key: String,
    missing_since: Option<Instant>,
    image: Found,
    attempts: usize,
    retry_at: Option<Instant>,
    pending: Option<mpsc::Receiver<Found>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl CoverSearch {
    pub fn fill(&mut self, media: &NowPlaying, now: Instant) -> Found {
        self.fill_with(media, now, search)
    }

    pub fn fill_with(
        &mut self,
        media: &NowPlaying,
        now: Instant,
        load: impl FnOnce(String, String, f64) -> Found + Send + 'static,
    ) -> Found {
        if media.artwork.is_some() || !media.is_music() {
            return None;
        }
        let key = format!("{}|{}", media.title, media.artist);
        if key != self.key {
            *self = Self {
                key,
                missing_since: Some(now),
                worker: self.worker.take(),
                ..Default::default()
            };
        }
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(image) => {
                    self.pending = None;
                    if image.is_some() {
                        self.image = image;
                    } else {
                        self.retry_at = Some(now + RETRY);
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => self.pending = None,
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let waited = self
            .missing_since
            .is_some_and(|since| now.duration_since(since) >= WAIT);
        let due = self.attempts == 0
            || (self.attempts < 2 && self.retry_at.is_some_and(|at| now >= at));
        if self.image.is_none()
            && self.pending.is_none()
            && waited
            && due
            && self.worker.as_ref().is_none_or(|w| w.is_finished())
        {
            let (sender, receiver) = mpsc::channel();
            let (title, artist, duration) =
                (media.title.clone(), media.artist.clone(), media.duration);
            self.worker = super::COVER.spawn(move || {
                let _ = sender.send(load(title, artist, duration));
            });
            if self.worker.is_some() {
                self.attempts += 1;
                self.retry_at = None;
                self.pending = Some(receiver);
            }
        }
        self.image.clone()
    }
}

pub fn pick(
    songs: &[serde_json::Value],
    title: &str,
    artist: &str,
    duration: f64,
) -> Option<String> {
    songs.iter().find_map(|song| {
        let name = song.get("name")?.as_str()?;
        let singers = song
            .get("ar")
            .or_else(|| song.get("artists"))?
            .as_array()?
            .iter()
            .filter_map(|a| a.get("name")?.as_str())
            .collect::<Vec<_>>()
            .join("/");
        let length = song
            .get("dt")
            .or_else(|| song.get("duration"))
            .and_then(|v| v.as_f64())
            .unwrap_or_default()
            / 1000.0;
        let matched = if artist.trim().is_empty() {
            duration > 0.0
                && (length - duration).abs() <= 3.0
                && crate::lyrics::same_song(title, "", name, "")
        } else {
            crate::lyrics::same_song(title, artist, name, &singers)
                && (duration <= 0.0
                    || length <= 0.0
                    || (length - duration).abs() <= (duration * 0.03).max(10.0))
        };
        if !matched {
            return None;
        }
        song.pointer("/al/picUrl")
            .or_else(|| song.pointer("/album/picUrl"))?
            .as_str()
            .map(str::to_owned)
    })
}

fn search(title: String, artist: String, duration: f64) -> Found {
    let query = format!("{title} {artist}");
    let mut url = url::Url::parse("https://music.163.com/api/cloudsearch/pc").ok()?;
    url.query_pairs_mut()
        .append_pair("s", query.trim())
        .append_pair("type", "1")
        .append_pair("limit", "10")
        .append_pair("offset", "0");
    let value = super::http::get_json(
        url.as_str(),
        "https://music.163.com",
        Duration::from_secs(5),
        512 * 1024,
        false,
    )
    .ok()?;
    if value.get("code").and_then(|v| v.as_i64()) != Some(200) {
        return None;
    }
    let cover = pick(value.pointer("/result/songs")?.as_array()?, &title, &artist, duration)?;
    super::netease_playback::fetch_cover(&cover)
}
