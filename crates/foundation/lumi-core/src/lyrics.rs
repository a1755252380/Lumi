use serde::{Deserialize, Serialize};

use crate::event::MediaProgress;
use std::time::Instant;

/// 从同一采样锚点外推歌词时间。小误差连续消化，拖动和大跨度变化直接对齐。
#[derive(Clone, Copy, Debug)]
pub struct LyricSample {
    anchor: MediaProgress,
    correction: f64,
}

impl LyricSample {
    pub fn new(anchor: MediaProgress) -> Self {
        Self { anchor, correction: 0.0 }
    }

    pub fn updated(self, sample: MediaProgress, playing: bool) -> Self {
        if sample.sampled_at < self.anchor.sampled_at {
            return self;
        }
        let predicted = self.position(sample.sampled_at, playing);
        let delta = sample.position_seconds - predicted;
        if playing && delta.abs() < 0.5 {
            Self {
                anchor: MediaProgress { position_seconds: predicted, ..sample },
                correction: delta,
            }
        } else {
            Self::new(sample)
        }
    }

    pub fn position(self, now: Instant, playing: bool) -> f64 {
        let elapsed = if playing {
            now.saturating_duration_since(self.anchor.sampled_at).as_secs_f64()
        } else {
            0.0
        };
        let duration = if self.correction.abs() < 0.15 { 1.0 } else { 0.65 };
        let pos = self.anchor.position_seconds + elapsed
            + self.correction * (elapsed / duration).min(1.0);
        if self.anchor.duration_seconds > 0.0 {
            pos.min(self.anchor.duration_seconds)
        } else {
            pos
        }
    }
}

/// 歌词时间精度格式（与逐词/逐行/纯文本降级链对应）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LyricFormat {
    WordSynced,
    LineSynced,
    #[default]
    Plain,
}

/// 单个逐字/逐词时间片。
/// `from..to` 为所属 `LyricsLine::text` 的合法 UTF-8 字节区间；
/// `start_ms` / `end_ms` 统一为距曲目开头的绝对毫秒数。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimedSpan {
    pub from: usize,
    pub to: usize,
    pub start_ms: u32,
    pub end_ms: u32,
}

/// 跨模块共享的单行歌词数据结构。
/// 所有新增字段均带 `#[serde(default)]`，保证旧缓存和序列化数据向后兼容。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct LyricsLine {
    pub t: f32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub spans: Vec<TimedSpan>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_vocal: Option<String>,
    /// 和声时间片使用和声文本的字节区间。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bg_spans: Vec<TimedSpan>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_duet: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_interlude: bool,
}

/// 宿主统一广播给灵动岛、桌面歌词栏和桌面歌词组件的共享歌词快照。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SharedLyrics {
    pub title: String,
    pub artist: String,
    pub lines: Vec<LyricsLine>,
    #[serde(default)]
    pub format: LyricFormat,
}

impl SharedLyrics {
    /// 是否包含有效时间轴。
    pub fn is_synced(&self) -> bool {
        matches!(
            self.format,
            LyricFormat::WordSynced | LyricFormat::LineSynced
        ) && !self.lines.is_empty()
    }

    /// 返回当前播放时间对应的歌词行索引（纯文本默认返回第 0 行）。
    pub fn active_index_at(&self, pos_secs: f32) -> Option<usize> {
        if self.lines.is_empty() {
            return None;
        }
        if !self.is_synced() {
            return Some(0);
        }
        let pos = if pos_secs.is_finite() { pos_secs } else { 0.0 };
        let next = self.lines.partition_point(|line| line.t <= pos);
        Some(next.saturating_sub(1))
    }

    /// 计算第 `index` 行在 `pos_secs` 时的归一化进度 `[0.0, 1.0]`。
    pub fn line_progress_at(
        &self,
        index: usize,
        pos_secs: f32,
        duration_secs: Option<f32>,
    ) -> f32 {
        let Some(line) = self.lines.get(index) else {
            return 0.0;
        };
        if !self.is_synced() {
            return 0.0;
        }
        let pos = if pos_secs.is_finite() { pos_secs } else { 0.0 };
        // 逐字行的总演唱进度不包含尾部间奏。逐字扫色按原始音节独立计算。
        if let (Some(first), Some(last)) = (line.spans.first(), line.spans.last())
            && last.to == line.text.len()
            && last.end_ms > first.start_ms
        {
            return ((pos * 1000.0 - first.start_ms as f32)
                / (last.end_ms - first.start_ms) as f32).clamp(0.0, 1.0);
        }
        let start = line.t;
        let end = self
            .lines
            .get(index + 1)
            .map(|next| next.t)
            .or_else(|| duration_secs.filter(|d| d.is_finite() && *d > start))
            .unwrap_or(start + 4.0);
        let span = (end - start).max(0.2);
        let elapsed = pos - start;
        if elapsed <= 0.0 {
            return 0.0;
        }
        if elapsed >= span {
            return 1.0;
        }
        // 普通 LRC 的下一行可能隔着整段间奏。只缩短扫色时间，换行仍用原始时间。
        let sung = if span > 6.5 && line.spans.is_empty() && !line.is_interlude {
            self.estimated_sung_time(index, span)
        } else {
            span
        };
        (elapsed / sung).min(1.0)
    }

    /// 将无逐字时间行的归一化进度 `[0.0, 1.0]` 反算为同一行内的显示时间。
    /// 保证 `active_index_at(pos) == Some(index)` 且 `line_progress_at(index, pos, duration_secs)` 与输入一致。
    pub fn pos_for_line_progress(
        &self,
        index: usize,
        progress: f32,
        duration_secs: Option<f32>,
    ) -> Option<f32> {
        let line = self.lines.get(index)?;
        if !self.is_synced() || !line.spans.is_empty() || line.is_interlude {
            return None;
        }
        let p = if progress.is_finite() {
            progress.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let start = line.t;
        let next_t = self.lines.get(index + 1).map(|next| next.t);
        let end = next_t
            .or_else(|| duration_secs.filter(|d| d.is_finite() && *d > start))
            .unwrap_or(start + 4.0);
        let span = (end - start).max(0.2);
        let sung = if span > 6.5 {
            self.estimated_sung_time(index, span)
        } else {
            span
        };
        let mut mapped = start + p * sung;
        if let Some(next) = next_t {
            let ceiling = (next - 0.001).max(start);
            mapped = mapped.min(ceiling);
        }
        Some(mapped.max(start))
    }

    fn estimated_sung_time(&self, index: usize, span: f32) -> f32 {
        // 固定窗口取邻近正常句的中位数，避免扫描整曲或为每一帧分配内存。
        let mut intervals = [0.0_f32; 9];
        let mut count = 0;
        let near = &self.lines[index.saturating_sub(4)..(index + 6).min(self.lines.len())];
        for pair in near.windows(2) {
            let dt = pair[1].t - pair[0].t;
            if !pair[0].is_interlude && (1.0..=6.5).contains(&dt) {
                intervals[count] = dt;
                count += 1;
            }
        }
        let typical = if count >= 2 {
            intervals[..count].sort_unstable_by(f32::total_cmp);
            intervals[count / 2]
        } else {
            4.0
        };
        // 保留长句和句尾拖音余量。间隔显著超出预计演唱时间才截断。
        let units = self.lines[index].text.chars().filter(|c| c.is_alphanumeric()).take(48).count();
        let estimate = (typical * 1.35).max(units as f32 * 0.32).max(3.0);
        if span > estimate + 2.0 { estimate } else { span }
    }

    /// 是否包含逐字时间轴、译文、和声、对唱或间奏等富歌词元数据。
    pub fn has_rich_metadata(&self) -> bool {
        self.lines.iter().any(|line| {
            !line.spans.is_empty()
                || line.translation.is_some()
                || line.bg_vocal.is_some()
                || line.is_duet
                || line.is_interlude
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_lyrics_active_index_and_progress() {
        let lyrics = SharedLyrics {
            title: "星轨微光".into(),
            artist: "Lumi".into(),
            format: LyricFormat::LineSynced,
            lines: vec![
                LyricsLine {
                    t: 2.0,
                    text: "第一句".into(),
                    spans: vec![],
                    translation: Some("First".into()),
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                },
                LyricsLine {
                    t: 6.0,
                    text: "第二句".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: true,
                    is_interlude: false,
                },
            ],
        };
        assert!(lyrics.is_synced());
        assert!(lyrics.has_rich_metadata());
        assert_eq!(lyrics.active_index_at(0.5), Some(0));
        assert_eq!(lyrics.active_index_at(2.0), Some(0));
        assert_eq!(lyrics.active_index_at(5.9), Some(0));
        assert_eq!(lyrics.active_index_at(6.0), Some(1));
        assert!((lyrics.line_progress_at(0, 4.0, Some(10.0)) - 0.5).abs() < 0.001);
        assert!((lyrics.line_progress_at(1, 8.0, Some(10.0)) - 0.5).abs() < 0.001);
    }

    #[test]
    fn lyrics_hold_after_singing_without_advancing_during_an_instrumental_gap() {
        let mut lyrics = SharedLyrics {
            format: LyricFormat::LineSynced,
            lines: [91.49, 94.42, 96.92, 99.92, 104.13, 124.34, 129.37, 134.9, 137.38, 140.31]
                .into_iter()
                .map(|t| LyricsLine {
                    t, text: "甲乙丙丁 戊己庚".into(), spans: vec![],
                    translation: None, bg_vocal: None, bg_spans: Vec::new(), is_duet: false, is_interlude: false,
                }).collect(),
            ..Default::default()
        };
        assert_eq!(lyrics.line_progress_at(4, 104.13, None), 0.0);
        assert_eq!(lyrics.line_progress_at(4, 109.0, None), 1.0);
        assert_eq!(lyrics.active_index_at(123.0), Some(4));
        assert_eq!(lyrics.active_index_at(124.34), Some(5));
        lyrics.lines[4].spans.push(TimedSpan {
            from: 0, to: 3, start_ms: 104130, end_ms: 116000,
        });
        assert!(lyrics.line_progress_at(4, 109.0, None) < 0.25);
        lyrics.lines[4].spans.clear();
        lyrics.lines[4].is_interlude = true;
        assert!(lyrics.line_progress_at(4, 109.0, None) < 0.25);
    }

    #[test]
    fn legacy_line_json_deserializes_with_defaults() {
        let raw = r#"{"t": 1.5, "text": "旧缓存"}"#;
        let line: LyricsLine = serde_json::from_str(raw).unwrap();
        assert_eq!(line.t, 1.5);
        assert_eq!(line.text, "旧缓存");
        assert!(line.spans.is_empty());
        assert!(line.translation.is_none());
        assert!(line.bg_vocal.is_none());
        assert!(!line.is_duet);
        assert!(!line.is_interlude);
    }

    #[test]
    fn pos_for_line_progress_roundtrips_and_stays_in_line() {
        let mut lyrics = SharedLyrics {
            format: LyricFormat::LineSynced,
            lines: [10.0, 14.0, 18.0, 22.0, 42.0, 46.0]
                .into_iter()
                .map(|t| LyricsLine {
                    t,
                    text: "甲乙丙丁 戊己庚".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
                    bg_spans: Vec::new(),
                    is_duet: false,
                    is_interlude: false,
                })
                .collect(),
            ..Default::default()
        };
        // 普通行
        for p in [0.0_f32, 0.45, 1.0] {
            let pos = lyrics.pos_for_line_progress(1, p, Some(60.0)).unwrap();
            assert_eq!(lyrics.active_index_at(pos), Some(1));
            assert!((lyrics.line_progress_at(1, pos, Some(60.0)) - p).abs() < 0.01);
        }
        // 长间隔行（span > 6.5s）
        for p in [0.0_f32, 0.5, 1.0] {
            let pos = lyrics.pos_for_line_progress(3, p, Some(60.0)).unwrap();
            assert_eq!(lyrics.active_index_at(pos), Some(3));
            assert!((lyrics.line_progress_at(3, pos, Some(60.0)) - p).abs() < 0.01);
        }
        // 有逐字 spans 或间奏行返回 None
        lyrics.lines[0].spans.push(TimedSpan {
            from: 0,
            to: 3,
            start_ms: 10000,
            end_ms: 11000,
        });
        assert_eq!(lyrics.pos_for_line_progress(0, 0.5, Some(60.0)), None);
        lyrics.lines[2].is_interlude = true;
        assert_eq!(lyrics.pos_for_line_progress(2, 0.5, Some(60.0)), None);
    }
}
