use super::*;

fn same_words(a: &str, b: &str) -> bool {
    a.chars()
        .filter(|c| !c.is_whitespace())
        .eq(b.chars().filter(|c| !c.is_whitespace()))
}

/// QQ 与候选源可能在分句处使用不同空格。按非空字符顺序重建字节区间，避免错切中文。
fn aligned_spans(target: &str, source: &LyricsLine) -> Option<Vec<TimedSpan>> {
    let mut chars = target.char_indices().filter(|(_, ch)| !ch.is_whitespace());
    let mut spans = Vec::with_capacity(source.spans.len());
    let mut previous = 0;
    for span in &source.spans {
        if span.end_ms <= span.start_ms
            || span.from < previous
            || !source.text.get(previous..span.from)?.trim().is_empty()
        {
            return None;
        }
        let mut start = None;
        let mut end = 0;
        for ch in source
            .text
            .get(span.from..span.to)?
            .chars()
            .filter(|ch| !ch.is_whitespace())
        {
            let (offset, other) = chars.next()?;
            if other != ch {
                return None;
            }
            start.get_or_insert(offset);
            end = offset + ch.len_utf8();
        }
        if let Some(from) = start {
            spans.push(TimedSpan {
                from,
                to: end,
                ..span.clone()
            });
        }
        previous = span.to;
    }
    (!spans.is_empty() && chars.next().is_none()).then_some(spans)
}

/// 原版文字和时间需同时匹配，避免将现场版和录音室版的逐字信息混用。
fn merge(current: &LyricTimeline, candidate: Lyrics) -> Option<Lyrics> {
    let mut lines = current.rich_lines.clone();
    let (mut total, mut improved) = (0, 0);
    for line in &mut lines {
        if line.is_interlude || line.text.is_empty() || is_credit(&line.text) {
            continue;
        }
        if !line.spans.is_empty() {
            continue;
        }
        total += 1;
        let start = candidate
            .lines
            .partition_point(|item| item.t < line.t - 0.35);
        let Some(other) = candidate.lines[start..]
            .iter()
            .take_while(|item| item.t <= line.t + 0.35)
            .filter(|item| !item.spans.is_empty() && same_words(&item.text, &line.text))
            .min_by(|a, b| (a.t - line.t).abs().total_cmp(&(b.t - line.t).abs()))
        else {
            continue;
        };
        if let Some(mut spans) = aligned_spans(&line.text, other) {
            // 保留本地行起点，只借用候选源的相对节奏。
            timing::shift(&mut spans, ((line.t - other.t) * 1000.0).round() as i32);
            line.spans = spans;
            improved += 1;
        }
    }
    (improved > 0 && improved * 4 >= total * 3).then_some(Lyrics {
        lines,
        synced: true,
        format: LyricFormat::WordSynced,
    })
}

/// 先发布逐行版本，再刷新已有在线缓存。保留原生本地来源的读取边界。
pub(super) fn cached(query: &LyricQuery, current: &LyricTimeline) -> Option<Arc<LyricTimeline>> {
    if cfg!(test)
        || current.format == LyricFormat::Plain
        || !current
            .rich_lines
            .iter()
            .any(|l| l.spans.is_empty() && !l.is_interlude && !is_credit(&l.text))
    {
        return None;
    }
    let TrackKey { title, artist } = &query.track;
    let source = query.source_app.to_ascii_lowercase();
    if artist.trim().is_empty()
        || title.trim().is_empty()
        || is_soda(&source)
        || source.contains("kugou")
        || matches!(source.as_str(), "bodian_pc.exe" | "kwmusic.exe")
    {
        return None;
    }
    let common = cache_path(title, artist, query.duration_secs);
    let qq = source.contains("qqmusic");
    let id = query
        .song_id
        .filter(|id| *id > 0 && source == "cloudmusic.exe");
    let path = if qq {
        common.parent()?.join("qqmusic").join(common.file_name()?)
    } else if let Some(id) = id {
        common.with_file_name(format!("netease-{id}.lrc"))
    } else {
        common
    };
    let age = path.metadata().ok()?.modified().ok()?.elapsed().ok()?;
    if !query.manual && !qq && age < Duration::from_secs(24 * 3600) {
        return None;
    }
    let candidate = if let Some(id) = id {
        fetch_netease_song("https://music.163.com", id)
    } else {
        fetch_netease("https://music.163.com", title, artist, query.duration_secs)
    }
    .ok()?;
    let upgraded = merge(current, candidate)?;
    write_cache(&path, &upgraded);
    LyricTimeline::from_lyrics(&upgraded).map(Arc::new)
}

#[test]
fn enhanced_lrc_preserves_duet_hold_and_offsets() {
    let l = parse_lrc("[offset:100]\n[00:01.00]<00:01.00>[duet]星<00:01.40>光<00:05.40>");
    let line = &l.lines[0];
    assert_eq!(line.text, "星光");
    assert_eq!(line.spans[1].start_ms, 1300);
    assert_eq!(line.spans[1].end_ms, 5300);
    assert_eq!(line.spans[1].from, 3);
    let plain = parse_lrc("[00:00.90]星 光");
    let original = LyricTimeline::from_lyrics(&plain).unwrap();
    let merged = merge(&original, l).unwrap();
    let last = &merged.lines[0].spans[1];
    assert_eq!(&merged.lines[0].text[last.from..last.to], "光");
    assert_eq!(last.end_ms, 5300);
    assert!(merge(&original, parse_lrc("[00:00.90]星<00:01.30>河")).is_none());
    assert!(merge(&original, parse_lrc("[00:12.00]星<00:13.00>光")).is_none());
}

#[test]
fn partial_upgrade_preserves_existing_spans_and_rebases_matching_lines() {
    let base = parse_lrc("[00:01.00]<00:01.00>A<00:01.90>\n[00:03.00]B");
    let source = parse_yrc("[1100,500](1100,500,0)A\n[3200,300](3200,300,0)B");
    let merged = merge(&LyricTimeline::from_lyrics(&base).unwrap(), source).unwrap();
    assert_eq!(merged.lines[0].spans[0].end_ms, 1900);
    assert_eq!(merged.lines[1].spans[0].start_ms, 3000);
}
