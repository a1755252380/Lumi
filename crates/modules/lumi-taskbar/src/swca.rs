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
            TaskbarMode::Clear | TaskbarMode::Gradient => (2, 2, style.tint.unwrap_or(0)),
            TaskbarMode::Blur => (3, 0, 0),
            // SWCA takes AABBGGRR, with AccentFlags = 2 and translucent alpha for crisp acrylic blur.
            TaskbarMode::Acrylic => (
                4,
                2,
                style
                    .tint
                    .unwrap_or(if style.light { 0x80f4f6fa } else { 0x66181818 }),
            ),
            TaskbarMode::Mica => (
                4,
                2,
                style
                    .tint
                    .unwrap_or(if style.light { 0xb8f3f5f9 } else { 0xb8202020 }),
            ),
            TaskbarMode::Solid => (
                1,
                2,
                style
                    .tint
                    .map(|c| c | 0xff00_0000)
                    .unwrap_or(if style.light { 0xfff3f5f9 } else { 0xff202020 }),
            ),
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

pub(crate) struct Swca {
    set_composition: SetComposition,
    get_composition: Option<SetComposition>,
    mica_windows: std::collections::HashSet<isize>,
}

impl Swca {
    pub fn load() -> Result<Self> {
        let user32 = unsafe { GetModuleHandleW(w!("user32.dll")) }?;
        let function = unsafe { GetProcAddress(user32, s!("SetWindowCompositionAttribute")) }
            .ok_or_else(Error::from_win32)?;
        // The host keeps user32 loaded. The export takes WINDOWCOMPOSITIONATTRIBDATA.
        Ok(Self {
            set_composition: unsafe {
                std::mem::transmute::<unsafe extern "system" fn() -> isize, SetComposition>(
                    function,
                )
            },
            // 两个入口使用相同的 WINDOWCOMPOSITIONATTRIBDATA 布局，旧系统可能没有读取入口。
            get_composition: unsafe { GetProcAddress(user32, s!("GetWindowCompositionAttribute")) }
                .map(|f| unsafe {
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, SetComposition>(f)
                }),
            mica_windows: std::collections::HashSet::new(),
        })
    }
}

impl Backend for Swca {
    fn matches_style(&self, window: TaskbarWindow, style: Style) -> Option<bool> {
        let read = self.get_composition?;
        if !window.is_current() {
            return Some(false);
        }
        let mut policy = AccentPolicy::from(Style::NATIVE);
        let mut data = CompositionData {
            attribute: WCA_ACCENT_POLICY,
            data: &raw mut policy,
            size: size_of::<AccentPolicy>(),
        };
        // SAFETY: 缓冲区与写入使用相同的布局，仅在同步调用期间借出。
        if !unsafe { read(window.hwnd, &mut data) }.as_bool() {
            return None;
        }
        let expected = AccentPolicy::from(style);
        if policy.state != expected.state
            || policy.flags != expected.flags
            || policy.gradient_color != expected.gradient_color
        {
            return Some(false);
        }
        if style.mode == TaskbarMode::Mica {
            use windows::Win32::Graphics::Dwm::{DWMWA_SYSTEMBACKDROP_TYPE, DwmGetWindowAttribute};
            let mut backdrop = 0i32;
            // SAFETY: 此 DWM 属性的输出为 32 位枚举。
            unsafe {
                DwmGetWindowAttribute(
                    window.hwnd,
                    DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw mut backdrop).cast(),
                    size_of::<i32>() as u32,
                )
            }
            .ok()?;
            return Some(backdrop == 2);
        }
        Some(true)
    }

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
        let applied = unsafe { (self.set_composition)(window.hwnd, &mut data) }.as_bool();
        // Win11 22H2+ 云母材质优先尝试 DWM SystemBackdrop；切出云母或恢复原生时重置为 AUTO，避免背景材质残留。
        let key = window.hwnd.0 as isize;
        let should_reset_backdrop =
            style.mode == TaskbarMode::Normal || self.mica_windows.remove(&key);
        if style.mode == TaskbarMode::Mica {
            self.mica_windows.insert(key);
            let backdrop: i32 = 2;
            let _ = unsafe {
                windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    window.hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw const backdrop).cast(),
                    size_of::<i32>() as u32,
                )
            };
        } else if should_reset_backdrop {
            let backdrop: i32 = 0;
            let _ = unsafe {
                windows::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                    window.hwnd,
                    windows::Win32::Graphics::Dwm::DWMWA_SYSTEMBACKDROP_TYPE,
                    (&raw const backdrop).cast(),
                    size_of::<i32>() as u32,
                )
            };
        }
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
    fn tint_does_not_change_native_or_blur() {
        for mode in [
            TaskbarMode::Clear,
            TaskbarMode::Acrylic,
            TaskbarMode::Blur,
            TaskbarMode::Normal,
        ] {
            let style = Style::new(mode, true).tinted(Some(0x80563412));
            let expected = if matches!(mode, TaskbarMode::Clear | TaskbarMode::Acrylic) {
                0x80563412
            } else {
                0
            };
            assert_eq!(AccentPolicy::from(style).gradient_color, expected);
        }
    }

    #[test]
    fn maps_swca_states_flags_and_theme_tints() {
        let policy = |mode, light| AccentPolicy::from(Style::new(mode, light));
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
