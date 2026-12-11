use lumi_core::{config::Audio, event::AudioFlow};
use lumi_island::parse_hotkey;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    },
};

pub const AUDIO_FLOWS: [AudioFlow; 2] = [AudioFlow::Render, AudioFlow::Capture];

pub struct Hotkeys {
    host: HWND,
    bindings: [Option<(HOT_KEY_MODIFIERS, u32)>; 2],
}

impl Hotkeys {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            bindings: [None; 2],
        }
    }

    pub fn register(&mut self, config: &Audio) {
        self.clear();
        for (index, text) in [&config.hotkey_cycle_output, &config.hotkey_cycle_input]
            .into_iter()
            .enumerate()
        {
            let Some((modifiers, key)) = parse_hotkey(text) else {
                eprintln!("Invalid audio hotkey: {text}");
                continue;
            };
            let id = index as i32 + 1;
            match unsafe { RegisterHotKey(self.host, id, modifiers | MOD_NOREPEAT, key) } {
                Ok(()) => self.bindings[index] = Some((modifiers, key)),
                Err(error) => eprintln!("Unable to register audio hotkey {text}: {error}"),
            }
        }
    }

    pub fn flow(&self, id: WPARAM, key: LPARAM) -> Option<AudioFlow> {
        let index = id.0.checked_sub(1)?;
        let (modifiers, vk) = self.bindings.get(index).copied().flatten()?;
        // Ignore a message left in the queue when its binding was reloaded.
        let flags = (key.0 as u32 & 0xffff) & !MOD_NOREPEAT.0;
        (flags == modifiers.0 && (key.0 as u32 >> 16) == vk).then_some(AUDIO_FLOWS[index])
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
