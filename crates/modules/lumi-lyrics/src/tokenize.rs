use lumi_core::lyrics::LyricsLine;

#[derive(Clone, Debug, PartialEq)]
pub struct TokenSpan {
    pub start: f32,
    pub end: f32,
    pub weight: f32,
}

fn is_cjk_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3040}'..='\u{30FF}' | '\u{4E00}'..='\u{9FFF}' | '\u{3400}'..='\u{4DBF}'
    )
}

/// 同一套边界供逐词动效和扫色使用，混排中的英文单词保持完整。
pub(crate) fn token_ranges(text: &str) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut chars = text.char_indices().peekable();
    std::iter::from_fn(move || {
        let (start, ch) = chars.next()?;
        if !is_cjk_char(ch) && ch.is_alphanumeric() {
            while chars
                .peek()
                .is_some_and(|(_, c)| !is_cjk_char(*c) && c.is_alphanumeric())
            {
                chars.next();
            }
        }
        Some((start, chars.peek().map_or(text.len(), |(i, _)| *i)))
    })
}

fn weight(token: &str) -> f32 {
    if token.trim().is_empty() {
        0.15
    } else if matches!(
        token,
        "，" | "," | "、" | "；" | "。" | "！" | "？" | "…" | "!" | "?"
    ) {
        // 仅用于无逐字数据的行，为句读预留短暂停顿。
        0.65
    } else if token.chars().all(|c| !c.is_alphanumeric()) {
        0.35
    } else {
        (token.chars().count() as f32).sqrt()
    }
}

pub fn estimate_token_weights(text: &str) -> Vec<TokenSpan> {
    let total = token_ranges(text)
        .map(|(a, b)| weight(&text[a..b]))
        .sum::<f32>();
    let mut acc = 0.0;
    token_ranges(text)
        .map(|(a, b)| {
            let weight = weight(&text[a..b]);
            let start = acc / total;
            acc += weight;
            TokenSpan {
                start,
                end: acc / total,
                weight,
            }
        })
        .collect()
}

/// 声部内按半开区间求值。长音使用真实时长，换气停在上一音节末尾。
pub(crate) fn voice_progress(
    text: &str,
    spans: &[lumi_core::lyrics::TimedSpan],
    pos_secs: f32,
) -> Option<f32> {
    if spans.is_empty() || text.is_empty() || !pos_secs.is_finite() {
        return None;
    }
    let ms = pos_secs * 1000.0;
    let n = spans.partition_point(|s| s.start_ms as f32 <= ms);
    if n == 0 {
        return Some(0.0);
    }
    let span = &spans[n - 1];
    let end = spans
        .get(n)
        .map_or(span.end_ms, |next| next.start_ms.min(span.end_ms));
    if n == spans.len() && ms >= end as f32 {
        return Some(1.0);
    }
    let fraction = ((ms - span.start_ms as f32) / end.saturating_sub(span.start_ms).max(1) as f32)
        .clamp(0.0, 1.0);
    let prefix = text.get(..span.from)?.encode_utf16().count();
    let units = text.get(span.from..span.to)?.encode_utf16().count();
    Some((prefix as f32 + units as f32 * fraction) / text.encode_utf16().count() as f32)
}

/// 归一化到 DirectWrite 的 UTF-16 位置，绘制时再按字形簇实际宽度定位。
pub fn compute_sweep_progress(
    line: &LyricsLine,
    render_mode: &str,
    pos_secs: f32,
    line_progress: f32,
) -> Option<f32> {
    if render_mode != "yrc" || line.is_interlude || line.text.is_empty() {
        return None;
    }
    let text = &line.text;
    let length = text.encode_utf16().count() as f32;
    let at = |a: usize, b: usize, fraction: f32| {
        let start = text[..a].encode_utf16().count() as f32;
        (start + text[a..b].encode_utf16().count() as f32 * fraction) / length
    };
    if let Some(value) = voice_progress(text, &line.spans, pos_secs) {
        return Some(value);
    }
    let t = if line_progress.is_finite() {
        line_progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let total = token_ranges(text)
        .map(|(a, b)| weight(&text[a..b]))
        .sum::<f32>();
    let mut remaining = total * t;
    for (a, b) in token_ranges(text) {
        let w = weight(&text[a..b]);
        if remaining <= w {
            let fraction = if text[a..b].chars().all(|ch| !ch.is_alphanumeric()) {
                (remaining / w * 2.0).min(1.0)
            } else {
                remaining / w
            };
            return Some(at(a, b, fraction));
        }
        remaining -= w;
    }
    Some(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::lyrics::TimedSpan;

    #[test]
    fn fast_overlapping_syllables_advance_without_skipping() {
        let spans = [
            TimedSpan {
                from: 0,
                to: 1,
                start_ms: 0,
                end_ms: 200,
            },
            TimedSpan {
                from: 1,
                to: 2,
                start_ms: 100,
                end_ms: 180,
            },
            TimedSpan {
                from: 2,
                to: 3,
                start_ms: 200,
                end_ms: 300,
            },
        ];
        for (ms, units) in [
            (50, 0.5),
            (100, 1.0),
            (140, 1.5),
            (199, 2.0),
            (200, 2.0),
            (250, 2.5),
        ] {
            let p = voice_progress("ABC", &spans, ms as f32 / 1000.0).unwrap();
            assert!((p * 3.0 - units).abs() < 0.001);
        }
    }

    #[test]
    fn mixed_words_follow_utf16_positions_and_hold_between_notes() {
        let mut line = LyricsLine {
            t: 0.0,
            text: "光Wi🌙".into(),
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
            spans: vec![
                TimedSpan {
                    from: 0,
                    to: 3,
                    start_ms: 0,
                    end_ms: 500,
                },
                TimedSpan {
                    from: 3,
                    to: 5,
                    start_ms: 1000,
                    end_ms: 2000,
                },
                TimedSpan {
                    from: 5,
                    to: 9,
                    start_ms: 2000,
                    end_ms: 3000,
                },
            ],
        };
        assert_eq!(compute_sweep_progress(&line, "yrc", 0.75, 0.0), Some(0.2));
        assert_eq!(compute_sweep_progress(&line, "yrc", 1.5, 0.0), Some(0.4));
        assert_eq!(compute_sweep_progress(&line, "yrc", 2.5, 0.0), Some(0.8));
        line.spans.clear();
        assert_eq!(estimate_token_weights(&line.text).len(), 3);
        assert_ne!(compute_sweep_progress(&line, "yrc", 0.0, 0.5), Some(0.5));
    }
}
