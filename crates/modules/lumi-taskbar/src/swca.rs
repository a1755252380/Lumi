use windows::{
    Win32::{
        Foundation::{BOOL, HWND},
        System::LibraryLoader::{GetModuleHandleW, GetProcAddress},
        UI::WindowsAndMessaging::{SendNotifyMessageW, WM_DWMCOMPOSITIONCHANGED},
    },
    core::{Error, Result, s, w},
};

use crate::{Backend, Style, TaskbarMode, state_machine::TaskbarWindow};

const WCA_ACCENT_POLICY: i32 = 19;

#[repr(C)]
#[derive(Debug, PartialEq, Eq)]
struct AccentPolicy {
    state: i32,
    flags: u32,
    gradient_color: u32,
    animation: u32,
}

impl From<Style> for AccentPolicy {
    fn from(style: Style) -> Self {
        let (state, flags, gradient_color) = match style.mode {
            TaskbarMode::Normal => (0, 0, 0),
            TaskbarMode::Clear => (2, 2, 0x0000_0000),
            TaskbarMode::Blur => (3, 0, 0),
            // SWCA takes AABBGGRR, with AccentFlags = 2 and translucent alpha for crisp acrylic blur.
            TaskbarMode::Acrylic => (4, 2, if style.light { 0x80f4f6fa } else { 0x66181818 }),
        };
        Self {
            state,
            flags,
            gradient_color,
            animation: 0,
        }
    }
}

#[repr(C)]
struct CompositionData {
    attribute: i32,
    data: *mut AccentPolicy,
    size: usize,
}

type SetComposition = unsafe extern "system" fn(HWND, *mut CompositionData) -> BOOL;

pub(crate) struct Swca(SetComposition);

impl Swca {
    pub fn load() -> Result<Self> {
        let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }?;
        let function = unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) }
            .ok_or_else(Error::from_win32)?;
        // The host keeps user32 loaded. The export takes WINDOWCOMPOSITIONATTRIBDATA.
        Ok(Self(unsafe {
            std::mem::transmute::<unsafe extern "system" fn() -> isize, SetComposition>(function)
        }))
    }
}

impl Backend for Swca {
    fn apply(&mut self, window: TaskbarWindow, style: Style) -> bool {
        if !window.is_current() {
            return false;
        }
        let mut policy = AccentPolicy::from(style);
        let mut data = CompositionData {
            attribute: WCA_ACCENT_POLICY,
            data: &raw mut policy,
            size: size_of::<AccentPolicy>(),
        };
        let applied = unsafe { (self.0)(window.hwnd, &mut data) }.as_bool();
        if applied && style.mode == TaskbarMode::Normal {
            let _ =
                unsafe { SendNotifyMessageW(window.hwnd, WM_DWMCOMPOSITIONCHANGED, None, None) };
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_swca_states_flags_and_theme_tints() {
        let policy = |mode, light| AccentPolicy::from(Style { mode, light });
        assert_eq!(
            policy(TaskbarMode::Clear, false),
            AccentPolicy {
                state: 2,
                flags: 2,
                gradient_color: 0x0000_0000,
                animation: 0,
            }
        );
        assert_eq!(policy(TaskbarMode::Blur, false).state, 3);
        assert_eq!(policy(TaskbarMode::Normal, true).state, 0);
        let light = policy(TaskbarMode::Acrylic, true);
        let dark = policy(TaskbarMode::Acrylic, false);
        assert_eq!(light.state, 4);
        assert_eq!(dark.state, 4);
        assert_ne!(light.gradient_color, dark.gradient_color);
        assert_eq!(light.gradient_color >> 24, 0x80);
        assert_eq!(dark.gradient_color >> 24, 0x66);
    }
}
