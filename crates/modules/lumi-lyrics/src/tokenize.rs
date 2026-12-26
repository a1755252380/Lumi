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
    if !line.spans.is_empty() && pos_secs.is_finite() {
        let ms = pos_secs * 1000.0;
        let mut prev = 0;
        for span in &line.spans {
            if span.from < prev || span.to <= span.from || text.get(span.from..span.to).is_none() {
                continue;
            }
            if ms < span.start_ms as f32 {
                return Some(at(prev, prev, 0.0));
            }
            if ms < span.end_ms as f32 {
                let f = (ms - span.start_ms as f32)
                    / span.end_ms.saturating_sub(span.start_ms).max(1) as f32;
                return Some(at(span.from, span.to, f));
            }
            prev = span.to;
        }
        if prev > 0 {
            return Some(1.0);
        }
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
            return Some(at(a, b, remaining / w));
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
    fn mixed_words_follow_utf16_positions_and_hold_between_notes() {
        let mut line = LyricsLine {
            t: 0.0,
            text: "光Wi🌙".into(),
            translation: None,
            bg_vocal: None,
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
