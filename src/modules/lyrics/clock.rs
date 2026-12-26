use super::*;

#[derive(Default)]
pub(crate) struct LyricClock {
    pub(super) progress: Option<MediaProgress>,
    pub(super) track_key: Option<(String, String)>,
    pub(super) last_lyric_hint: Option<String>,
    pub(super) local_elapsed: Duration,
    pub(super) local_started_at: Option<Instant>,
    pub(super) is_playing: bool,
    last_matched: Option<String>,
    pub(crate) can_seek: bool,
}

impl LyricClock {
    pub(crate) fn media(
        &mut self,
        info: &lumi_core::event::MediaSessionInfo,
        now: Instant,
    ) -> bool {
        let changed = self
            .track_key
            .as_ref()
            .is_none_or(|(t, a)| t != &info.title || a != &info.artist);
        if changed {
            *self = Self::default();
            self.track_key = Some((info.title.clone(), info.artist.clone()));
        }
        self.can_seek = info.can_seek;
        if self.is_playing != info.is_playing {
            let pos = self.display(now, 0);
            self.is_playing = info.is_playing;
            self.seek(pos as f64, now);
        }
        let hint = info
            .lyric
            .as_deref()
            .and_then(|s| s.lines().map(str::trim).find(|l| !l.is_empty()));
        if hint != self.last_lyric_hint.as_deref() {
            self.last_lyric_hint = hint.map(str::to_owned);
            self.last_matched = None;
        }
        changed
    }

    pub(crate) fn sample(&mut self, sample: Option<MediaProgress>) {
        self.progress =
            sample.filter(|p| p.position_seconds.is_finite() && p.position_seconds >= 0.0);
        if let Some(p) = self.progress {
            self.seek(p.position_seconds, p.sampled_at);
        }
    }

    pub(crate) fn seek(&mut self, seconds: f64, now: Instant) {
        let Ok(elapsed) = Duration::try_from_secs_f64(seconds) else {
            return;
        };
        self.local_elapsed = elapsed;
        self.local_started_at = self.is_playing.then_some(now);
        if let Some(p) = &mut self.progress {
            p.position_seconds = seconds;
            p.sampled_at = now;
        }
    }

    // 显示时间加偏移，点击时反向换回播放器时间，避免二次偏移。
    pub(crate) fn target(&self, line: f64, offset_ms: i32) -> f64 {
        let target = (line - f64::from(offset_ms) / 1000.0).max(0.0);
        self.duration_secs()
            .map_or(target, |d| target.min(d as f64))
    }

    fn local_elapsed_secs(&self, now: Instant) -> f64 {
        let running = self
            .local_started_at
            .map_or(Duration::ZERO, |start| now.saturating_duration_since(start));
        self.local_elapsed.saturating_add(running).as_secs_f64()
    }

    pub(crate) fn display(&self, now: Instant, offset_ms: i32) -> f32 {
        let base = match self.progress {
            Some(p) => {
                let elapsed = if self.is_playing {
                    now.saturating_duration_since(p.sampled_at).as_secs_f64()
                } else {
                    0.0
                };
                let pos = p.position_seconds + elapsed;
                if p.duration_seconds.is_finite() && p.duration_seconds > 0.0 {
                    pos.min(p.duration_seconds)
                } else {
                    pos
                }
            }
            None => self.local_elapsed_secs(now),
        };
        (base as f32 + offset_ms as f32 / 1000.0).max(0.0)
    }

    /// 无 SMTC 时间轴时，借助播放器上报的实时歌词行自动校准本地滚动位置（重复副歌就近匹配）。
    pub(crate) fn calibrate(
        &mut self,
        lyrics: Option<&SharedLyrics>,
        now: Instant,
        force: bool,
    ) -> bool {
        if self.progress.is_some() && !force {
            return false;
        }
        let (Some(lyrics), Some(hint_raw)) = (lyrics, &self.last_lyric_hint) else {
            return false;
        };
        if !lyrics.is_synced() || (!force && self.last_matched.as_ref() == Some(hint_raw)) {
            return false;
        }
        self.last_matched = Some(hint_raw.clone());
        let hint = normalize_lyric_hint(hint_raw);
        if hint.chars().count() < 2 {
            return false;
        }
        if let Some((title, artist)) = &self.track_key {
            let t = normalize_lyric_hint(title);
            let a = normalize_lyric_hint(artist);
            if !t.is_empty() && hint == t
                || (!t.is_empty() && !a.is_empty() && hint == format!("{t}{a}"))
            {
                return false;
            }
        }
        let current = self.display(now, 0);
        let mut best: Option<(f32, f32, u8)> = None;
        for line in &lyrics.lines {
            let cand = normalize_lyric_hint(&line.text);
            if cand.is_empty() {
                continue;
            }
            let tier = if cand == hint {
                2u8
            } else if hint.chars().count() >= 4
                && cand.chars().count() >= 4
                && (cand.contains(&hint) || hint.contains(&cand))
            {
                1u8
            } else {
                0u8
            };
            if tier == 0 {
                continue;
            }
            let dist = (line.t - current).abs();
            let replace = match best {
                None => true,
                Some((_, best_dist, best_tier)) => {
                    tier > best_tier || (tier == best_tier && dist < best_dist)
                }
            };
            if replace {
                best = Some((line.t, dist, tier));
            }
        }
        let Some((matched_t, dist, _)) = best else {
            return false;
        };
        if !force && dist <= 1.5 {
            return false;
        }
        self.seek(matched_t.max(0.0) as f64, now);
        true
    }

    pub(crate) fn duration_secs(&self) -> Option<f32> {
        self.progress
            .map(|p| p.duration_seconds as f32)
            .filter(|d| d.is_finite() && *d > 0.0)
    }
}
fn normalize_lyric_hint(raw: &str) -> String {
    raw.trim()
        .trim_start_matches(['♪', '♫', '🎵', '🎶', ' '])
        .chars()
        .filter(|c| {
            !c.is_whitespace()
                && !matches!(
                    c,
                    '·' | ','
                        | '，'
                        | '.'
                        | '。'
                        | '-'
                        | '—'
                        | ':'
                        | '：'
                        | '\''
                        | '"'
                        | '“'
                        | '”'
                        | '('
                        | ')'
                        | '（'
                        | '）'
                )
        })
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offset_roundtrips_seek_and_clamps_at_track_edges() {
        let mut clock = LyricClock::default();
        let now = Instant::now();
        clock.sample(Some(MediaProgress {
            position_seconds: 3.0,
            duration_seconds: 180.0,
            sampled_at: now,
        }));
        for offset in [-750, -100, 0, 100, 500] {
            let target = clock.target(21.5, offset);
            clock.seek(target, now);
            assert!((clock.display(now, offset) - 21.5).abs() < 0.001);
        }
        assert_eq!(clock.target(0.1, 500), 0.0);
        assert_eq!(clock.target(179.8, -500), 180.0);
    }

    #[test]
    fn losing_progress_preserves_playback_time() {
        let now = Instant::now();
        let mut clock = LyricClock {
            is_playing: true,
            ..Default::default()
        };
        clock.sample(Some(MediaProgress {
            position_seconds: 17.5,
            duration_seconds: 90.0,
            sampled_at: now,
        }));
        clock.sample(None);
        assert_eq!(clock.display(now + Duration::from_millis(500), 0), 18.0);
    }
}
