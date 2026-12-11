use std::sync::Arc;

use lumi_core::event::{MediaProgress, MediaSessionInfo};

use crate::lyrics::LyricTimeline;

#[derive(Debug)]
pub enum BridgeEvent {
    MediaUpdated(
        MediaSessionInfo,
        Option<MediaProgress>,
        Option<Arc<LyricTimeline>>,
    ),
    MediaCleared,
    Toast {
        title: String,
        detail: String,
        duration_ms: u32,
    },
}

/// Decode legacy bridge lyrics at the island boundary so the pipe host stays UI-independent.
pub fn decode_media(mut media: MediaSessionInfo) -> (MediaSessionInfo, Option<Arc<LyricTimeline>>) {
    let timeline = media.lyric.as_deref()
        .and_then(LyricTimeline::parse)
        .filter(LyricTimeline::is_synced)
        .map(Arc::new);
    if timeline.is_some() {
        media.lyric = None;
    }
    (media, timeline)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_plain_lyrics_and_decodes_synced_lyrics() {
        let media = MediaSessionInfo { lyric: Some("plain lyric".into()), ..Default::default() };
        let (media, timeline) = decode_media(media);
        assert!(timeline.is_none());
        assert_eq!(media.lyric.as_deref(), Some("plain lyric"));
        let media = MediaSessionInfo {
            lyric: Some("[00:01.00]First\n[00:02.00]Second".into()),
            ..Default::default()
        };
        let (media, timeline) = decode_media(media);
        assert!(media.lyric.is_none());
        assert_eq!(timeline.unwrap().lines_at(2.0).1, Some("Second"));
    }
}
