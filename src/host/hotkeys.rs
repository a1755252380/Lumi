use lumi_core::{config::AppConfig, event::AudioFlow};
use lumi_island::parse_hotkey;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    },
};

pub const AUDIO_FLOWS: [AudioFlow; 2] = [AudioFlow::Render, AudioFlow::Capture];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Audio(AudioFlow),
    OpenChat,
}

pub struct Hotkeys {
    host: HWND,
    bindings: [Option<(HOT_KEY_MODIFIERS, u32)>; 3],
}

impl Hotkeys {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            bindings: [None; 3],
        }
    }

    pub fn register(&mut self, config: &AppConfig) {
        self.clear();
        let entries = [
            ("audio output", config.audio.hotkey_cycle_output.as_str()),
            ("audio input", config.audio.hotkey_cycle_input.as_str()),
            ("companion chat", config.general.hotkey_open_chat.as_str()),
        ];
        for (index, (label, text)) in entries.into_iter().enumerate() {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                continue;
            }
            let Some((modifiers, key)) = parse_hotkey(trimmed) else {
                eprintln!("Invalid {label} hotkey: {trimmed}");
                continue;
            };
            let id = index as i32 + 1;
            match unsafe { RegisterHotKey(self.host, id, modifiers | MOD_NOREPEAT, key) } {
                Ok(()) => self.bindings[index] = Some((modifiers, key)),
                Err(error) => eprintln!("Unable to register {label} hotkey {trimmed}: {error}"),
            }
        }
    }

    pub fn action(&self, id: WPARAM, key: LPARAM) -> Option<HotkeyAction> {
        let index = id.0.checked_sub(1)?;
        let (modifiers, vk) = self.bindings.get(index).copied().flatten()?;
        // Ignore a message left in the queue when its binding was reloaded.
        let flags = (key.0 as u32 & 0xffff) & !MOD_NOREPEAT.0;
        if flags != modifiers.0 || (key.0 as u32 >> 16) != vk {
            return None;
        }
        match index {
            0 => Some(HotkeyAction::Audio(AUDIO_FLOWS[0])),
            1 => Some(HotkeyAction::Audio(AUDIO_FLOWS[1])),
            2 => Some(HotkeyAction::OpenChat),
            _ => None,
        }
    }

    pub fn clear(&mut self) {
        for (index, binding) in self.bindings.iter_mut().enumerate() {
            if binding.take().is_some() {
                let _ = unsafe { UnregisterHotKey(self.host, index as i32 + 1) };
            }
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.clear();
    }
}
