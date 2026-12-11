use std::{io, os::windows::ffi::OsStrExt};

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
    },
    core::w,
};

pub fn set_autostart(enabled: bool) -> io::Result<()> {
    const KEY: windows::core::PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const NAME: windows::core::PCWSTR = w!("Lumi");
    // 兼容清理更名前旧版 AetherBar 写入的开机自启项，避免重复启动或残留失效项
    const LEGACY_NAME: windows::core::PCWSTR = w!("AetherBar");

    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, LEGACY_NAME) };

    let result = if enabled {
        let exe = std::env::current_exe()?;
        let command: Vec<u16> = [b'"' as u16]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain([b'"' as u16, 0])
            .collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * size_of::<u16>()) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) }
    };
    if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result.0 as i32))
    }
}
