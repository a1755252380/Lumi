use std::collections::HashSet;

const POSITIVE: &[&str] = &[
    "验证码", "校验码", "动态密码", "动态码", "登录码", "安全码", "确认码", "一次性密码",
    "一次性代码", "認証コード", "確認コード", "인증번호", "인증코드",
    "verification code", "verify code", "security code", "login code", "sign-in code",
    "signin code", "authentication code", "auth code", "confirmation code", "confirm code",
    "one-time", "onetime", "passcode", "otp", "your code", "access code", "verification pin",
    "2fa code", "mfa code", "device verification",
];

/// 用于主题预判（列表筛选与上下文加权）的更广泛验证类关键词。
const SUBJECT_HINTS: &[&str] = &[
    "verify your", "verify device", "verify email", "verify account", "confirm your",
    "login verification", "sign in", "sign-in", "two-factor", "2fa",
    "安全验证", "身份验证", "登录验证", "邮箱验证", "设备验证", "账号验证", "二次验证",
];

const NEGATIVE: &[&str] = &[
    "订单号", "订单编号", "运单号", "快递单号", "物流单号", "交易号", "支付金额", "手机号",
    "会议号", "尾号", "邮编", "版本号", "工单号", "order #", "order number", "order id",
    "tracking #", "tracking number", "invoice #", "invoice number", "reference number",
    "phone number", "amount", "zip code", "postal code",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpMatch {
    pub code: String,
    pub explicit_ttl_secs: Option<u32>,
}

pub fn extract(subject: &str, body: &str) -> Option<String> {
    extract_detailed(subject, body, None).map(|m| m.code)
}

pub fn extract_detailed(subject: &str, body: &str, html: Option<&str>) -> Option<OtpMatch> {
    extract_detailed_with_keywords(subject, body, html, &[])
}

pub fn extract_detailed_with_keywords(
    subject: &str,
    body: &str,
    html: Option<&str>,
    extra_keywords: &[String],
) -> Option<OtpMatch> {
    let norm_subject = normalize_text(subject);
    let norm_body: String = normalize_text(body).chars().take(6000).collect();
    let emphasized = html.map(extract_html_emphasized).unwrap_or_default();
    let custom_lower: Vec<String> = extra_keywords
        .iter()
        .map(|k| normalize_text(k).trim().to_lowercase())
        .filter(|k| !k.is_empty())
        .collect();

    let has_subject_context = subject_has_context(&norm_subject)
        || custom_lower
            .iter()
            .any(|word| norm_subject.to_lowercase().contains(word.as_str()));
    let body_lines: Vec<&str> = norm_body
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();

    let mut all_candidates: Vec<(String, i32)> = Vec::new();
    for line in norm_subject.lines() {
        all_candidates.extend(candidates(
            line,
            2,
            has_subject_context,
            false,
            false,
            &emphasized,
            &custom_lower,
        ));
    }

    for (idx, line) in body_lines.iter().enumerate() {
        // 检查相邻前后行是否存在验证提示语（解决 HTML 换行把提示语和验证码拆到不同行的问题）
        let prev_has_positive = (1..=2usize).any(|back| {
            idx >= back
                && line_has_positive(body_lines[idx - back], &custom_lower)
                && !line_has_negative(body_lines[idx - back])
        });
        let next_has_positive = idx + 1 < body_lines.len()
            && line_has_positive(body_lines[idx + 1], &custom_lower)
            && !line_has_negative(body_lines[idx + 1]);
        let prev_has_negative = idx >= 1 && line_has_negative(body_lines[idx - 1]);
        all_candidates.extend(candidates(
            line,
            0,
            has_subject_context,
            (prev_has_positive || next_has_positive) && !prev_has_negative,
            prev_has_negative,
            &emphasized,
            &custom_lower,
        ));
    }

    let best = all_candidates.into_iter().max_by_key(|(_, score)| *score)?;

    let explicit_ttl_secs = extract_explicit_ttl(&norm_body, &best.0)
        .or_else(|| extract_explicit_ttl(&norm_subject, &best.0));

    Some(OtpMatch {
        code: best.0,
        explicit_ttl_secs,
    })
}

/// 检查发件人或来源是否命中用户配置的忽略黑名单（大小写不敏感子串匹配）。
pub fn sender_is_ignored(sender: &str, source: &str, ignored: &[String]) -> bool {
    if ignored.is_empty() {
        return false;
    }
    let sender_lower = sender.to_lowercase();
    let source_lower = source.to_lowercase();
    ignored.iter().any(|rule| {
        let pat = rule.trim().to_lowercase();
        !pat.is_empty() && (sender_lower.contains(&pat) || source_lower.contains(&pat))
    })
}

fn line_has_positive(line: &str, custom_lower: &[String]) -> bool {
    let lower = line.to_lowercase();
    POSITIVE.iter().any(|word| {
        if *word == "otp" {
            lower
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|part| part == "otp")
        } else {
            lower.contains(word)
        }
    }) || custom_lower.iter().any(|word| lower.contains(word.as_str()))
}

fn line_has_negative(line: &str) -> bool {
    let lower = line.to_lowercase();
    NEGATIVE.iter().any(|word| lower.contains(word))
}

pub(crate) fn subject_has_context(subject: &str) -> bool {
    let subject = normalize_text(subject).to_lowercase();
    POSITIVE.iter().chain(SUBJECT_HINTS.iter()).any(|word| {
        if *word == "otp" {
            subject
                .split(|ch: char| !ch.is_ascii_alphanumeric())
                .any(|part| part == "otp")
        } else {
            subject.contains(word)
        }
    })
}

fn normalize_text(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            !matches!(
                ch,
                '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}' | '\u{00AD}'
            )
        })
        .map(|ch| match ch {
            '\u{3000}' | '\u{00A0}' => ' ',
            '\u{FF10}'..='\u{FF19}' => char::from_u32(ch as u32 - 0xFF10 + '0' as u32).unwrap_or(ch),
            '\u{FF21}'..='\u{FF3A}' => char::from_u32(ch as u32 - 0xFF21 + 'A' as u32).unwrap_or(ch),
            '\u{FF41}'..='\u{FF5A}' => char::from_u32(ch as u32 - 0xFF41 + 'a' as u32).unwrap_or(ch),
            _ => ch,
        })
        .collect()
}

/// 去除一小段 HTML 内的嵌套标签，返回纯文本内容。
fn strip_inline_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    for ch in input.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Extract short alphanumeric tokens wrapped in <b>/<strong>/<h1>..<h6> or large-font/spaced containers.
fn extract_html_emphasized(html: &str) -> HashSet<String> {
    let mut set = HashSet::new();
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        rest = &rest[open + 1..];
        let Some((tag, after)) = rest.split_once('>') else {
            break;
        };
        rest = after;
        let lower = tag.trim().to_ascii_lowercase();
        let name = lower.split_ascii_whitespace().next().unwrap_or_default();
        let is_emph = matches!(name, "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "code")
            || (matches!(name, "span" | "div" | "p" | "td") && has_emphasis_style(&lower));
        if !is_emph {
            continue;
        }
        let close_tag = format!("</{name}>");
        if let Some(close_pos) = after.to_ascii_lowercase().find(&close_tag)
            && close_pos <= 512
        {
            let plain = strip_inline_tags(&after[..close_pos]);
            let inner = normalize_text(&plain);
            let compact: String = inner
                .trim()
                .chars()
                .filter(|&c| c != ' ' && c != '-')
                .collect();
            if (4..=8).contains(&compact.len())
                && compact.bytes().all(|b| b.is_ascii_alphanumeric())
                && compact.bytes().any(|b| b.is_ascii_digit())
            {
                set.insert(compact);
            }
        }
    }
    set
}

fn has_emphasis_style(lower_tag: &str) -> bool {
    let compact: String = lower_tag.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    if compact.contains("letter-spacing:") {
        return true;
    }
    let Some(pos) = compact.find("font-size:") else {
        return false;
    };
    let rest = &compact[pos + "font-size:".len()..];
    let num_str: String = rest
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let unit = &rest[num_str.len()..];
    let Ok(val) = num_str.parse::<f32>() else {
        return false;
    };
    if unit.starts_with("px") {
        (18.0..=64.0).contains(&val)
    } else if unit.starts_with("pt") {
        (14.0..=48.0).contains(&val)
    } else if unit.starts_with("em") || unit.starts_with("rem") {
        (1.3..=4.0).contains(&val)
    } else {
        false
    }
}

/// 识别带空格或短横线分隔的纯数字验证码（如 `123 456`、`123-456`、`1 2 3 4 5 6`）。
fn grouped_digit_candidate(line: &str) -> Option<String> {
    let trimmed = line.trim();
    if trimmed.len() > 24 {
        return None;
    }
    let parts: Vec<&str> = if trimmed.contains('-') {
        trimmed.split('-').collect()
    } else if trimmed.contains(' ') {
        trimmed.split_whitespace().collect()
    } else {
        return None;
    };
    if parts.len() < 2 || parts.len() > 8 {
        return None;
    }
    // 排除日期（2026-12-13）与手机号/电话号（555-416-7892）
    if parts[0].len() == 4
        && parts[0]
            .parse::<u16>()
            .is_ok_and(|year| (1900..=2099).contains(&year))
    {
        return None;
    }
    if !parts
        .iter()
        .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    let joined: String = parts.concat();
    if (4..=8).contains(&joined.len()) {
        Some(joined)
    } else {
        None
    }
}

fn candidates(
    line: &str,
    bonus: i32,
    subject_context: bool,
    neighbor_positive: bool,
    neighbor_negative: bool,
    emphasized: &HashSet<String>,
    custom_lower: &[String],
) -> Vec<(String, i32)> {
    let mut result = Vec::new();
    let trimmed = line.trim();

    // 整行是分组数字验证码（如 `123 456`、`123-456`、`1 2 3 4 5 6`）
    if let Some(joined) = grouped_digit_candidate(trimmed) {
        let mut score = if neighbor_positive {
            11
        } else if subject_context {
            9
        } else {
            0
        };
        if emphasized.contains(&joined) && (score > 0 || subject_context || neighbor_positive) {
            score += 6;
        }
        if neighbor_negative {
            score -= 12;
        }
        if score >= 8 {
            result.push((joined, score + bonus));
        }
    }

    let bytes = line.as_bytes();
    let mut start = 0;
    while start < bytes.len() {
        if !bytes[start].is_ascii_alphanumeric() {
            start += 1;
            continue;
        }
        let mut end = start + 1;
        while end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
            end += 1;
        }
        let token = &line[start..end];
        let digits = token.bytes().filter(u8::is_ascii_digit).count();
        let previous = line[..start].chars().next_back();
        let next = line[end..].chars().next();
        if (4..=8).contains(&token.len())
            && digits > 0
            && !matches!(previous, Some('$' | '¥' | '￥' | '€' | '£' | '.' | '/' | '@' | '#'))
            && !matches!(next, Some('%' | '/' | '@' | '元' | '年'))
            && !(next == Some('.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit))
            && !(previous == Some('-') && start >= 2 && bytes[start - 2].is_ascii_digit())
            && !(next == Some('-') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit))
            && !line[..start]
                .split_whitespace()
                .next_back()
                .is_some_and(|word| word.contains("://"))
        {
            let before = line[..start].to_lowercase();
            let after = line[end..].to_lowercase();
            let positive_before = POSITIVE
                .iter()
                .copied()
                .chain(custom_lower.iter().map(String::as_str))
                .filter_map(|word| {
                    before
                        .rfind(word)
                        .map(|at| before[at + word.len()..].chars().count())
                })
                .min();
            let positive_after = POSITIVE
                .iter()
                .copied()
                .chain(custom_lower.iter().map(String::as_str))
                .filter_map(|word| after.find(word).map(|at| after[..at].chars().count()))
                .min();
            let negative = NEGATIVE
                .iter()
                .filter_map(|word| {
                    before
                        .rfind(word)
                        .map(|at| before[at + word.len()..].chars().count())
                })
                .min();
            let is_standalone = trimmed.eq_ignore_ascii_case(token);
            let mut score = match (positive_before, positive_after) {
                (Some(0..=12), _) => 12,
                (Some(13..=27), _) => 8,
                (_, Some(0..=12)) => 9,
                _ if is_standalone && neighbor_positive => 11,
                _ if is_standalone && subject_context => 8,
                _ if neighbor_positive && emphasized.contains(token) => 9,
                _ => 0,
            };
            if emphasized.contains(token) && (score > 0 || subject_context || neighbor_positive) {
                score += 6;
            }
            if negative.is_some_and(|distance| {
                distance <= 16 && positive_before.is_none_or(|positive| distance < positive)
            }) {
                score -= 14;
            }
            if is_standalone && neighbor_negative && positive_before.is_none() {
                score -= 12;
            }
            if token.len() == 4
                && token
                    .parse::<u16>()
                    .is_ok_and(|year| (1900..=2099).contains(&year))
            {
                score -= if positive_before.is_some_and(|distance| distance <= 4) {
                    2
                } else {
                    9
                };
            }
            if digits == 1 && token.bytes().any(|byte| byte.is_ascii_lowercase()) {
                score -= 8;
            }
            if score >= 8 {
                result.push((token.to_owned(), score + bonus));
            }
        }
        start = end;
    }
    result
}

/// Extract explicit relative OTP validity duration (in seconds, capped at 3600s) from the same sentence.
fn extract_explicit_ttl(text: &str, code: &str) -> Option<u32> {
    let at = text.find(code)?;
    // Take a local window of up to 200 chars around the code.
    let start = text[..at]
        .char_indices()
        .rev()
        .nth(80)
        .map_or(0, |(idx, _)| idx);
    let end = text[at..]
        .char_indices()
        .nth(160)
        .map_or(text.len(), |(idx, _)| at + idx);
    let window = &text[start..end];
    let lower = window.to_lowercase();

    // Check validity cues to avoid matching unrelated durations.
    let has_cue = [
        "有效", "过期", "失效", "内使用", "内输入", "valid for", "expires in", "expire in",
        "within",
    ]
    .iter()
    .any(|cue| lower.contains(cue));
    if !has_cue {
        return None;
    }

    let mut found = None;
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut j = i + 1;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        let num_str = &lower[i..j];
        if num_str != code {
            if let Ok(val) = num_str.parse::<u32>()
                && val > 0
            {
                let after = lower[j..].trim_start();
                let secs = if after.starts_with("秒")
                    || after.starts_with("sec")
                    || after.starts_with("s ")
                {
                    Some(val)
                } else if after.starts_with("分钟")
                    || after.starts_with("分")
                    || after.starts_with("min")
                {
                    val.checked_mul(60)
                } else if after.starts_with("小时") || after.starts_with("hour") || after.starts_with("hr") {
                    val.checked_mul(3600)
                } else {
                    None
                };
                if let Some(secs) = secs.filter(|&s| (10..=3600).contains(&s)) {
                    if found.is_some() && found != Some(secs) {
                        // Ambiguous multiple durations.
                        return None;
                    }
                    found = Some(secs);
                }
            }
        }
        i = j;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::{extract, extract_detailed};

    #[test]
    fn recognizes_bilingual_codes_and_rejects_distractors() {
        let cases = [
            ("验证码", "您的验证码为 123456，5 分钟内有效。", Some("123456")),
            ("账号安全", "【示例】验证码：618395。请勿转发。", Some("618395")),
            ("登录验证", "登录码 4382，十分钟内有效。", Some("4382")),
            ("登录验证码", "986411", Some("986411")),
            ("安全提醒", "动态密码 557732，勿告诉他人。", Some("557732")),
            ("注册", "校验码是 7845，订单号 792451。", Some("7845")),
            ("支付确认", "支付金额 ¥99.90，安全码：444987。", Some("444987")),
            ("2026 年度服务", "验证码 411239；订单号 9938442。", Some("411239")),
            ("验证码 834129", "我们收到了登录请求。", Some("834129")),
            ("服务通知", "验证码：DB93c2。手机号 13912345678。", Some("DB93c2")),
            ("Login attempt", "Your verification code is 417826.", Some("417826")),
            ("Sign-in code", "317821", Some("317821")),
            ("Account security", "One-time passcode: 7189. Do not share it.", Some("7189")),
            ("Email confirmation", "Confirmation code: X7P92L", Some("X7P92L")),
            ("OTP request", "Your OTP is 289913. Ref: 2026.", Some("289913")),
            ("Authentication code 748123", "", Some("748123")),
            ("Sign-in", "Use 719238 as your verification code.", Some("719238")),
            ("Verify your identity", "Your security code: 57621038", Some("57621038")),
            ("Message", "Invoice number: 412390. Login code: 441981.", Some("441981")),
            ("Security alert", "Your code is 957423. Expires in 10 minutes.", Some("957423")),
            ("Log in", "Verification PIN: 6741.", Some("6741")),
            ("Login", "Your passcode is aB2f91.", Some("aB2f91")),
            ("Login", "Verification code: WXQ7", Some("WXQ7")),
            ("身份验证", "验证码：2026。", Some("2026")),
            ("全角测试", "您的验证码为 １２３４５６，请尽快输入。", Some("123456")),
            ("订单通知", "订单编号 832479；运单号 61924310。", None),
            ("2026 新年快乐", "祝你 2025 年万事如意。", None),
            ("Invoice", "Invoice #905832; amount $1234.60.", None),
            ("Tracking update", "Tracking number 34778912.", None),
            ("Contact", "Phone number 555-416-7892.", None),
            ("验证码服务", "订单号 437992。", None),
            ("OTP newsletter", "The 2026 guide to shipping prices.", None),
            ("Account", "Read the policy at https://example.com/verify/654321.", None),
            ("安全提醒", "手机号 13801234567。", None),
        ];
        for (subject, body, expected) in cases {
            assert_eq!(extract(subject, body).as_deref(), expected, "{subject} | {body}");
        }
    }

    #[test]
    fn extracts_explicit_ttl_and_html_emphasis() {
        let m = extract_detailed(
            "安全验证",
            "您的验证码为 654321，有效期为 3 分钟。",
            Some("<span style=\"font-size: 28px\">654321</span>"),
        )
        .unwrap();
        assert_eq!(m.code, "654321");
        assert_eq!(m.explicit_ttl_secs, Some(180));

        let m2 = extract_detailed(
            "Login",
            "Your verification code is 998877. Expires in 45 seconds.",
            None,
        )
        .unwrap();
        assert_eq!(m2.code, "998877");
        assert_eq!(m2.explicit_ttl_secs, Some(45));
    }

    #[test]
    fn recognizes_multiline_grouped_and_github_verify_device() {
        assert!(super::subject_has_context("[GitHub] Please verify your device"));
        assert_eq!(
            extract(
                "[GitHub] Please verify your device",
                "Device: Chrome on Android\nVerification code: 053433",
            )
            .as_deref(),
            Some("053433")
        );
        // 提示词与验证码分处两行，且主题不含“验证码”字样
        assert_eq!(
            extract(
                "账号安全提醒",
                "您正在登录，您的验证码如下：\n\n847291\n\n请在 5 分钟内使用。",
            )
            .as_deref(),
            Some("847291")
        );
        // 带空格与短横线分隔的验证码
        assert_eq!(
            extract("Sign in", "Your verification code is:\n123 456"),
            Some("123456".into())
        );
        assert_eq!(
            extract("Sign in", "Your login code:\n918-273"),
            Some("918273".into())
        );
        assert_eq!(
            extract("Sign in", "Verification code:\n4 8 2 9 1 0"),
            Some("482910".into())
        );
        // 嵌套 HTML 强调标签
        let m = extract_detailed(
            "安全通知",
            "您的验证码为\n551920",
            Some(r#"<td style="letter-spacing: 4px"><span><strong>551920</strong></span></td>"#),
        )
        .unwrap();
        assert_eq!(m.code, "551920");

        // 自定义关键词与发件人屏蔽规则
        let custom = vec!["动态口令".to_owned()];
        assert_eq!(
            super::extract_detailed_with_keywords("内网登录", "本次动态口令：739201", None, &custom)
                .map(|m| m.code),
            Some("739201".into())
        );
        assert!(super::sender_is_ignored(
            "Marketing Team",
            "promo@example.com",
            &["marketing".into()]
        ));
        assert!(!super::sender_is_ignored(
            "GitHub",
            "noreply@github.com",
            &["marketing".into()]
        ));
    }
}
