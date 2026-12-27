use super::*;

pub(super) fn shift(spans: &mut [TimedSpan], delta: i32) {
    for span in spans {
        span.start_ms = span.start_ms.saturating_add_signed(delta);
        span.end_ms = span.end_ms.saturating_add_signed(delta);
    }
}

// 同一声部按文本顺序扫色。重叠时让后一个音节按时开始，同起点的片段共用一次扫色。
fn normalize_voice(text: &str, spans: &mut Vec<TimedSpan>) {
    let mut n = 0;
    for i in 0..spans.len() {
        let span = spans[i].clone();
        if span.from >= span.to
            || text.get(span.from..span.to).is_none()
            || span.end_ms > 86_400_000
            || span.end_ms < span.start_ms
        {
            spans.clear();
            return;
        }
        if n > 0 {
            let prev = &mut spans[n - 1];
            if span.from < prev.to || span.start_ms < prev.start_ms {
                spans.clear();
                return;
            }
            if span.start_ms == prev.start_ms {
                prev.to = span.to;
                prev.end_ms = prev.end_ms.max(span.end_ms);
                continue;
            }
            if prev.end_ms == prev.start_ms {
                prev.end_ms = span.start_ms;
            }
            prev.end_ms = prev.end_ms.min(span.start_ms);
        }
        spans[n] = span;
        n += 1;
    }
    spans.truncate(n);
}

pub(super) fn normalize(lines: &mut [LyricsLine]) {
    for line in lines {
        normalize_voice(&line.text, &mut line.spans);
        normalize_voice(line.bg_vocal.as_deref().unwrap_or(""), &mut line.bg_spans);
        if let Some(first) = line.spans.first() {
            line.t = line.t.min(first.start_ms as f32 / 1000.0);
        }
    }
}

pub(super) fn is_xml(raw: &str) -> bool {
    raw.trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with('<')
        && (raw.contains("<tt") || raw.contains(":tt") || raw.contains("<QrcInfos"))
}

fn ms(value: &str) -> Option<u32> {
    let value = value.trim();
    let number = if let Some(v) = value.strip_suffix("ms") {
        v.parse::<f64>().ok()?
    } else {
        let mut secs = 0.0;
        for part in value.trim_end_matches('s').split(':') {
            secs = secs * 60.0 + part.parse::<f64>().ok()?;
        }
        secs * 1000.0
    };
    (0.0..=86_400_000.0)
        .contains(&number)
        .then(|| number.round() as u32)
}

type Node<'a> = roxmltree::Node<'a, 'a>;

fn end(node: Node<'_>, start: u32) -> Option<u32> {
    node.attribute("end")
        .and_then(ms)
        .or_else(|| start.checked_add(ms(node.attribute("dur")?)?))
}

#[derive(Default)]
struct Voice {
    text: String,
    spans: Vec<TimedSpan>,
    untimed: bool,
}

fn role<'a>(node: Node<'a>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.name() == name)
        .map(|a| a.value())
}

// 逐个文本节点读取最近的计时容器，避免嵌套 span 重复拼接，和声单独计时。
fn paragraph(p: Node<'_>) -> Option<LyricsLine> {
    let mut main = Voice::default();
    let mut bg = Voice::default();
    let mut translation = String::new();
    let begin = p.attribute("begin").and_then(ms);
    let stop = begin.and_then(|t| end(p, t));
    'nodes: for node in p.descendants().filter(|n| n.is_text()) {
        let raw = node.text()?;
        if raw.trim().is_empty() && raw.contains(['\n', '\r']) {
            continue;
        }
        let mut background = false;
        let mut translated = false;
        let mut timed = None;
        for parent in node.ancestors().skip(1).take_while(|n| *n != p) {
            match role(parent, "role") {
                Some("x-bg") => background = true,
                Some("x-translation") => translated = true,
                Some("x-roman") => continue 'nodes,
                _ => {}
            }
            if timed.is_none()
                && let Some(start) = parent.attribute("begin").and_then(ms)
            {
                timed = Some((start, end(parent, start)));
            }
        }
        if translated {
            translation.push_str(raw);
            continue;
        }
        let voice = if background { &mut bg } else { &mut main };
        let from = voice.text.len();
        voice.text.push_str(raw);
        if voice.text.len() > MAX_LINE_TEXT {
            return None;
        }
        if let Some((start_ms, finish)) = timed {
            voice.spans.push(TimedSpan {
                from,
                to: voice.text.len(),
                start_ms,
                end_ms: finish.unwrap_or(start_ms),
            });
        } else if raw.chars().any(char::is_alphanumeric) {
            voice.untimed = true;
        }
    }
    if main.text.trim().is_empty() {
        std::mem::swap(&mut main, &mut bg);
    }
    if main.text.trim().is_empty() {
        return None;
    }
    let start = begin.or_else(|| main.spans.first().map(|s| s.start_ms))?;
    for voice in [&mut main, &mut bg] {
        if voice.untimed {
            voice.spans.clear();
        }
        if let Some(last) = voice.spans.last_mut()
            && last.start_ms == last.end_ms
        {
            last.end_ms = stop.unwrap_or(last.start_ms).max(last.start_ms);
        }
    }
    Some(LyricsLine {
        t: start as f32 / 1000.0,
        text: main.text,
        spans: main.spans,
        translation: (!translation.is_empty()).then_some(translation),
        bg_vocal: (!bg.text.is_empty()).then_some(bg.text),
        bg_spans: bg.spans,
        is_duet: role(p, "agent") == Some("v2"),
        is_interlude: false,
    })
}

pub(super) fn parse_xml(raw: &str) -> Option<Lyrics> {
    if raw.len() > MAX_TEXT {
        return None;
    }
    let doc = roxmltree::Document::parse_with_options(
        raw,
        roxmltree::ParsingOptions {
            nodes_limit: 100_000,
            ..Default::default()
        },
    )
    .ok()?;
    if let Some(content) = doc.descendants().find_map(|n| n.attribute("LyricContent")) {
        // XML 会把属性内的换行归一化为空格，重新分隔 QRC 行头。
        let header = regex::Regex::new(r"\[\d+,\d+\]").ok()?;
        return parse_tagged_text(&header.replace_all(content, "\n$0"));
    }
    if !doc.root_element().has_tag_name("tt") {
        return None;
    }
    if doc
        .descendants()
        .any(|n| n.ancestors().take(65).count() == 65)
    {
        return None;
    }
    let body = doc.descendants().find(|n| n.has_tag_name("body"))?;
    let mut lines: Vec<_> = body
        .descendants()
        .filter(|n| n.has_tag_name("p"))
        .filter_map(paragraph)
        .take(MAX_LINES + 1)
        .collect();
    if lines.is_empty() || lines.len() > MAX_LINES {
        return None;
    }
    normalize(&mut lines);
    lines.sort_by(|a, b| a.t.total_cmp(&b.t));
    let format = if lines.iter().any(|l| !l.spans.is_empty()) {
        LyricFormat::WordSynced
    } else {
        LyricFormat::LineSynced
    };
    Some(Lyrics {
        lines,
        synced: true,
        format,
    })
}

/// 同名本地文件优先于自动缓存。解析失败时继续读取已有缓存。
pub(super) fn sidecar(path: &Path) -> Option<Lyrics> {
    for ext in ["ttml", "qrc", "yrc"] {
        let Ok(file) = std::fs::File::open(path.with_extension(ext)) else {
            continue;
        };
        let mut raw = String::new();
        if file
            .take((MAX_TEXT + 1) as u64)
            .read_to_string(&mut raw)
            .is_err()
            || raw.len() > MAX_TEXT
        {
            continue;
        }
        let mut lyrics = lyrics_from_text(&raw);
        normalize(&mut lyrics.lines);
        if lyrics.lines.iter().any(|l| !l.spans.is_empty()) {
            trace(|| format!("本地{ext}:逐字"));
            return Some(lyrics);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidecar_skips_invalid_files_and_preserves_source() {
        let dir = std::env::temp_dir().join(format!("lumi-lyric-test-{}", fastrand::u64(..)));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("sample.lrc");
        let ttml = path.with_extension("ttml");
        let yrc = path.with_extension("yrc");
        std::fs::write(&ttml, "<tt><body>").unwrap();
        std::fs::write(&yrc, "[1000,500](1000,900,0)A\n[7000,500](7000,400,0)B").unwrap();
        let result = sidecar(&path).unwrap();
        assert!(result.lines[1].is_interlude);
        assert!((result.lines[1].t - 1.9).abs() < 0.001);
        assert!(!path.exists());
        std::fs::remove_file(yrc).unwrap();
        std::fs::remove_file(ttml).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn identical_timings_across_formats() {
        let yrc = "[1000,2000](1000,1200,0)A(2500,80,0)B(2580,420,0)C";
        let qrc = "[1000,2000]A(1000,1200)B(2500,80)C(2580,420)";
        let ttml = r#"<tt xmlns="http://www.w3.org/ns/ttml"><body><div><p begin="00:01.000" end="3s"><span begin="1s" dur="1200ms">A</span><span begin="2.5s" end="2.58s">B</span><span begin="2580ms" end="3s">C</span></p></div></body></tt>"#;
        let expected = LyricTimeline::parse(yrc).unwrap();
        assert_eq!(expected.rich_lines[0].spans.len(), 3);
        for raw in [qrc, ttml] {
            assert_eq!(
                LyricTimeline::parse(raw).unwrap().rich_lines,
                expected.rich_lines
            );
        }
    }

    #[test]
    fn overlap_and_background_use_separate_clocks() {
        let xml = r#"<tt xmlns:m="urn:test"><body><p begin="0s" end="1s"><span begin="0s" end="200ms">A</span><span begin="100ms" end="180ms">B</span><span m:role="x-bg"><span begin="50ms" dur="800ms">C</span></span></p></body></tt>"#;
        let mut lyrics = parse_xml(xml).unwrap();
        shift_lyrics(&mut lyrics, 500);
        let line = &lyrics.lines[0];
        assert_eq!(line.t, 0.5);
        assert_eq!(line.spans[0].end_ms, 600);
        assert_eq!(line.spans[1].start_ms, 600);
        assert_eq!(line.bg_spans[0].end_ms, 1350);
        assert_eq!(line.bg_vocal.as_deref(), Some("C"));
        assert!(parse_xml("<tt><body><p>").is_none());
    }

    #[test]
    fn qrc_xml_and_signed_offset() {
        let raw = r#"<QrcInfos><Lyric_1 LyricContent="[1000,300]A(1000,300) [2000,400]B(2000,400)"/></QrcInfos>"#;
        let l = parse_xml(raw).unwrap();
        assert_eq!(l.lines[1].spans[0].start_ms, 2000);
        let q = lyrics_from_text("[offset:300]\n[1000,300]A(1000,300)");
        assert_eq!(q.lines[0].spans[0].start_ms, 700);
    }
}
