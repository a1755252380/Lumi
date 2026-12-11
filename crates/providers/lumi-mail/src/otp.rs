use std::collections::HashSet;

const POSITIVE: &[&str] = &[
    "验证码", "校验码", "动态密码", "登录码", "安全码", "一次性密码", "認証コード", "인증번호",
    "verification code", "security code", "login code", "sign-in code", "authentication code",
    "confirmation code", "one-time", "passcode", "otp", "your code", "verification pin",
];

const NEGATIVE: &[&str] = &[
    "订单号", "订单编号", "运单号", "快递单号", "物流单号", "交易号", "支付金额", "手机号",
    "会议号", "尾号", "邮编", "order #", "order number", "order id", "tracking #",
    "tracking number", "invoice #", "invoice number", "reference number", "phone number", "amount",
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
    let norm_subject = normalize_text(subject);
    let norm_body: String = normalize_text(body).chars().take(6000).collect();
    let emphasized = html.map(extract_html_emphasized).unwrap_or_default();

    let subject_context = norm_subject.to_lowercase();
    let has_subject_context = POSITIVE.iter().any(|word| subject_context.contains(word));

    let best = norm_subject
        .lines()
        .map(|line| (line, 2))
        .chain(norm_body.lines().map(|line| (line, 0)))
        .flat_map(|(line, bonus)| candidates(line, bonus, has_subject_context, &emphasized))
        .max_by_key(|(_, score)| *score)?;

    let explicit_ttl_secs = extract_explicit_ttl(&norm_body, &best.0)
        .or_else(|| extract_explicit_ttl(&norm_subject, &best.0));

    Some(OtpMatch {
        code: best.0,
        explicit_ttl_secs,
    })
}

pub(crate) fn subject_has_context(subject: &str) -> bool {
    let subject = normalize_text(subject).to_lowercase();
    POSITIVE.iter().any(|word| {
        if *word == "otp" {
            subject.split(|ch: char| !ch.is_ascii_alphanumeric())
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

/// Extract short alphanumeric tokens wrapped in <b>/<strong>/<h1>..<h6> or large-font spans.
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
        let is_emph = matches!(name, "b" | "strong" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
            || (matches!(name, "span" | "div" | "p" | "td") && has_large_font(&lower));
        if !is_emph {
            continue;
        }
        let close_tag = format!("</{name}>");
        if let Some(close_pos) = after.to_ascii_lowercase().find(&close_tag) {
            let inner = normalize_text(&after[..close_pos]);
            let token = inner.trim();
            if (4..=8).contains(&token.len())
                && token.bytes().all(|b| b.is_ascii_alphanumeric())
                && token.bytes().any(|b| b.is_ascii_digit())
            {
                set.insert(token.to_owned());
            }
        }
    }
    set
}

fn has_large_font(lower_tag: &str) -> bool {
    let compact: String = lower_tag.chars().filter(|c| !c.is_ascii_whitespace()).collect();
    let Some(pos) = compact.find("font-size:") else {
        return false;
    };
    let rest = &compact[pos + "font-size:".len()..];
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits
        .parse::<u32>()
        .is_ok_and(|px| (20..=49).contains(&px) && rest[digits.len()..].starts_with("px"))
}

fn candidates(
    line: &str,
    bonus: i32,
    subject_context: bool,
    emphasized: &HashSet<String>,
) -> Vec<(String, i32)> {
    let bytes = line.as_bytes();
    let mut result = Vec::new();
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
            && !matches!(previous, Some('$' | '¥' | '￥' | '€' | '£' | '.' | '/' | '@'))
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
                .filter_map(|word| {
                    before
                        .rfind(word)
                        .map(|at| before[at + word.len()..].chars().count())
                })
                .min();
            let positive_after = POSITIVE
                .iter()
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
            let mut score = match (positive_before, positive_after) {
                (Some(0..=12), _) => 12,
                (Some(13..=27), _) => 8,
                (_, Some(0..=12)) => 9,
                _ if subject_context && line.trim().eq_ignore_ascii_case(token) => 8,
                _ => 0,
            };
            if emphasized.contains(token) && (score > 0 || subject_context) {
                score += 6;
            }
            if negative.is_some_and(|distance| {
                distance <= 16 && positive_before.is_none_or(|positive| distance < positive)
            }) {
                score -= 14;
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
}
