use lumi_core::{config::AppConfig, event::AudioFlow};
use lumi_island::parse_hotkey;
use lumi_plugin_host::PluginHotkeyDecl;
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::Input::KeyboardAndMouse::{
        HOT_KEY_MODIFIERS, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey,
    },
};

pub const AUDIO_FLOWS: [AudioFlow; 2] = [AudioFlow::Render, AudioFlow::Capture];
const PLUGIN_HOTKEY_ID_BASE: i32 = 100;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HotkeyAction {
    Audio(AudioFlow),
    OpenChat,
    Plugin {
        plugin_id: String,
        hotkey_id: String,
    },
}

struct RegisteredPluginHotkey {
    id: i32,
    modifiers: HOT_KEY_MODIFIERS,
    vk: u32,
    plugin_id: String,
    hotkey_id: String,
}

pub struct Hotkeys {
    host: HWND,
    bindings: [Option<(HOT_KEY_MODIFIERS, u32)>; 3],
    plugin_bindings: Vec<RegisteredPluginHotkey>,
    declarations: Vec<PluginHotkeyDecl>,
}

impl Hotkeys {
    pub fn new(host: HWND) -> Self {
        Self {
            host,
            bindings: [None; 3],
            plugin_bindings: Vec::new(),
            declarations: Vec::new(),
        }
    }

    pub fn register_with_plugins(&mut self, config: &AppConfig, plugins: &[PluginHotkeyDecl]) {
        self.clear();
        self.declarations = plugins.to_vec();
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
        let mut next_id = PLUGIN_HOTKEY_ID_BASE;
        for decl in plugins {
            let raw = config
                .general
                .resolve_plugin_hotkey(&decl.plugin_id, &decl.hotkey_id, &decl.default)
                .trim();
            if raw.is_empty() {
                continue;
            }
            let Some((modifiers, vk)) = parse_hotkey(raw) else {
                eprintln!(
                    "Invalid plugin hotkey {}:{}: {raw}",
                    decl.plugin_id, decl.hotkey_id
                );
                continue;
            };
            let id = next_id;
            next_id += 1;
            match unsafe { RegisterHotKey(self.host, id, modifiers | MOD_NOREPEAT, vk) } {
                Ok(()) => self.plugin_bindings.push(RegisteredPluginHotkey {
                    id,
                    modifiers,
                    vk,
                    plugin_id: decl.plugin_id.clone(),
                    hotkey_id: decl.hotkey_id.clone(),
                }),
                Err(error) => eprintln!(
                    "Unable to register plugin hotkey {}:{} ({raw}): {error}",
                    decl.plugin_id, decl.hotkey_id
                ),
            }
        }
    }

    pub(crate) fn sync_plugins(&mut self, config: &AppConfig, plugins: &[PluginHotkeyDecl]) {
        if self.declarations != plugins {
            self.register_with_plugins(config, plugins);
        }
    }

    pub fn action(&self, id: WPARAM, key: LPARAM) -> Option<HotkeyAction> {
        let flags = (key.0 as u32 & 0xffff) & !MOD_NOREPEAT.0;
        let msg_vk = key.0 as u32 >> 16;
        if let Some(index) = id.0.checked_sub(1)
            && index < self.bindings.len()
        {
            let (modifiers, vk) = self.bindings[index]?;
            // Ignore a message left in the queue when its binding was reloaded.
            if flags != modifiers.0 || msg_vk != vk {
                return None;
            }
            return match index {
                0 => Some(HotkeyAction::Audio(AUDIO_FLOWS[0])),
                1 => Some(HotkeyAction::Audio(AUDIO_FLOWS[1])),
                2 => Some(HotkeyAction::OpenChat),
                _ => None,
            };
        }
        let target_id = id.0 as i32;
        let binding = self.plugin_bindings.iter().find(|b| b.id == target_id)?;
        if flags != binding.modifiers.0 || msg_vk != binding.vk {
            return None;
        }
        Some(HotkeyAction::Plugin {
            plugin_id: binding.plugin_id.clone(),
            hotkey_id: binding.hotkey_id.clone(),
        })
    }

    pub fn clear(&mut self) {
        for (index, binding) in self.bindings.iter_mut().enumerate() {
            if binding.take().is_some() {
                let _ = unsafe { UnregisterHotKey(self.host, index as i32 + 1) };
            }
        }
        for binding in self.plugin_bindings.drain(..) {
            let _ = unsafe { UnregisterHotKey(self.host, binding.id) };
        }
    }
}

impl Drop for Hotkeys {
    fn drop(&mut self) {
        self.clear();
    }
}
