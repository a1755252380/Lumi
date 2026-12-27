use slint::{ModelRc, VecModel};

use crate::ReleaseNoteBlock;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedBlock {
    kind: &'static str,
    indent: i32,
    marker: String,
    lead: String,
    text: String,
}

/// 将 Release Notes 的 Markdown 文本解析为 Slint 可直接渲染的结构化块列表。
pub fn parse_release_notes(input: &str) -> ModelRc<ReleaseNoteBlock> {
    let blocks = parse_blocks(input)
        .into_iter()
        .map(|block| ReleaseNoteBlock {
            kind: block.kind.into(),
            indent: block.indent,
            marker: block.marker.into(),
            lead: block.lead.into(),
            text: block.text.into(),
        })
        .collect::<Vec<_>>();
    ModelRc::new(VecModel::from(blocks))
}

fn parse_blocks(input: &str) -> Vec<ParsedBlock> {
    let normalized = input.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut blocks = Vec::new();
    let mut i = 0;

    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();

        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // 围栏代码块（``` 或 ~~~）
        if let Some((fence_char, fence_len)) = parse_fence_open(trimmed) {
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() {
                let code_trimmed = lines[i].trim();
                if is_fence_close(code_trimmed, fence_char, fence_len) {
                    i += 1;
                    break;
                }
                code_lines.push(lines[i]);
                i += 1;
            }
            blocks.push(ParsedBlock {
                kind: "code",
                indent: 0,
                marker: String::new(),
                lead: String::new(),
                text: code_lines.join("\n"),
            });
            continue;
        }

        // 分隔线（--- / *** / ___）
        if is_horizontal_rule(trimmed) {
            blocks.push(ParsedBlock {
                kind: "divider",
                indent: 0,
                marker: String::new(),
                lead: String::new(),
                text: String::new(),
            });
            i += 1;
            continue;
        }

        // ATX 标题（# ~ ######）
        if let Some((level, heading_text)) = parse_atx_heading(trimmed) {
            let kind = match level {
                1 => "h1",
                2 => "h2",
                3 => "h3",
                _ => "h4",
            };
            let cleaned = clean_inline_markdown(heading_text);
            if !cleaned.is_empty() {
                blocks.push(ParsedBlock {
                    kind,
                    indent: 0,
                    marker: String::new(),
                    lead: String::new(),
                    text: cleaned,
                });
            }
            i += 1;
            continue;
        }

        // 引用块（连续 > 行合并）
        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            while i < lines.len() {
                let q_trimmed = lines[i].trim_start();
                if let Some(rest) = q_trimmed.strip_prefix('>') {
                    let content = rest.strip_prefix(' ').unwrap_or(rest);
                    quote_lines.push(clean_inline_markdown(content));
                    i += 1;
                } else {
                    break;
                }
            }
            let text = quote_lines.join("\n").trim().to_string();
            if !text.is_empty() {
                blocks.push(ParsedBlock {
                    kind: "quote",
                    indent: 0,
                    marker: String::new(),
                    lead: String::new(),
                    text,
                });
            }
            continue;
        }

        // 无序 / 有序列表项
        if let Some((indent, marker, raw_body)) = parse_list_item(line) {
            let body_with_task = replace_task_prefix(raw_body);
            let (lead, text) = split_bold_lead(&body_with_task);
            blocks.push(ParsedBlock {
                kind: "bullet",
                indent,
                marker,
                lead,
                text,
            });
            i += 1;
            continue;
        }

        // 普通段落（连续非空且非其他块级语法的行合并）
        let mut para_lines = Vec::new();
        while i < lines.len() {
            let p_line = lines[i];
            let p_trimmed = p_line.trim();
            if p_trimmed.is_empty()
                || parse_fence_open(p_trimmed).is_some()
                || is_horizontal_rule(p_trimmed)
                || parse_atx_heading(p_trimmed).is_some()
                || p_trimmed.starts_with('>')
                || parse_list_item(p_line).is_some()
            {
                break;
            }
            para_lines.push(clean_inline_markdown(p_trimmed));
            i += 1;
        }
        let text = para_lines.join("\n").trim().to_string();
        if !text.is_empty() {
            blocks.push(ParsedBlock {
                kind: "paragraph",
                indent: 0,
                marker: String::new(),
                lead: String::new(),
                text,
            });
        }
    }

    blocks
}

fn parse_fence_open(trimmed: &str) -> Option<(char, usize)> {
    let mut chars = trimmed.chars();
    let first = chars.next()?;
    if first != '`' && first != '~' {
        return None;
    }
    let count = trimmed.chars().take_while(|&c| c == first).count();
    if count >= 3 {
        Some((first, count))
    } else {
        None
    }
}

fn is_fence_close(trimmed: &str, fence_char: char, min_len: usize) -> bool {
    let count = trimmed.chars().take_while(|&c| c == fence_char).count();
    count >= min_len && trimmed[count * fence_char.len_utf8()..].trim().is_empty()
}

fn is_horizontal_rule(trimmed: &str) -> bool {
    let mut marker = None;
    let mut count = 0usize;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            continue;
        }
        if matches!(ch, '-' | '*' | '_') {
            match marker {
                None => marker = Some(ch),
                Some(m) if m == ch => {}
                _ => return false,
            }
            count += 1;
        } else {
            return false;
        }
    }
    count >= 3
}

fn parse_atx_heading(trimmed: &str) -> Option<(usize, &str)> {
    let level = trimmed.bytes().take_while(|&b| b == b'#').count();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &trimmed[level..];
    if !rest.is_empty() && !rest.starts_with(' ') && !rest.starts_with('\t') {
        return None;
    }
    let mut text = rest.trim();
    // 去除 ATX 标题末尾可选的闭合 `#` 序列（前面须有空白或就是整个文本）。
    let without_hashes = text.trim_end_matches('#');
    if without_hashes.len() < text.len()
        && (without_hashes.is_empty() || without_hashes.ends_with([' ', '\t']))
    {
        text = without_hashes.trim_end();
    }
    Some((level, text))
}

fn parse_list_item(line: &str) -> Option<(i32, String, &str)> {
    let mut indent_cols = 0usize;
    let mut byte_idx = 0usize;
    for (idx, ch) in line.char_indices() {
        match ch {
            ' ' => {
                indent_cols += 1;
                byte_idx = idx + 1;
            }
            '\t' => {
                indent_cols += 2;
                byte_idx = idx + 1;
            }
            _ => {
                byte_idx = idx;
                break;
            }
        }
    }
    let rest = &line[byte_idx..];
    let indent = (indent_cols / 2).min(2) as i32;

    // 无序列表：- / * / + 后接空白
    let bytes = rest.as_bytes();
    if bytes.len() >= 2 && matches!(bytes[0], b'-' | b'*' | b'+') && matches!(bytes[1], b' ' | b'\t')
    {
        let marker = match indent {
            0 => "•",
            1 => "◦",
            _ => "▪",
        };
        return Some((indent, marker.to_string(), rest[2..].trim_start()));
    }

    // 有序列表：数字 + '.' / ')' 后接空白
    let digit_len = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
    if digit_len > 0
        && bytes.len() >= digit_len + 2
        && matches!(bytes[digit_len], b'.' | b')')
        && matches!(bytes[digit_len + 1], b' ' | b'\t')
    {
        let marker = format!("{}.", &rest[..digit_len]);
        return Some((
            indent,
            marker,
            rest[digit_len + 2..].trim_start(),
        ));
    }

    None
}

fn replace_task_prefix(body: &str) -> String {
    if let Some(rest) = body.strip_prefix("[ ] ") {
        format!("☐ {rest}")
    } else if let Some(rest) = body
        .strip_prefix("[x] ")
        .or_else(|| body.strip_prefix("[X] "))
    {
        format!("☑ {rest}")
    } else {
        body.to_string()
    }
}

fn split_bold_lead(body: &str) -> (String, String) {
    let candidates = ["**", "__"];
    for delim in candidates {
        if let Some(after_open) = body.strip_prefix(delim)
            && let Some(close_idx) = after_open.find(delim)
        {
            let raw_lead = &after_open[..close_idx];
            let after_close = &after_open[close_idx + delim.len()..];
            let after_colon = after_close
                .strip_prefix('：')
                .or_else(|| after_close.strip_prefix(':'));
            if let Some(rest) = after_colon {
                let lead = clean_inline_markdown(raw_lead).trim().to_string();
                let text = clean_inline_markdown(rest.trim_start());
                if !lead.is_empty() && lead.chars().count() <= 40 && !text.trim().is_empty() {
                    return (lead, text);
                }
            }
        }
    }
    (String::new(), clean_inline_markdown(body))
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn clean_inline_markdown(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let len = chars.len();
    let mut i = 0;

    while i < len {
        let ch = chars[i];

        // 转义字符
        if ch == '\\'
            && i + 1 < len
            && matches!(chars[i + 1], '*' | '_' | '`' | '#' | '[' | ']' | '\\')
        {
            out.push(chars[i + 1]);
            i += 2;
            continue;
        }

        // <br> / <br/> / <br />
        if ch == '<'
            && let Some(br_len) = match_br_tag(&chars[i..])
        {
            out.push('\n');
            i += br_len;
            continue;
        }

        // 图片 ![alt](url) -> alt
        if ch == '!'
            && i + 1 < len
            && chars[i + 1] == '['
            && let Some((label, end_idx)) = parse_link_or_image(&chars, i + 1)
        {
            out.push_str(&clean_inline_markdown(&label));
            i = end_idx;
            continue;
        }

        // 链接 [label](url) -> label
        if ch == '['
            && let Some((label, end_idx)) = parse_link_or_image(&chars, i)
        {
            out.push_str(&clean_inline_markdown(&label));
            i = end_idx;
            continue;
        }

        // 行内代码 `code`
        if ch == '`' {
            let tick_count = chars[i..].iter().take_while(|&&c| c == '`').count();
            if let Some(close_rel) = find_exact_ticks(&chars[i + tick_count..], tick_count) {
                let code_slice = &chars[i + tick_count..i + tick_count + close_rel];
                let code_str: String = code_slice.iter().collect();
                out.push_str(&code_str);
                i += tick_count + close_rel + tick_count;
                continue;
            }
        }

        // ***text***
        if starts_with_seq(&chars, i, &['*', '*', '*'])
            && let Some(close_idx) = find_seq(&chars, i + 3, &['*', '*', '*'])
            && close_idx > i + 3
        {
            let inner: String = chars[i + 3..close_idx].iter().collect();
            out.push_str(&clean_inline_markdown(&inner));
            i = close_idx + 3;
            continue;
        }

        // **text**
        if starts_with_seq(&chars, i, &['*', '*'])
            && let Some(close_idx) = find_seq(&chars, i + 2, &['*', '*'])
            && close_idx > i + 2
        {
            let inner: String = chars[i + 2..close_idx].iter().collect();
            out.push_str(&clean_inline_markdown(&inner));
            i = close_idx + 2;
            continue;
        }

        // ~~text~~
        if starts_with_seq(&chars, i, &['~', '~'])
            && let Some(close_idx) = find_seq(&chars, i + 2, &['~', '~'])
            && close_idx > i + 2
        {
            let inner: String = chars[i + 2..close_idx].iter().collect();
            out.push_str(&clean_inline_markdown(&inner));
            i = close_idx + 2;
            continue;
        }

        // __text__（避免误伤 snake_case）
        if starts_with_seq(&chars, i, &['_', '_'])
            && (i == 0 || !is_word_char(chars[i - 1]))
            && let Some(close_idx) = find_seq(&chars, i + 2, &['_', '_'])
            && close_idx > i + 2
            && (close_idx + 2 >= len || !is_word_char(chars[close_idx + 2]))
        {
            let inner: String = chars[i + 2..close_idx].iter().collect();
            out.push_str(&clean_inline_markdown(&inner));
            i = close_idx + 2;
            continue;
        }

        // *text*（开闭 * 须贴近非空白字符）
        if ch == '*'
            && i + 1 < len
            && !chars[i + 1].is_whitespace()
            && let Some(close_idx) = find_single_asterisk(&chars, i + 1)
            && close_idx > i + 1
            && !chars[close_idx - 1].is_whitespace()
        {
            let inner: String = chars[i + 1..close_idx].iter().collect();
            out.push_str(&clean_inline_markdown(&inner));
            i = close_idx + 1;
            continue;
        }

        out.push(ch);
        i += 1;
    }

    out
}

fn match_br_tag(slice: &[char]) -> Option<usize> {
    let probe: String = slice.iter().take(6).collect();
    let lower = probe.to_ascii_lowercase();
    for tag in ["<br />", "<br/>", "<br>"] {
        if lower.starts_with(tag) {
            return Some(tag.len());
        }
    }
    None
}

fn parse_link_or_image(chars: &[char], open_bracket: usize) -> Option<(String, usize)> {
    let mut depth = 0usize;
    let mut close_bracket = None;
    for (idx, &ch) in chars.iter().enumerate().skip(open_bracket) {
        if ch == '[' {
            depth += 1;
        } else if ch == ']' {
            depth -= 1;
            if depth == 0 {
                close_bracket = Some(idx);
                break;
            }
        }
    }
    let close_bracket = close_bracket?;
    if close_bracket + 1 >= chars.len() || chars[close_bracket + 1] != '(' {
        return None;
    }
    let mut paren_depth = 0usize;
    let mut close_paren = None;
    for (idx, &ch) in chars.iter().enumerate().skip(close_bracket + 1) {
        if ch == '(' {
            paren_depth += 1;
        } else if ch == ')' {
            paren_depth -= 1;
            if paren_depth == 0 {
                close_paren = Some(idx);
                break;
            }
        }
    }
    let close_paren = close_paren?;
    let label: String = chars[open_bracket + 1..close_bracket].iter().collect();
    Some((label, close_paren + 1))
}

fn find_exact_ticks(slice: &[char], tick_count: usize) -> Option<usize> {
    let mut i = 0;
    while i < slice.len() {
        if slice[i] == '`' {
            let run = slice[i..].iter().take_while(|&&c| c == '`').count();
            if run == tick_count {
                return Some(i);
            }
            i += run;
        } else {
            i += 1;
        }
    }
    None
}

fn starts_with_seq(chars: &[char], start: usize, seq: &[char]) -> bool {
    start + seq.len() <= chars.len() && &chars[start..start + seq.len()] == seq
}

fn find_seq(chars: &[char], start: usize, seq: &[char]) -> Option<usize> {
    let mut i = start;
    while i + seq.len() <= chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if &chars[i..i + seq.len()] == seq {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn find_single_asterisk(chars: &[char], start: usize) -> Option<usize> {
    let mut i = start;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if chars[i] == '*' {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_returns_no_blocks() {
        assert!(parse_blocks("").is_empty());
        assert!(parse_blocks("   \n\r\n  ").is_empty());
    }

    #[test]
    fn parses_headings_quote_divider_and_levels() {
        let md = "\
# H1 标题\r\n\
## H2 标题 ##\r\n\
### ✨ 新增功能\r\n\
#### 1. 桌面歌词\r\n\
##### 五级标题\r\n\
\r\n\
> 第一行 `v3.2.1` **重点**\r\n\
> 第二行说明\r\n\
\r\n\
---\r\n\
* * *";
        let blocks = parse_blocks(md);
        assert_eq!(blocks.len(), 8);
        assert_eq!(blocks[0].kind, "h1");
        assert_eq!(blocks[0].text, "H1 标题");
        assert_eq!(blocks[1].kind, "h2");
        assert_eq!(blocks[1].text, "H2 标题");
        assert_eq!(blocks[2].kind, "h3");
        assert_eq!(blocks[2].text, "✨ 新增功能");
        assert_eq!(blocks[3].kind, "h4");
        assert_eq!(blocks[3].text, "1. 桌面歌词");
        assert_eq!(blocks[4].kind, "h4");
        assert_eq!(blocks[4].text, "五级标题");
        assert_eq!(blocks[5].kind, "quote");
        assert_eq!(blocks[5].text, "第一行 v3.2.1 重点\n第二行说明");
        assert_eq!(blocks[6].kind, "divider");
        assert_eq!(blocks[7].kind, "divider");
    }

    #[test]
    fn parses_nested_lists_ordered_and_bold_leads() {
        let md = concat!(
            "- **共享富歌词内核**：共用同一份 `歌词` 数据。\n",
            "  - 子项 *斜体* 说明\n",
            "    - 三级项目\n",
            "- [x] 已完成任务\n",
            "- [ ] 待办任务\n",
            "- **普通没有冒号的加粗**\n",
            "1. 第一步：执行操作"
        );
        let blocks = parse_blocks(md);
        assert_eq!(blocks.len(), 7);

        assert_eq!(blocks[0].kind, "bullet");
        assert_eq!(blocks[0].indent, 0);
        assert_eq!(blocks[0].marker, "•");
        assert_eq!(blocks[0].lead, "共享富歌词内核");
        assert_eq!(blocks[0].text, "共用同一份 歌词 数据。");

        assert_eq!(blocks[1].indent, 1);
        assert_eq!(blocks[1].marker, "◦");
        assert_eq!(blocks[1].lead, "");
        assert_eq!(blocks[1].text, "子项 斜体 说明");

        assert_eq!(blocks[2].indent, 2);
        assert_eq!(blocks[2].marker, "▪");

        assert_eq!(blocks[3].text, "☑ 已完成任务");
        assert_eq!(blocks[4].text, "☐ 待办任务");

        assert_eq!(blocks[5].lead, "");
        assert_eq!(blocks[5].text, "普通没有冒号的加粗");

        assert_eq!(blocks[6].marker, "1.");
        assert_eq!(blocks[6].text, "第一步：执行操作");
    }

    #[test]
    fn parses_code_fence_and_cleans_inline_syntax() {
        let md = "\
查看 [发布页](https://example.com) 与 ![图标](icon.png) 以及 ~~旧文案~~。\n\
保留 snake_case 和 \\*星号\\*。\n\
```toml\n\
version = \"3.2.1\"\n\
```";
        let blocks = parse_blocks(md);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[0].kind, "paragraph");
        assert_eq!(
            blocks[0].text,
            "查看 发布页 与 图标 以及 旧文案。\n保留 snake_case 和 *星号*。"
        );
        assert_eq!(blocks[1].kind, "code");
        assert_eq!(blocks[1].text, "version = \"3.2.1\"");
    }

    #[test]
    fn preserves_snake_case_while_stripping_dunder_emphasis() {
        assert_eq!(
            clean_inline_markdown("a_b_c 和 foo__bar__baz 与 __重点__"),
            "a_b_c 和 foo__bar__baz 与 重点"
        );
        assert_eq!(clean_inline_markdown("第一行<br/>第二行"), "第一行\n第二行");
    }

    #[test]
    fn parses_real_release_notes_snippet() {
        let sample = "\
# Lumi 微光 v3.2.1 更新说明\n\
\n\
> `v3.2.1`（合并原 `v3.1.0` / `v3.2.0` 与最新增量更新）带来 **桌面歌词全链路与多屏同步**。\n\
\n\
---\n\
\n\
### ✨ 新增功能\n\
\n\
#### 1. 桌面歌词（全新模块与多屏同步）\n\
- **共享富歌词内核**：灵动岛、桌面歌词栏与歌词小组件共用同一份歌词数据。";
        let blocks = parse_blocks(sample);
        assert_eq!(blocks.len(), 6);
        assert_eq!(blocks[0].kind, "h1");
        assert_eq!(blocks[1].kind, "quote");
        assert!(!blocks[1].text.contains('`'));
        assert!(!blocks[1].text.contains("**"));
        assert_eq!(blocks[2].kind, "divider");
        assert_eq!(blocks[3].kind, "h3");
        assert_eq!(blocks[4].kind, "h4");
        assert_eq!(blocks[5].kind, "bullet");
        assert_eq!(blocks[5].lead, "共享富歌词内核");
    }
}
