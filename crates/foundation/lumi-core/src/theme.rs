use windows::{
    Win32::{
        Foundation::ERROR_SUCCESS,
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW},
    },
    core::{PCWSTR, w},
};

fn parse_light_theme(value: Option<u32>) -> bool {
    value == Some(1)
}

fn read_light_theme(name: PCWSTR) -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"),
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    parse_light_theme((status == ERROR_SUCCESS && size == size_of::<u32>() as u32).then_some(value))
}

pub fn is_apps_light_theme() -> bool {
    read_light_theme(w!("AppsUseLightTheme"))
}

pub fn is_system_light_theme() -> bool {
    read_light_theme(w!("SystemUsesLightTheme"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dword_one_enables_light_theme() {
        for value in [None, Some(0), Some(2), Some(u32::MAX)] {
            assert!(!parse_light_theme(value));
        }
        assert!(parse_light_theme(Some(1)));
    }
}
