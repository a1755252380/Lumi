//! 只读查询当前用户 ConsentStore 的设备使用记录。仅作为让行提示，不能作为权限凭据。
use windows::{
    Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW,
        RegGetValueW, RegOpenKeyExW,
    },
    core::{PCWSTR, PWSTR, w},
};

/// 兼容打包应用与桌面应用。系统可能延迟更新使用记录，仍须以只读模式打开设备。
pub fn camera_active(ignored_executables: &[&str]) -> bool {
    active_camera_entry(ignored_executables).is_some()
}

/// 返回首个正在占用摄像头的非忽略进程/包名（仅保留末尾名称，不包含用户路径）。
pub fn active_camera_entry(ignored_executables: &[&str]) -> Option<String> {
    active_capability_entry_in_key(
        HKEY_CURRENT_USER,
        w!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
        ),
        true,
        ignored_executables,
    )
}

pub fn microphone_active(ignored_executables: &[&str]) -> bool {
    active_capability_entry_in_key(
        HKEY_CURRENT_USER,
        w!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
        ),
        true,
        ignored_executables,
    )
    .is_some()
}

pub fn is_ignored_capability_entry(entry_name: &str, ignored_executables: &[&str]) -> bool {
    if ignored_executables.is_empty() {
        return false;
    }
    let leaf = capability_entry_leaf(entry_name);
    ignored_executables
        .iter()
        .any(|ignored| leaf.eq_ignore_ascii_case(ignored))
}

fn capability_entry_leaf(entry_name: &str) -> &str {
    // ConsentStore\NonPackaged 下的子键使用 `#` 代替路径分隔符 `\`。
    entry_name
        .rsplit(['#', '\\', '/'])
        .next()
        .unwrap_or(entry_name)
}

fn active_capability_entry_in_key(
    root: HKEY,
    subkey: PCWSTR,
    recurse_non_packaged: bool,
    ignored_executables: &[&str],
) -> Option<String> {
    let mut hkey = HKEY::default();
    // SAFETY: 打开当前用户隐私授权注册表只读视图，并在返回前关闭句柄。
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut hkey) }.is_err() {
        return None;
    }

    let mut active = None;
    let mut index = 0u32;
    let mut name_buf = [0u16; 256];
    loop {
        let mut name_len = name_buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if status.is_err() {
            break;
        }
        index = index.saturating_add(1);
        let child_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let child_w: Vec<u16> = child_name.encode_utf16().chain([0]).collect();

        if recurse_non_packaged && child_name.eq_ignore_ascii_case("NonPackaged") {
            if let Some(hit) = active_capability_entry_in_key(
                hkey,
                PCWSTR(child_w.as_ptr()),
                false,
                ignored_executables,
            ) {
                active = Some(hit);
                break;
            }
            continue;
        }

        if is_ignored_capability_entry(&child_name, ignored_executables) {
            continue;
        }

        let start = read_reg_u64(hkey, PCWSTR(child_w.as_ptr()), w!("LastUsedTimeStart"));
        let stop = read_reg_u64(hkey, PCWSTR(child_w.as_ptr()), w!("LastUsedTimeStop"));
        if start.is_some_and(|v| v > 0) && stop == Some(0) {
            active = Some(capability_entry_leaf(&child_name).to_owned());
            break;
        }
    }

    let _ = unsafe { RegCloseKey(hkey) };
    active
}

fn read_reg_u64(parent: HKEY, subkey: PCWSTR, value_name: PCWSTR) -> Option<u64> {
    let mut value = 0u64;
    let mut size = size_of::<u64>() as u32;
    // SAFETY: 输出缓冲区严格匹配 u64 大小，且仅读取 REG_QWORD。
    let res = unsafe {
        RegGetValueW(
            parent,
            subkey,
            value_name,
            RRF_RT_REG_QWORD,
            None,
            Some((&mut value as *mut u64).cast()),
            Some(&mut size),
        )
    };
    (res.is_ok() && size == size_of::<u64>() as u32).then_some(value)
}
