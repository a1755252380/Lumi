use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_SHIFT, MOD_WIN, VK_F1,
};

/// Parses a global shortcut without reserving bare alphanumeric keys.
pub fn parse_hotkey(text: &str) -> Option<(HOT_KEY_MODIFIERS, u32)> {
    let (modifiers, key) = text.rsplit_once('+')?;
    let mut flags = HOT_KEY_MODIFIERS(0);
    for modifier in modifiers.split('+') {
        let flag = match modifier.trim().to_ascii_lowercase().as_str() {
            "alt" => MOD_ALT,
            "ctrl" => MOD_CONTROL,
            "shift" => MOD_SHIFT,
            "win" => MOD_WIN,
            _ => return None,
        };
        if flags.0 & flag.0 != 0 {
            return None;
        }
        flags |= flag;
    }

    let key = key.trim().to_ascii_uppercase();
    let vk = match key.as_bytes() {
        [key @ (b'0'..=b'9' | b'A'..=b'Z')] => u32::from(*key),
        [b'F', b'1', digit @ b'0'..=b'2'] => u32::from(VK_F1.0) + 9 + u32::from(digit - b'0'),
        [b'F', digit @ b'1'..=b'9'] => u32::from(VK_F1.0) + u32::from(digit - b'1'),
        _ => return None,
    };
    Some((flags, vk))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_modifier_combinations_and_rejects_invalid_shortcuts() {
        assert_eq!(parse_hotkey("Alt+1"), Some((MOD_ALT, u32::from(b'1'))));
        assert_eq!(
            parse_hotkey("Ctrl+Shift+F9"),
            Some((MOD_CONTROL | MOD_SHIFT, u32::from(VK_F1.0) + 8))
        );
        assert_eq!(parse_hotkey(" win + z "), Some((MOD_WIN, u32::from(b'Z'))));
        assert_eq!(
            parse_hotkey("Alt+F12"),
            Some((MOD_ALT, u32::from(VK_F1.0) + 11))
        );
        for invalid in [
            "",
            "7",
            "Ctrl+",
            "Ctrl++F9",
            "Ctrl+Ctrl+X",
            "Meta+F1",
            "Alt+F13",
            "Alt+1+2",
        ] {
            assert_eq!(parse_hotkey(invalid), None, "{invalid}");
        }
    }
}
