use super::*;
use lumi_core::lyrics::LyricSample;
use std::cell::Cell;

#[derive(Clone, Copy, Debug)]
struct NativeFollow {
    line_index: usize,
    target_fraction: f32,
    shown_fraction: f32,
    velocity: f32,
    sample_at: Instant,
    shown_at: Instant,
}

#[derive(Default)]
pub(crate) struct LyricClock {
    pub(super) progress: Option<MediaProgress>,
    pub(super) track_key: Option<(String, String)>,
    pub(super) last_lyric_hint: Option<String>,
    pub(super) local_elapsed: Duration,
    pub(super) local_started_at: Option<Instant>,
    pub(super) is_playing: bool,
    timing: Option<LyricSample>,
    last_matched: Option<String>,
    pub(crate) can_seek: bool,
    source_app: String,
    native_follow: Cell<Option<NativeFollow>>,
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
        self.source_app = info.source_app.clone();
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
        let Some(next) =
            sample.filter(|p| p.position_seconds.is_finite() && p.position_seconds >= 0.0)
        else {
            let now = Instant::now();
            let pos = self.display(now, 0);
            self.progress = None;
            self.native_follow.set(None);
            self.seek(f64::from(pos), now);
            return;
        };
        if self
            .progress
            .is_some_and(|p| next.sampled_at < p.sampled_at)
        {
            return;
        }
        if let Some(previous) = self.timing {
            let predicted = previous.position(next.sampled_at, self.is_playing);
            if (next.position_seconds - predicted).abs() >= 1.5 {
                self.native_follow.set(None);
            }
        }
        self.timing = Some(match self.timing {
            Some(previous) => previous.updated(next, self.is_playing),
            None => LyricSample::new(next),
        });
        self.progress = Some(next);
    }

    /// 手动校准直接对齐最近一次实际采样，跳过剩余平滑过程。
    pub(super) fn align_sample(&mut self) {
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
        self.timing = self.progress.map(LyricSample::new);
        self.native_follow.set(None);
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
            Some(p) => self
                .timing
                .unwrap_or_else(|| LyricSample::new(p))
                .position(now, self.is_playing),
            None => self.local_elapsed_secs(now),
        };
        (base as f32 + offset_ms as f32 / 1000.0).max(0.0)
    }

    /// 计算用于渲染的显示时间；QQ 音乐经典版与网易云音乐当前行缺少逐字时间片时，按需订阅原生桌面歌词高亮进度。
    pub(crate) fn display_with_lyrics(
        &self,
        lyrics: Option<&SharedLyrics>,
        now: Instant,
        offset_ms: i32,
    ) -> f32 {
        let base = self.display(now, offset_ms);
        let supported = lumi_island::music::is_qqmusic(&self.source_app)
            || self.source_app.eq_ignore_ascii_case("cloudmusic.exe");
        if !supported || !self.is_playing {
            return base;
        }
        let (Some(lyrics), Some((title, artist))) = (lyrics, &self.track_key) else {
            return base;
        };
        if !lyrics.is_synced() {
            self.native_follow.set(None);
            return base;
        }
        if let Some(active) = lyrics.active_index_at(base)
            && !lyrics.lines[active].spans.is_empty()
        {
            self.native_follow.set(None);
            return base;
        }
        let native = lumi_island::native_highlight(&self.source_app, title, artist);
        let sample = native
            .as_ref()
            .map(|(text, frac)| (text.as_str(), *frac));
        let (next_state, mapped) = step_native_follow(
            self.native_follow.get(),
            lyrics,
            base,
            self.duration_secs(),
            self.progress.is_some(),
            sample,
            now,
        );
        self.native_follow.set(next_state);
        mapped.unwrap_or(base)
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
fn match_native_line(
    lyrics: &SharedLyrics,
    base_pos: f32,
    has_progress: bool,
    native_text: &str,
) -> Option<usize> {
    let hint = normalize_lyric_hint(native_text);
    if hint.chars().count() < 2 {
        return None;
    }
    let active = lyrics.active_index_at(base_pos)?;
    let (start, end) = if has_progress {
        (active.saturating_sub(2), (active + 2).min(lyrics.lines.len() - 1))
    } else {
        (0, lyrics.lines.len() - 1)
    };
    let mut best: Option<(usize, f32, u8)> = None;
    for (idx, line) in lyrics.lines.iter().enumerate().take(end + 1).skip(start) {
        let dist = (line.t - base_pos).abs();
        if has_progress && dist > 12.0 {
            continue;
        }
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
        let replace = match best {
            None => true,
            Some((_, best_dist, best_tier)) => {
                tier > best_tier || (tier == best_tier && dist < best_dist)
            }
        };
        if replace {
            best = Some((idx, dist, tier));
        }
    }
    best.map(|(idx, _, _)| idx)
}

#[cfg(test)]
fn resolve_native_highlight(
    lyrics: &SharedLyrics,
    base_pos: f32,
    duration_secs: Option<f32>,
    has_progress: bool,
    native_text: &str,
    fraction: f32,
) -> Option<f32> {
    let matched_idx = match_native_line(lyrics, base_pos, has_progress, native_text)?;
    lyrics.pos_for_line_progress(matched_idx, fraction, duration_secs)
}

/// 对低频原生歌词高亮采样做帧间平滑与句尾保持，消除句末变完色后回弹与顿挫。
fn step_native_follow(
    prev: Option<NativeFollow>,
    lyrics: &SharedLyrics,
    base_pos: f32,
    duration_secs: Option<f32>,
    has_progress: bool,
    sample: Option<(&str, f32)>,
    now: Instant,
) -> (Option<NativeFollow>, Option<f32>) {
    if let Some((native_text, fraction)) = sample
        && let Some(matched_idx) = match_native_line(lyrics, base_pos, has_progress, native_text)
        && lyrics.lines[matched_idx].spans.is_empty()
        && !lyrics.lines[matched_idx].is_interlude
    {
        let frac = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let next = if let Some(p) = prev.filter(|p| p.line_index == matched_idx) {
            let target = if p.target_fraction - frac > 0.25 {
                frac
            } else {
                frac.max(p.target_fraction)
            };
            let (velocity, sample_at) = if target > p.target_fraction + 0.002 {
                let dt_s = now
                    .saturating_duration_since(p.sample_at)
                    .as_secs_f32()
                    .max(0.05);
                let raw_v = ((target - p.target_fraction) / dt_s).clamp(0.0, 1.5);
                (p.velocity * 0.45 + raw_v * 0.55, now)
            } else if target < p.target_fraction {
                (0.0, now)
            } else if now.saturating_duration_since(p.sample_at) > Duration::from_millis(160) {
                (0.0, p.sample_at)
            } else {
                (p.velocity, p.sample_at)
            };
            let dt_f = now
                .saturating_duration_since(p.shown_at)
                .as_secs_f32()
                .clamp(0.0, 0.1);
            let lead = if now.saturating_duration_since(sample_at) < Duration::from_millis(180) {
                (velocity * dt_f).min(0.06)
            } else {
                0.0
            };
            let desired = (target + lead).min(1.0);
            let alpha = 1.0 - (-dt_f / 0.065).exp();
            let mut shown = p.shown_fraction + (desired - p.shown_fraction) * alpha;
            if target >= p.target_fraction {
                shown = shown.max(p.shown_fraction);
            }
            NativeFollow {
                line_index: matched_idx,
                target_fraction: target,
                shown_fraction: shown.clamp(0.0, 1.0),
                velocity,
                sample_at,
                shown_at: now,
            }
        } else {
            NativeFollow {
                line_index: matched_idx,
                target_fraction: frac,
                shown_fraction: frac,
                velocity: 0.0,
                sample_at: now,
                shown_at: now,
            }
        };
        let pos = lyrics.pos_for_line_progress(matched_idx, next.shown_fraction, duration_secs);
        return (Some(next), pos);
    }

    if let Some(p) = prev {
        let base_active = lyrics.active_index_at(base_pos);
        let since_sample = now.saturating_duration_since(p.sample_at);
        let dt_f = now
            .saturating_duration_since(p.shown_at)
            .as_secs_f32()
            .clamp(0.0, 0.1);
        if base_active == Some(p.line_index) {
            if p.target_fraction >= 0.70 && since_sample < Duration::from_secs(3) {
                // 句尾变色完成后原生检测返回 None，平滑收尾到 1.0 并保持，避免回退到滞后的整秒时钟。
                let alpha = 1.0 - (-dt_f / 0.08).exp();
                let shown = (p.shown_fraction + (1.0 - p.shown_fraction) * alpha)
                    .max(p.shown_fraction)
                    .min(1.0);
                let next = NativeFollow {
                    shown_fraction: shown,
                    shown_at: now,
                    velocity: 0.0,
                    ..p
                };
                return (
                    Some(next),
                    lyrics.pos_for_line_progress(p.line_index, shown, duration_secs),
                );
            } else if since_sample < Duration::from_millis(1200) {
                // 句中短暂漏检时不回退。
                let base_frac = lyrics.line_progress_at(p.line_index, base_pos, duration_secs);
                let shown = p.shown_fraction.max(base_frac).min(1.0);
                let next = NativeFollow {
                    shown_fraction: shown,
                    shown_at: now,
                    velocity: 0.0,
                    ..p
                };
                return (
                    Some(next),
                    lyrics.pos_for_line_progress(p.line_index, shown, duration_secs),
                );
            }
        } else if base_active.is_some_and(|i| i + 1 == p.line_index)
            && since_sample < Duration::from_millis(900)
        {
            // 原生已切入下一句而整秒时钟尚未跨过行首，短暂保持新句避免闪回上一句。
            let next = NativeFollow {
                shown_at: now,
                ..p
            };
            return (
                Some(next),
                lyrics.pos_for_line_progress(p.line_index, p.shown_fraction, duration_secs),
            );
        }
    }
    (None, None)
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

#[cfg(test)]
mod drift_tests {
    use super::*;

    #[test]
    fn drift_is_continuous_and_seek_discards_stale_samples() {
        let mut clock = LyricClock {
            is_playing: true,
            ..Default::default()
        };
        let base = Instant::now();
        let point = |ms, position_seconds| {
            Some(MediaProgress {
                sampled_at: base + Duration::from_millis(ms),
                duration_seconds: 300.0,
                position_seconds,
            })
        };
        clock.sample(point(0, 10.0));
        clock.sample(point(1000, 10.7));
        assert_eq!(clock.display(base + Duration::from_secs(1), 0), 11.0);
        assert!((clock.display(base + Duration::from_secs(2), 0) - 11.7).abs() < 0.001);
        clock.seek(80.0, base + Duration::from_secs(3));
        clock.sample(point(2900, 12.6));
        assert_eq!(clock.display(base + Duration::from_secs(3), 0), 80.0);
        clock.sample(point(4000, 23.0));
        assert_eq!(clock.display(base + Duration::from_secs(4), 0), 23.0);
    }
}

#[cfg(test)]
mod native_highlight_tests {
    use super::*;
    use lumi_core::lyrics::{LyricFormat, LyricsLine, TimedSpan};

    fn make_lyrics(lines: &[(f32, &str, bool)]) -> SharedLyrics {
        SharedLyrics {
            title: "雨天".into(),
            artist: "孙燕姿".into(),
            format: LyricFormat::LineSynced,
            lines: lines
                .iter()
                .map(|&(t, text, has_spans)| LyricsLine {
                    t,
                    text: text.into(),
                    spans: if has_spans {
                        vec![TimedSpan {
                            from: 0,
                            to: text.len(),
                            start_ms: (t * 1000.0) as u32,
                            end_ms: (t * 1000.0) as u32 + 2000,
                        }]
                    } else {
                        Vec::new()
                    },
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                })
                .collect(),
        }
    }

    #[test]
    fn native_highlight_holds_long_note_and_matches_adjacent_line() {
        let lyrics = make_lyrics(&[
            (10.0, "第一句歌词", false),
            (14.0, "第二句决定的瞬间", false),
            (18.0, "第三句歌词", false),
        ]);
        let pos = resolve_native_highlight(&lyrics, 16.5, Some(180.0), true, "第二句决定的瞬间", 0.35)
            .unwrap();
        assert_eq!(lyrics.active_index_at(pos), Some(1));
        assert!((lyrics.line_progress_at(1, pos, Some(180.0)) - 0.35).abs() < 0.01);

        let adj = resolve_native_highlight(&lyrics, 13.7, Some(180.0), true, "第二句决定的瞬间", 0.25)
            .unwrap();
        assert_eq!(lyrics.active_index_at(adj), Some(1));
        assert!((lyrics.line_progress_at(1, adj, Some(180.0)) - 0.25).abs() < 0.01);
    }

    #[test]
    fn native_highlight_preserves_word_spans_and_ignores_distant_chorus() {
        let lyrics = make_lyrics(&[
            (10.0, "重复副歌歌词", false),
            (14.0, "主歌过渡", true),
            (60.0, "重复副歌歌词", false),
        ]);
        assert_eq!(
            resolve_native_highlight(&lyrics, 15.0, Some(180.0), true, "主歌过渡", 0.4),
            None
        );
        assert_eq!(
            resolve_native_highlight(&lyrics, 35.0, Some(180.0), true, "重复副歌歌词", 0.5),
            None
        );
    }

    #[test]
    fn end_of_line_finishes_smoothly_without_stepping_back_when_native_disappears() {
        let lyrics = make_lyrics(&[
            (10.0, "第一句歌词", false),
            (14.0, "第二句结尾收音", false),
            (18.0, "第三句歌词", false),
        ]);
        let t0 = Instant::now();
        let (s0, p0) = step_native_follow(
            None,
            &lyrics,
            16.4,
            Some(180.0),
            true,
            Some(("第二句结尾收音", 0.88)),
            t0,
        );
        let p0 = p0.unwrap();
        assert_eq!(lyrics.active_index_at(p0), Some(1));
        assert!(lyrics.line_progress_at(1, p0, Some(180.0)) >= 0.87);

        // 原生整行变色完成后返回 None，此时 base 仅在 0.60，进度应平滑推进至 1.0 而非回退。
        let (s1, p1) = step_native_follow(
            s0,
            &lyrics,
            16.4,
            Some(180.0),
            true,
            None,
            t0 + Duration::from_millis(80),
        );
        let p1 = p1.unwrap();
        assert!(p1 >= p0);
        assert!(lyrics.line_progress_at(1, p1, Some(180.0)) > 0.88);

        // base 跨入下一句后正常交接。
        let (s2, p2) = step_native_follow(
            s1,
            &lyrics,
            18.1,
            Some(180.0),
            true,
            None,
            t0 + Duration::from_millis(200),
        );
        assert!(s2.is_none());
        assert!(p2.is_none());
    }

    #[test]
    fn native_follow_smooths_steps_and_holds_on_long_note() {
        let lyrics = make_lyrics(&[
            (10.0, "第一句歌词", false),
            (14.0, "长音停留测试句", false),
            (20.0, "第三句歌词", false),
        ]);
        let t0 = Instant::now();
        let (s0, _) = step_native_follow(
            None,
            &lyrics,
            15.0,
            Some(180.0),
            true,
            Some(("长音停留测试句", 0.30)),
            t0,
        );
        // 采样跳到 0.50，单帧平滑追赶不会瞬间跳满 0.20。
        let (s1, _) = step_native_follow(
            s0,
            &lyrics,
            15.1,
            Some(180.0),
            true,
            Some(("长音停留测试句", 0.50)),
            t0 + Duration::from_millis(60),
        );
        let f1 = s1.unwrap().shown_fraction;
        assert!(f1 > 0.30 && f1 < 0.50);

        // 轻微回抖（0.50 -> 0.48）被抑制，保持单调推进。
        let (s2, _) = step_native_follow(
            s1,
            &lyrics,
            15.2,
            Some(180.0),
            true,
            Some(("长音停留测试句", 0.48)),
            t0 + Duration::from_millis(120),
        );
        assert!(s2.unwrap().shown_fraction >= f1);
        assert_eq!(s2.unwrap().target_fraction, 0.50);

        // 长音停滞 > 160ms 后速度归零，不再超前漂移。
        let (s3, _) = step_native_follow(
            s2,
            &lyrics,
            15.4,
            Some(180.0),
            true,
            Some(("长音停留测试句", 0.50)),
            t0 + Duration::from_millis(320),
        );
        assert_eq!(s3.unwrap().velocity, 0.0);
    }

    #[test]
    fn native_follow_does_not_flicker_back_to_previous_line() {
        let lyrics = make_lyrics(&[
            (10.0, "第一句歌词", false),
            (14.0, "第二句歌词", false),
            (18.0, "第三句歌词", false),
        ]);
        let t0 = Instant::now();
        let (s0, _) = step_native_follow(
            None,
            &lyrics,
            13.8,
            Some(180.0),
            true,
            Some(("第二句歌词", 0.08)),
            t0,
        );
        let (_, p1) = step_native_follow(
            s0,
            &lyrics,
            13.85,
            Some(180.0),
            true,
            None,
            t0 + Duration::from_millis(120),
        );
        assert_eq!(lyrics.active_index_at(p1.unwrap()), Some(1));
    }
}
