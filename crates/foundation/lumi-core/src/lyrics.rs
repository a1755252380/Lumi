use serde::{Deserialize, Serialize};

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
        let start = line.t;
        let end = self
            .lines
            .get(index + 1)
            .map(|next| next.t)
            .or_else(|| duration_secs.filter(|d| d.is_finite() && *d > start))
            .unwrap_or(start + 4.0);
        let span = (end - start).max(0.2);
        ((pos - start) / span).clamp(0.0, 1.0)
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
                    is_duet: false,
                    is_interlude: false,
                },
                LyricsLine {
                    t: 6.0,
                    text: "第二句".into(),
                    spans: vec![],
                    translation: None,
                    bg_vocal: None,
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
}
