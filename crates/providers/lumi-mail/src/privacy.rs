/// Compute effective OTP auto-hide duration in seconds:
/// `min(user_configured_secs, explicit_mail_ttl_secs)` with a safe floor of 10s.
pub fn effective_auto_hide_secs(config_secs: u32, explicit_ttl_secs: Option<u32>) -> u32 {
    let base = config_secs.max(10);
    match explicit_ttl_secs {
        Some(ttl) => base.min(ttl.max(10)),
        None => base,
    }
}

/// Replace all occurrences of `code` (including full-width digits/letters and interspersed spaces/hyphens/zero-width chars)
/// with `••••••` so sensitive OTPs are never leaked while masked.
pub fn mask_code(text: &str, code: &str) -> String {
    let target: Vec<char> = code
        .chars()
        .map(|c| c.to_ascii_lowercase())
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    if target.is_empty() || text.is_empty() {
        return text.to_owned();
    }

    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if let Some(end_idx) = match_code_at(&chars, i, &target) {
            out.push_str("••••••");
            i = end_idx;
        } else {
            out.push(chars[i].1);
            i += 1;
        }
    }
    out
}

fn match_code_at(chars: &[(usize, char)], start: usize, target: &[char]) -> Option<usize> {
    let mut ti = 0;
    let mut ci = start;
    while ci < chars.len() && ti < target.len() {
        let norm = normalize_char(chars[ci].1);
        if norm == Some(target[ti]) {
            ti += 1;
            ci += 1;
        } else if ti > 0 && is_separator(chars[ci].1) {
            ci += 1;
        } else {
            return None;
        }
    }
    (ti == target.len()).then_some(ci)
}

fn normalize_char(ch: char) -> Option<char> {
    let ascii = match ch {
        '\u{FF10}'..='\u{FF19}' => char::from_u32(ch as u32 - 0xFF10 + '0' as u32)?,
        '\u{FF21}'..='\u{FF3A}' => char::from_u32(ch as u32 - 0xFF21 + 'A' as u32)?,
        '\u{FF41}'..='\u{FF5A}' => char::from_u32(ch as u32 - 0xFF41 + 'a' as u32)?,
        c if c.is_ascii_alphanumeric() => c,
        _ => return None,
    };
    Some(ascii.to_ascii_lowercase())
}

fn is_separator(ch: char) -> bool {
    matches!(
        ch,
        ' ' | '-' | '\u{00A0}' | '\u{3000}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{FEFF}'
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_plain_spaced_and_fullwidth_codes() {
        assert_eq!(mask_code("验证码 123456 有效", "123456"), "验证码 •••••• 有效");
        assert_eq!(mask_code("Code: 123-456", "123456"), "Code: ••••••");
        assert_eq!(mask_code("全角 １２３４５６", "123456"), "全角 ••••••");
    }

    #[test]
    fn picks_shorter_effective_ttl() {
        assert_eq!(effective_auto_hide_secs(60, Some(30)), 30);
        assert_eq!(effective_auto_hide_secs(60, Some(300)), 60);
        assert_eq!(effective_auto_hide_secs(60, None), 60);
    }
}
