use std::collections::HashMap;

use base64::{Engine, engine::general_purpose::STANDARD};
use windows::Win32::Globalization::{MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailLink {
    pub label: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailImage {
    pub src: String,
    pub alt: String,
    /// 解码后的内嵌图片字节（如 CID 附件）；远程图片为 None，由面板异步拉取。
    pub inline_bytes: Option<Vec<u8>>,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct Message {
    pub subject: String,
    pub sender: String,
    pub date: String,
    pub text: String,
    pub html: String,
    pub links: Vec<MailLink>,
    pub images: Vec<MailImage>,
}

#[derive(Default)]
struct CollectedParts {
    plain: Vec<String>,
    html: Vec<String>,
    cid_images: HashMap<String, Vec<u8>>,
}

pub(crate) fn decode(bytes: &[u8]) -> Message {
    let (header, body) = split(bytes);
    let fields = headers(header);
    let raw_sender = decode_header(field(&fields, "from"));
    let raw_date = decode_header(field(&fields, "date"));
    let mut parts_left = 48;
    let mut collected = CollectedParts::default();
    collect_parts(&fields, body, &mut collected, 0, &mut parts_left);

    let plain = normalize_plain(&collected.plain.join("\n\n"));
    let html = collected.html.join("\n");
    let cleaned_html = if html.is_empty() {
        String::new()
    } else {
        clean_html(&html)
    };

    // Choose the richer readable text; fall back to plain text if HTML is an empty/image shell.
    let text = if !cleaned_html.is_empty()
        && (plain.is_empty() || effective_score(&cleaned_html) * 2 >= effective_score(&plain))
    {
        cleaned_html
    } else if !plain.is_empty() {
        plain
    } else {
        cleaned_html
    };

    let links = extract_links(&html, &text);
    let images = extract_images(&html, &collected.cid_images);

    Message {
        subject: decode_header(field(&fields, "subject")),
        sender: format_sender(&raw_sender),
        date: format_date(&raw_date),
        text,
        html,
        links,
        images,
    }
}

pub(crate) fn format_sender(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "未知发件人".into();
    }
    if let Some((name, rest)) = trimmed.split_once('<') {
        let name = name.trim().trim_matches('"').trim();
        if !name.is_empty() {
            return name.to_owned();
        }
        if let Some((addr, _)) = rest.split_once('>') {
            let addr = addr.trim();
            if !addr.is_empty() {
                return addr.to_owned();
            }
        }
    }
    trimmed.trim_matches('"').to_owned()
}

/// Convert RFC 2822 or IMAP INTERNALDATE into a compact `MM-DD HH:MM` string.
pub(crate) fn format_date(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    // IMAP INTERNALDATE: "07-Dec-2026 03:45:00 +0800"
    if let Some((date_part, rest)) = trimmed.split_once(' ') {
        let pieces: Vec<_> = date_part.split('-').collect();
        if pieces.len() == 3 {
            if let (Ok(day), Some(month)) = (pieces[0].parse::<u32>(), parse_month(pieces[1])) {
                let time = rest.split_whitespace().next().unwrap_or_default();
                let hm = time.get(..5).unwrap_or("");
                if hm.len() == 5 && hm.as_bytes()[2] == b':' {
                    return format!("{month:02}-{day:02} {hm}");
                }
                return format!("{month:02}-{day:02}");
            }
        }
    }
    // RFC 2822: "Mon, 7 Dec 2026 03:45:00 +0800" or "7 Dec 2026 03:45:00 +0800"
    let without_dow = trimmed.split_once(',').map_or(trimmed, |(_, r)| r).trim();
    let tokens: Vec<_> = without_dow.split_whitespace().collect();
    if tokens.len() >= 4 {
        if let (Ok(day), Some(month)) = (tokens[0].parse::<u32>(), parse_month(tokens[1])) {
            let hm = tokens[3].get(..5).unwrap_or("");
            if hm.len() == 5 && hm.as_bytes()[2] == b':' {
                return format!("{month:02}-{day:02} {hm}");
            }
            return format!("{month:02}-{day:02}");
        }
    }
    trimmed.chars().take(16).collect()
}

fn parse_month(name: &str) -> Option<u32> {
    match name.get(..3)?.to_ascii_lowercase().as_str() {
        "jan" => Some(1),
        "feb" => Some(2),
        "mar" => Some(3),
        "apr" => Some(4),
        "may" => Some(5),
        "jun" => Some(6),
        "jul" => Some(7),
        "aug" => Some(8),
        "sep" => Some(9),
        "oct" => Some(10),
        "nov" => Some(11),
        "dec" => Some(12),
        _ => None,
    }
}

fn split(bytes: &[u8]) -> (&[u8], &[u8]) {
    for delimiter in [b"\r\n\r\n".as_slice(), b"\n\n".as_slice()] {
        if let Some(at) = bytes
            .windows(delimiter.len())
            .position(|part| part == delimiter)
        {
            return (&bytes[..at], &bytes[at + delimiter.len()..]);
        }
    }
    (bytes, &[])
}

fn headers(bytes: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(bytes);
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in text.lines().take(256) {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((key, value)) = line.split_once(':') {
            fields.push((key.to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    fields
}

fn field<'a>(fields: &'a [(String, String)], name: &str) -> &'a str {
    fields
        .iter()
        .find(|(key, _)| key == name)
        .map_or("", |(_, value)| value)
}

fn parameter<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').skip(1).find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        key.eq_ignore_ascii_case(name)
            .then(|| value.trim().trim_matches('"'))
    })
}

fn collect_parts(
    fields: &[(String, String)],
    body: &[u8],
    out: &mut CollectedParts,
    depth: usize,
    parts_left: &mut usize,
) {
    if depth > 6
        || *parts_left == 0
        || field(fields, "content-disposition")
            .to_ascii_lowercase()
            .starts_with("attachment")
    {
        return;
    }
    *parts_left -= 1;
    let content_type = field(fields, "content-type");
    let kind = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if kind.starts_with("multipart/") {
        if let Some(boundary) = parameter(content_type, "boundary")
            .filter(|boundary| !boundary.is_empty() && boundary.len() <= 70)
        {
            let marker = format!("--{boundary}");
            let mut part = None;
            let mut offset = 0;
            for line in body.split_inclusive(|byte| *byte == b'\n') {
                let standalone = line.strip_suffix(b"\n").unwrap_or(line);
                let standalone = standalone.strip_suffix(b"\r").unwrap_or(standalone);
                if let Some(tail) = standalone.strip_prefix(marker.as_bytes())
                    && (tail.is_empty() || tail == b"--")
                {
                    if let Some(start) = part {
                        let (header, body) = split(&body[start..offset]);
                        collect_parts(&headers(header), body, out, depth + 1, parts_left);
                    }
                    if tail == b"--" {
                        return;
                    }
                    part = Some(offset + line.len());
                }
                offset += line.len();
            }
            if let Some(start) = part {
                let (header, body) = split(&body[start..]);
                collect_parts(&headers(header), body, out, depth + 1, parts_left);
            }
        }
    } else if (kind.is_empty() || matches!(kind.as_str(), "text/plain" | "text/html"))
        && let Some(data) = transfer(body, field(fields, "content-transfer-encoding"), false)
    {
        let decoded = charset(&data, parameter(content_type, "charset").unwrap_or("utf-8"));
        if kind == "text/html" {
            out.html.push(decoded);
        } else {
            out.plain.push(decoded);
        }
    } else if kind.starts_with("image/") && out.cid_images.len() < 8 {
        let cid = field(fields, "content-id")
            .trim()
            .trim_matches(|c| c == '<' || c == '>')
            .to_ascii_lowercase();
        if !cid.is_empty()
            && let Some(data) = transfer(body, field(fields, "content-transfer-encoding"), false)
            && !data.is_empty()
            && data.len() <= 512 * 1024
        {
            out.cid_images.insert(cid, data);
        }
    }
}

fn transfer(bytes: &[u8], encoding: &str, header: bool) -> Option<Vec<u8>> {
    if encoding.eq_ignore_ascii_case("base64") || encoding.eq_ignore_ascii_case("b") {
        let mut compact: Vec<_> = bytes
            .iter()
            .copied()
            .filter(|byte| !byte.is_ascii_whitespace())
            .collect();
        // Recover partial truncated base64 payloads gracefully.
        let rem = compact.len() % 4;
        if rem == 1 {
            compact.pop();
        } else if rem > 1 {
            compact.resize(compact.len() + (4 - rem), b'=');
        }
        STANDARD.decode(compact).ok()
    } else if encoding.eq_ignore_ascii_case("quoted-printable")
        || encoding.eq_ignore_ascii_case("q")
    {
        let mut result = Vec::with_capacity(bytes.len());
        let mut rest = bytes;
        while let Some((&byte, tail)) = rest.split_first() {
            rest = tail;
            if byte == b'=' {
                if let Some(tail) = rest
                    .strip_prefix(b"\r\n")
                    .or_else(|| rest.strip_prefix(b"\n"))
                {
                    rest = tail;
                    continue;
                }
                if let Some(pair) = rest.get(..2)
                    && let (Some(high), Some(low)) = (
                        char::from(pair[0]).to_digit(16),
                        char::from(pair[1]).to_digit(16),
                    )
                {
                    result.push((high * 16 + low) as u8);
                    rest = &rest[2..];
                    continue;
                }
            }
            result.push(if header && byte == b'_' { b' ' } else { byte });
        }
        Some(result)
    } else {
        Some(bytes.to_vec())
    }
}

fn charset(bytes: &[u8], label: &str) -> String {
    let codepage = match label.to_ascii_lowercase().as_str() {
        "gbk" | "gb2312" | "gb18030" => 54936,
        "big5" => 950,
        "shift_jis" | "shift-jis" | "sjis" => 932,
        "euc-jp" => 51932,
        "euc-kr" => 51949,
        "iso-8859-1" | "latin1" => return bytes.iter().copied().map(char::from).collect(),
        "windows-1252" | "cp1252" => 1252,
        _ => return String::from_utf8_lossy(bytes).into_owned(),
    };
    let flags = MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0);
    let count = unsafe { MultiByteToWideChar(codepage, flags, bytes, None) };
    if count <= 0 {
        return String::from_utf8_lossy(bytes).into_owned();
    }
    let mut output = vec![0; count as usize];
    let count = unsafe { MultiByteToWideChar(codepage, flags, bytes, Some(&mut output)) };
    String::from_utf16_lossy(&output[..count.max(0) as usize])
}

fn decode_header(mut text: &str) -> String {
    let mut output = String::new();
    let mut previous_encoded = false;
    while let Some(at) = text.find("=?") {
        let (prefix, encoded) = text.split_at(at);
        // RFC 2047: =?charset?encoding?encoded-text?=
        // 必须先按 `?` 拆分出 charset 与 encoding，再在数据段内查找结束符 `?=`，
        // 避免 Q 编码以中文开头时出现 `?q?=E5...` 被误判提前截断。
        if let Some((label, after_label)) = encoded[2..].split_once('?')
            && !label.is_empty()
            && !label.contains(char::is_whitespace)
            && let Some((encoding, after_encoding)) = after_label.split_once('?')
            && matches!(encoding, "b" | "B" | "q" | "Q")
            && let Some((data, rest)) = after_encoding.split_once("?=")
            && let Some(bytes) = transfer(data.as_bytes(), encoding, true)
        {
            if !previous_encoded || !prefix.trim().is_empty() {
                output.push_str(prefix);
            }
            output.push_str(&charset(&bytes, label));
            previous_encoded = true;
            text = rest;
            continue;
        }
        output.push_str(prefix);
        output.push_str("=?");
        text = &encoded[2..];
        previous_encoded = false;
    }
    output.push_str(text);
    output
        .chars()
        .filter(|ch| !ch.is_control())
        .take(256)
        .collect()
}

fn is_zero_width(ch: char) -> bool {
    matches!(
        ch,
        '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{200E}' | '\u{200F}' | '\u{FEFF}' | '\u{00AD}'
    )
}

fn normalize_plain(raw: &str) -> String {
    let cleaned: String = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|ch| !is_zero_width(*ch))
        .collect();
    collapse_blank_lines(&cleaned)
}

fn effective_score(text: &str) -> usize {
    text.chars().filter(|ch| ch.is_alphanumeric()).count()
}

fn is_hidden_tag(raw_tag: &str) -> bool {
    let lower = raw_tag.to_ascii_lowercase();
    let compact: String = lower.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    compact.contains("display:none")
        || compact.contains("visibility:hidden")
        || compact.contains("mso-hide:all")
        || lower
            .split_ascii_whitespace()
            .skip(1)
            .any(|attr| attr == "hidden" || attr.starts_with("hidden="))
}

fn is_void_tag(name: &str) -> bool {
    matches!(
        name,
        "br" | "hr" | "img" | "meta" | "link" | "input" | "area" | "base" | "col" | "wbr"
    )
}

fn is_decorative_alt(alt: &str) -> bool {
    let lower = alt.trim().to_ascii_lowercase();
    lower.is_empty()
        || lower.len() <= 2
        || matches!(
            lower.as_str(),
            "logo" | "icon" | "spacer" | "pixel" | "banner" | "avatar" | "image" | "img" | "图片"
        )
}

fn extract_attr(raw_tag: &str, attr_name: &str) -> Option<String> {
    let lower = raw_tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let mut search = 0;
    while let Some(pos) = lower[search..].find(&needle) {
        let abs = search + pos;
        let boundary_ok = abs == 0
            || raw_tag.as_bytes()[abs - 1].is_ascii_whitespace()
            || raw_tag.as_bytes()[abs - 1] == b'"'
            || raw_tag.as_bytes()[abs - 1] == b'\'';
        if boundary_ok {
            let value_start = abs + needle.len();
            let rest = raw_tag[value_start..].trim_start();
            if let Some(q) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') {
                let inner = &rest[q.len_utf8()..];
                if let Some(end) = inner.find(q) {
                    return Some(decode_entities(&inner[..end]));
                }
            } else {
                let end = rest
                    .find(|c: char| c.is_ascii_whitespace() || c == '>')
                    .unwrap_or(rest.len());
                return Some(decode_entities(&rest[..end]));
            }
        }
        search = abs + needle.len();
    }
    None
}

pub(crate) fn clean_html(mut html: &str) -> String {
    let mut text = String::new();
    let mut skip_tag: Option<String> = None;
    let mut hidden_depth: usize = 0;
    let mut hidden_stack: Vec<String> = Vec::new();

    while !html.is_empty() {
        if let Some(comment) = html.strip_prefix("<!--") {
            html = comment.split_once("-->").map_or("", |(_, rest)| rest);
            continue;
        }
        if let Some(tag_rest) = html.strip_prefix('<') {
            let Some((raw_tag, rest)) = tag_rest.split_once('>') else {
                break;
            };
            html = rest;
            let trimmed = raw_tag.trim();
            if trimmed.is_empty() || trimmed.starts_with('!') || trimmed.starts_with('?') {
                continue;
            }
            let is_closing = trimmed.starts_with('/');
            let self_closing = trimmed.ends_with('/');
            let name = trimmed
                .trim_start_matches('/')
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();

            if let Some(target) = &skip_tag {
                if is_closing && &name == target {
                    skip_tag = None;
                }
                continue;
            }

            if !is_closing
                && matches!(
                    name.as_str(),
                    "script" | "style" | "head" | "title" | "noscript"
                )
            {
                if !self_closing {
                    skip_tag = Some(name);
                }
                continue;
            }

            if hidden_depth > 0 {
                if is_closing {
                    if let Some(pos) = hidden_stack.iter().rposition(|n| n == &name) {
                        hidden_stack.truncate(pos);
                        hidden_depth = hidden_stack.len();
                    }
                } else if !self_closing && !is_void_tag(&name) {
                    hidden_stack.push(name);
                    hidden_depth = hidden_stack.len();
                }
                continue;
            }

            if !is_closing && is_hidden_tag(trimmed) {
                if !self_closing && !is_void_tag(&name) {
                    hidden_stack.push(name);
                    hidden_depth = hidden_stack.len();
                }
                continue;
            }

            match (is_closing, name.as_str()) {
                (false, "br") => text.push('\n'),
                (false, "hr") => text.push_str("\n────────\n"),
                (false, "li") => text.push_str("\n• "),
                (false, "img") => {
                    // 图片已通过 extract_images 独立提取并在收件箱面板真实渲染，
                    // 纯文本中不再插入生硬的 `[图片：...]` 占位噪点。
                }
                (true, "p" | "div" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote" | "section" | "article" | "li") => {
                    text.push('\n');
                }
                (false, "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "blockquote") => {
                    if !text.ends_with('\n') && !text.is_empty() {
                        text.push('\n');
                    }
                }
                (true, "td" | "th") => {
                    if !text.ends_with([' ', '\n']) {
                        text.push(' ');
                    }
                }
                _ => {}
            }
        } else {
            let end = html.find('<').unwrap_or(html.len());
            if skip_tag.is_none() && hidden_depth == 0 {
                let decoded = decode_entities(&html[..end]);
                for ch in decoded.chars() {
                    if is_zero_width(ch) {
                        continue;
                    }
                    if ch == '\r' || ch == '\n' || ch == '\t' {
                        if !text.ends_with([' ', '\n']) {
                            text.push(' ');
                        }
                    } else {
                        text.push(ch);
                    }
                }
            }
            html = &html[end..];
        }
    }

    collapse_blank_lines(&text)
}

fn collapse_blank_lines(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut blank_run = 0usize;
    for raw_line in input.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            if !out.is_empty() && blank_run == 0 {
                out.push('\n');
                blank_run += 1;
            }
        } else {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(line);
            blank_run = 0;
        }
    }
    out
}

pub(crate) fn decode_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_owned();
    }
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            // Bounded scan window (max 12 bytes) to avoid O(n^2) on malformed '&'.
            let limit = (i + 12).min(bytes.len());
            if let Some(rel) = bytes[i + 1..limit].iter().position(|&b| b == b';') {
                let entity = &input[i + 1..i + 1 + rel];
                if let Some(ch) = decode_single_entity(entity) {
                    out.push(ch);
                    i += rel + 2;
                    continue;
                }
            }
        }
        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn decode_single_entity(entity: &str) -> Option<char> {
    if let Some(hex) = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
    {
        let code = u32::from_str_radix(hex, 16).ok()?;
        return char::from_u32(code);
    }
    if let Some(dec) = entity.strip_prefix('#') {
        let code = dec.parse::<u32>().ok()?;
        return char::from_u32(code);
    }
    match entity {
        "nbsp" => Some(' '),
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "copy" => Some('©'),
        "reg" => Some('®'),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "hellip" => Some('…'),
        "middot" => Some('·'),
        "bull" => Some('•'),
        "laquo" => Some('«'),
        "raquo" => Some('»'),
        _ => None,
    }
}

pub(crate) fn extract_links(html: &str, text: &str) -> Vec<MailLink> {
    let mut links = Vec::new();
    let mut seen = std::collections::HashSet::new();

    // 1. Extract <a href="...">label</a> from HTML.
    let mut rest = html;
    while let Some(pos) = rest.to_ascii_lowercase().find("<a ") {
        rest = &rest[pos + 3..];
        let Some((tag_body, after_open)) = rest.split_once('>') else {
            break;
        };
        rest = after_open;
        let Some(url) = extract_attr(tag_body, "href") else {
            continue;
        };
        let label = after_open
            .to_ascii_lowercase()
            .find("</a>")
            .map(|end| clean_html(&after_open[..end]))
            .unwrap_or_default();
        push_safe_link(&mut links, &mut seen, label, &url);
    }

    // 2. Extract bare http/https URLs from readable text.
    for token in text.split_whitespace() {
        if token.starts_with("http://") || token.starts_with("https://") {
            let trimmed = strip_trailing_url_punct(token);
            push_safe_link(&mut links, &mut seen, String::new(), trimmed);
        }
    }

    links.truncate(12);
    links
}

fn parse_img_dimension(raw: &str) -> Option<u32> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let num = trimmed.trim_end_matches("px").trim();
    num.parse::<u32>().ok()
}

fn is_tracking_or_tiny_img(raw_tag: &str, src: &str, alt: &str) -> bool {
    let w = extract_attr(raw_tag, "width").and_then(|v| parse_img_dimension(&v));
    let h = extract_attr(raw_tag, "height").and_then(|v| parse_img_dimension(&v));
    // 过滤 1x1 追踪像素与极小装饰图标（如 <= 20px 状态小图标）
    if matches!(w, Some(0..=20)) || matches!(h, Some(0..=20)) {
        return true;
    }
    let lower_src = src.to_ascii_lowercase();
    if lower_src.contains("open.gif")
        || lower_src.contains("pixel.")
        || lower_src.contains("/pixel")
        || lower_src.contains("beacon")
        || lower_src.contains("/track/open")
        || lower_src.contains("track.gif")
    {
        return true;
    }
    // 若 alt 明确标记为装饰/空白占位且无大图尺寸
    if is_decorative_alt(alt) && w.is_none() && h.is_none() && lower_src.ends_with(".gif") {
        return true;
    }
    false
}

/// 从 HTML 提取可展示的正文图片（CID 内嵌图与安全的 HTTP/HTTPS 远程图），自动过滤追踪像素。
pub(crate) fn extract_images(
    html: &str,
    cid_images: &HashMap<String, Vec<u8>>,
) -> Vec<MailImage> {
    let mut images = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut rest = html;

    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some((raw_tag, after)) = rest.split_once('>') else {
            break;
        };
        rest = after;
        let trimmed = raw_tag.trim();
        let name = trimmed
            .split(|c: char| c.is_ascii_whitespace() || c == '/')
            .next()
            .unwrap_or_default();
        if !name.eq_ignore_ascii_case("img") {
            continue;
        }
        if is_hidden_tag(trimmed) {
            continue;
        }
        let Some(src) = extract_attr(trimmed, "src") else {
            continue;
        };
        let src = src.trim().to_owned();
        if src.is_empty() || !seen.insert(src.clone()) {
            continue;
        }
        let alt = extract_attr(trimmed, "alt").unwrap_or_default();
        if is_tracking_or_tiny_img(trimmed, &src, &alt) {
            continue;
        }
        if let Some(cid) = src.strip_prefix("cid:").or_else(|| src.strip_prefix("CID:")) {
            let key = cid.trim().trim_matches(|c| c == '<' || c == '>').to_ascii_lowercase();
            if let Some(bytes) = cid_images.get(&key) {
                images.push(MailImage {
                    src,
                    alt: alt.trim().to_owned(),
                    inline_bytes: Some(bytes.clone()),
                });
            }
        } else if let Ok(parsed) = url::Url::parse(&src)
            && matches!(parsed.scheme(), "http" | "https")
            && parsed.host_str().is_some()
        {
            images.push(MailImage {
                src: parsed.as_str().to_owned(),
                alt: alt.trim().to_owned(),
                inline_bytes: None,
            });
        }
        if images.len() >= 6 {
            break;
        }
    }
    images
}

fn push_safe_link(
    links: &mut Vec<MailLink>,
    seen: &mut std::collections::HashSet<String>,
    label: String,
    raw_url: &str,
) {
    let trimmed = raw_url.trim();
    let Ok(parsed) = url::Url::parse(trimmed) else {
        return;
    };
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return;
    }
    let normalized = parsed.as_str().to_owned();
    if !seen.insert(normalized.clone()) {
        return;
    }
    let clean_label = label.split_whitespace().collect::<Vec<_>>().join(" ");
    let final_label = if clean_label.is_empty() || clean_label.len() > 60 {
        parsed
            .host_str()
            .map(|host| format!("打开 {host}"))
            .unwrap_or_else(|| "打开链接".into())
    } else {
        clean_label
    };
    links.push(MailLink {
        label: final_label,
        url: normalized,
    });
}

fn strip_trailing_url_punct(mut url: &str) -> &str {
    loop {
        let Some(last) = url.chars().next_back() else {
            break;
        };
        if matches!(
            last,
            '.' | ',' | ';' | ':' | '!' | '?' | '。' | '，' | '；' | '：' | '！' | '？' | '"' | '\'' | '>' | ']' | '】' | '）'
        ) {
            url = &url[..url.len() - last.len_utf8()];
        } else if last == ')' {
            let opens = url.bytes().filter(|&b| b == b'(').count();
            let closes = url.bytes().filter(|&b| b == b')').count();
            if closes > opens {
                url = &url[..url.len() - 1];
            } else {
                break;
            }
        } else {
            break;
        }
    }
    url
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_headers_and_multipart_html_without_duplication() {
        let message = decode(
            b"Subject: =?UTF-8?B?6aqM6K+B56CB?=\r\n\t=?UTF-8?Q?_alert?=\r\nFrom: =?UTF-8?Q?Mail_Service?= <a@b>\r\nDate: Mon, 7 Dec 2026 03:45:00 +0800\r\nContent-Type: multipart/alternative; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nCode: 427931\r\n--x\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n<div style=\"display:none\">preheader secret</div><p>Code: <b>42=\r\n7931</b></p><script>hidden</script><a href=\"https://example.com/verify\">Verify Now</a>\r\n--x--\r\n",
        );
        assert_eq!(message.subject, "验证码 alert");
        assert_eq!(message.sender, "Mail Service");
        assert_eq!(message.date, "12-07 03:45");
        assert_eq!(message.text.matches("427931").count(), 1);
        assert!(!message.text.contains("hidden"));
        assert!(!message.text.contains("preheader"));
        assert_eq!(message.links.len(), 1);
        assert_eq!(message.links[0].label, "Verify Now");
        assert_eq!(message.links[0].url, "https://example.com/verify");
    }

    #[test]
    fn decodes_html_numeric_entities() {
        assert_eq!(decode_entities("A &amp; B &#65; &#x42; &quot;ok&quot;"), "A & B A B \"ok\"");
    }

    #[test]
    fn decodes_rfc2047_q_encoded_utf8_starting_with_equals() {
        let raw = b"From: =?utf-8?q?=E5=B0=8F=E9=BB=8E=E6=A5=A0?= <demo@example.com>\r\nSubject: =?UTF-8?Q?=E9=AA=8C=E8=AF=81=E7=A0=81?=\r\n\r\nhello";
        let msg = decode(raw);
        assert_eq!(msg.sender, "小黎楠");
        assert_eq!(msg.subject, "验证码");
    }

    #[test]
    fn extracts_content_images_and_skips_tracking_pixels() {
        let html = r#"
            <img src="https://example.com/pixel.png" width="1" height="1" />
            <img src="https://example.com/icon.png" width="16" height="16" alt="build-and-release" />
            <img src="https://example.com/banner.png" width="600" alt="Banner" />
        "#;
        let imgs = extract_images(html, &HashMap::new());
        assert_eq!(imgs.len(), 1);
        assert_eq!(imgs[0].src, "https://example.com/banner.png");
        assert_eq!(imgs[0].alt, "Banner");
    }
}
