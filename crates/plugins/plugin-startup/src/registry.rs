use std::io;
use std::path::Path;

use crate::config::{EntrySource, LaunchCondition, QueueItem, RiskTier};

#[cfg(windows)]
use windows::core::{PCWSTR, PWSTR};
#[cfg(windows)]
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_BINARY,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED_RUN_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";

/// 扫描系统开机项并与已有队列合并（保留用户排序与条件）
pub fn scan_and_merge(existing: &[QueueItem]) -> Vec<QueueItem> {
    let discovered = scan_system_entries();
    let mut merged = Vec::new();

    // 1. 保留已有队列中的顺序与配置
    for old in existing {
        if old.source == EntrySource::Manual {
            merged.push(old.clone());
            continue;
        }
        if let Some(fresh) = discovered
            .iter()
            .find(|d| d.reg_name.eq_ignore_ascii_case(&old.reg_name) && d.source == old.source)
        {
            let mut item = old.clone();
            item.tier = fresh.tier;
            item.display_name.clone_from(&fresh.display_name);
            if !old.managed {
                item.was_system_enabled = fresh.was_system_enabled;
            }
            item.command = fresh.command.clone();
            item.args = fresh.args.clone();
            merged.push(item);
        } else if old.managed
            || existing
                .iter()
                .any(|i| i.rules.dependencies.contains(&old.id))
        {
            let mut missing = old.clone();
            missing.command.clear();
            merged.push(missing);
        }
    }

    // 2. 追加新发现的启动项
    for fresh in discovered {
        let already = merged
            .iter()
            .any(|m| m.reg_name.eq_ignore_ascii_case(&fresh.reg_name) && m.source == fresh.source);
        if !already {
            merged.push(fresh);
        }
    }

    merged
}

/// 对所有被 Lumi 接管的项执行一次防自修复复检：
/// 如果软件自己把 StartupApproved 改回了启用，则重新压制为软禁用（0x03）
pub fn repress_managed_items(items: &[QueueItem]) -> io::Result<()> {
    for item in items.iter().filter(|i| {
        i.managed && i.source != EntrySource::Manual && i.tier != RiskTier::ProtectedSystem
    }) {
        if is_system_enabled(item.source, &item.reg_name)? {
            set_startup_approved(item.source, &item.reg_name, false)?;
        }
    }
    Ok(())
}

/// 按名称与路径识别受保护项目。
pub fn classify_entry(name: &str, command: &str) -> Option<RiskTier> {
    let lower_name = name.to_ascii_lowercase();
    let lower_cmd = command.to_ascii_lowercase();

    // 严禁接管 Lumi 自身，避免开机调度死循环
    if lower_name.contains("lumi")
        || lower_name.contains("aetherbar")
        || lower_cmd.contains("lumi.exe")
        || lower_cmd.contains("plugin-startup")
    {
        return None;
    }

    // 1. 系统核心路径与底层驱动保护
    let protected_keywords = [
        "\\windows\\system32\\",
        "\\windows\\syswow64\\",
        "ctfmon",
        "securityhealth",
        "rtkaud",
        "realtek",
        "amdnoisesuppression",
        "radeon",
        "nvbackend",
        "nvidia",
        "igfx",
    ];
    if protected_keywords
        .iter()
        .any(|kw| lower_name.contains(kw) || lower_cmd.contains(kw))
    {
        return Some(RiskTier::ProtectedSystem);
    }

    // 2. 外设与硬件伴侣
    let peripheral_keywords = [
        "razer", "rzgc", "ngenuity", "logi", "ghub", "corsair", "icue", "armoury", "vgn",
    ];
    if peripheral_keywords
        .iter()
        .any(|kw| lower_name.contains(kw) || lower_cmd.contains(kw))
    {
        return Some(RiskTier::Peripheral);
    }

    Some(RiskTier::Application)
}

/// 拆分 Windows 命令行中的可执行路径与参数
pub fn split_command_line(raw: &str) -> (String, Vec<String>) {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::{LocalFree, HLOCAL},
            UI::Shell::CommandLineToArgvW,
        };
        let w = to_wide(raw.trim());
        let mut n = 0;
        // SAFETY: 系统返回 n 个参数，复制后统一释放。
        unsafe {
            let p = CommandLineToArgvW(PCWSTR(w.as_ptr()), &mut n);
            if !p.is_null() {
                let mut v: Vec<_> = (0..n)
                    .map(|i| (*p.add(i as usize)).to_string().unwrap_or_default())
                    .collect();
                let _ = LocalFree(HLOCAL(p.cast()));
                if !v.is_empty() {
                    return (v.remove(0), v);
                }
            }
        }
    }
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('"') {
        if let Some(end) = rest.find('"') {
            let exe = rest[..end].to_string();
            let args = rest[end + 1..]
                .split_whitespace()
                .map(|s| s.to_string())
                .collect();
            return (exe, args);
        }
    }
    let mut parts = trimmed.split_whitespace();
    let exe = parts.next().unwrap_or_default().to_string();
    let args = parts.map(|s| s.to_string()).collect();
    (exe, args)
}

/// 仅删除已确认且仍与扫描结果一致的 Run 值。保留 StartupApproved，避免重装后意外启用。
pub fn remove_missing(i: &QueueItem) -> io::Result<()> {
    use windows::Win32::System::Registry::RegDeleteValueW;
    if i.managed
        || i.tier != RiskTier::Application
        || i.reg_name.trim().is_empty()
        || !missing_run(i)
    {
        return Err(io::Error::other("仅可清理未接管且程序已缺失的普通注册项"));
    }
    let root = match i.source {
        EntrySource::HkcuRun => HKEY_CURRENT_USER,
        EntrySource::HklmRun => HKEY_LOCAL_MACHINE,
        _ => return Err(io::Error::other("不支持此来源")),
    };
    let mut h = HKEY::default();
    let name = to_wide(&i.reg_name);
    let name = PCWSTR(name.as_ptr());
    // SAFETY: 键只打开既有 Run 路径，名称及缓冲区在调用期间有效，所有返回路径均关闭句柄。
    unsafe {
        RegOpenKeyExW(
            root,
            PCWSTR(to_wide(RUN_SUBKEY).as_ptr()),
            0,
            KEY_READ | KEY_SET_VALUE,
            &mut h,
        )
        .ok()
        .map_err(|_| io::Error::other("无法写入 Run，请检查权限"))?;
        let result = (|| {
            let read = || -> io::Result<Vec<u8>> {
                let mut buf = vec![0u8; 4096];
                let mut len = buf.len() as u32;
                let mut ty = REG_VALUE_TYPE::default();
                RegQueryValueExW(
                    h,
                    name,
                    None,
                    Some(&mut ty),
                    Some(buf.as_mut_ptr()),
                    Some(&mut len),
                )
                .ok()?;
                if ty != REG_SZ || !len.is_multiple_of(2) {
                    return Err(io::Error::other("注册类型已变化"));
                }
                buf.truncate(len as usize);
                Ok(buf)
            };
            let bytes = read()?;
            let wide: Vec<_> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes)
                .collect();
            let raw = String::from_utf16(wide.strip_suffix(&[0]).unwrap_or(&wide))
                .map_err(io::Error::other)?;
            if raw.contains('\0')
                || classify_entry(&i.reg_name, &raw) != Some(RiskTier::Application)
                || split_command_line(&raw) != (i.command.clone(), i.args.clone())
            {
                return Err(io::Error::other("注册内容已变化，请重新扫描"));
            }
            let file = lumi_sdk::storage::data_dir()?.join(format!(
                "removed-run-{}.json",
                chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
            ));
            lumi_sdk::storage::atomic_write(
                &file,
                &serde_json::to_vec(&(i.source, &i.reg_name, raw))?,
            )?;
            if !missing_run(i) || read()? != bytes {
                return Err(io::Error::other("启动项已变化，请重新扫描"));
            }
            RegDeleteValueW(h, name).ok()?;
            Ok(())
        })();
        let _ = RegCloseKey(h);
        result
    }
}

fn chinese(s: &str) -> bool {
    s.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}

fn friendly_name(reg_name: &str, exe: &str) -> String {
    let stem = Path::new(exe)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    if chinese(reg_name) {
        return reg_name.into();
    }
    if chinese(stem) {
        return stem.into();
    }
    if let Some(name) = chinese_version_name(exe) {
        return name;
    }
    match reg_name.to_ascii_lowercase().as_str() {
        "qqnt" => "腾讯 QQ".into(),
        "wechat" | "weixin" => "微信".into(),
        "baiduyundetect" => "百度网盘检测程序".into(),
        "ctfmon" => "输入法加载程序".into(),
        _ if reg_name.trim().is_empty() => stem.into(),
        _ => reg_name.into(),
    }
}

/// 只检查本地固定盘上的明确 exe 路径，跳过变量、网络共享和歧义命令。
fn local_exe(exe: &str) -> bool {
    use windows::Win32::Storage::FileSystem::GetDriveTypeW;
    let b = exe.as_bytes();
    if b.len() < 7
        || !b[0].is_ascii_alphabetic()
        || &b[1..3] != b":\\"
        || exe.contains(['%', '"', '\0'])
        || !exe.to_ascii_lowercase().ends_with(".exe")
    {
        return false;
    }
    let root = to_wide(&exe[..3]);
    // SAFETY: 传入以 NUL 结尾的盘符根路径，3 表示 DRIVE_FIXED。
    unsafe { GetDriveTypeW(PCWSTR(root.as_ptr())) == 3 }
}

pub fn missing_run(i: &QueueItem) -> bool {
    !matches!(i.source, EntrySource::Manual | EntrySource::StartupFolder)
        && local_exe(&i.command)
        && std::fs::symlink_metadata(&i.command).is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
}

/// 只读取版本资源，不执行启动命令。优先查询中文翻译表。
fn chinese_version_name(exe: &str) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    if !local_exe(exe) {
        return None;
    }
    let path = to_wide(exe);
    let path = PCWSTR(path.as_ptr());
    // SAFETY: Windows 返回的资源指针仅在 data 存活期间使用，按返回长度复制。
    unsafe {
        let size = GetFileVersionInfoSizeW(path, None);
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut data = vec![0u32; (size as usize).div_ceil(4)];
        GetFileVersionInfoW(path, 0, size, data.as_mut_ptr().cast()).ok()?;
        let query = |key: &str, string: bool| {
            let mut ptr = std::ptr::null_mut();
            let mut len = 0;
            if !VerQueryValueW(
                data.as_ptr().cast(),
                PCWSTR(to_wide(key).as_ptr()),
                &mut ptr,
                &mut len,
            )
            .as_bool()
                || ptr.is_null()
            {
                return None;
            }
            let n = if string {
                len as usize
            } else {
                len as usize / 2
            };
            let offset = (ptr as usize).checked_sub(data.as_ptr() as usize)?;
            if offset + n * 2 > size as usize || offset % 2 != 0 {
                return None;
            }
            Some(std::slice::from_raw_parts(ptr.cast::<u16>(), n))
        };
        let mut tables = vec![[0x0804, 1200], [0x0404, 1200]];
        if let Some(t) = query(r"\VarFileInfo\Translation", false) {
            tables.extend(t.as_chunks::<2>().0.iter().take(32));
        }
        for [lang, cp] in tables {
            for key in ["ProductName", "FileDescription"] {
                if let Some(value) =
                    query(&format!(r"\StringFileInfo\{lang:04x}{cp:04x}\{key}"), true)
                {
                    let name = String::from_utf16_lossy(value);
                    let name = name.trim_end_matches('\0').trim();
                    if chinese(name) && name.len() <= 256 && !name.chars().any(char::is_control) {
                        return Some(name.into());
                    }
                }
            }
        }
    }
    None
}

#[cfg(windows)]
fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
fn scan_system_entries() -> Vec<QueueItem> {
    let mut out = Vec::new();
    scan_run_key(HKEY_CURRENT_USER, EntrySource::HkcuRun, &mut out);
    scan_run_key(HKEY_LOCAL_MACHINE, EntrySource::HklmRun, &mut out);
    scan_startup_folder(&mut out);
    out
}

#[cfg(windows)]
fn scan_run_key(root: HKEY, source: EntrySource, out: &mut Vec<QueueItem>) {
    let subkey = to_wide(RUN_SUBKEY);
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(root, PCWSTR(subkey.as_ptr()), 0, KEY_READ, &mut hkey) };
    if status.is_err() {
        return;
    }

    let mut index = 0u32;
    loop {
        let mut name_buf = vec![0u16; 512];
        let mut name_len = name_buf.len() as u32;
        let mut val_type = 0u32;
        let mut data_buf = vec![0u8; 4096];
        let mut data_len = data_buf.len() as u32;

        let res = unsafe {
            RegEnumValueW(
                hkey,
                index,
                PWSTR(name_buf.as_mut_ptr()),
                &mut name_len,
                None,
                Some(&mut val_type),
                Some(data_buf.as_mut_ptr()),
                Some(&mut data_len),
            )
        };
        index += 1;

        if res.0 == 234 {
            continue;
        }
        if res.is_err() {
            break;
        }
        if val_type != REG_SZ.0 {
            continue;
        }

        let reg_name = String::from_utf16_lossy(&name_buf[..name_len as usize]);
        let wide_data: Vec<u16> = data_buf[..data_len as usize]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&ch| ch != 0)
            .collect();
        let raw_cmd = String::from_utf16_lossy(&wide_data);
        if raw_cmd.trim().is_empty() {
            continue;
        }

        let Some(tier) = classify_entry(&reg_name, &raw_cmd) else {
            continue;
        };
        let (exe, args) = split_command_line(&raw_cmd);
        let enabled = is_system_enabled(source, &reg_name).unwrap_or(true);

        out.push(QueueItem {
            id: format!("{:?}:{}", source, reg_name.to_ascii_lowercase()),
            display_name: friendly_name(&reg_name, &exe),
            reg_name,
            publisher: source.label().to_string(),
            source,
            tier,
            command: exe,
            args,
            delay_secs: 2,
            condition: LaunchCondition::FixedDelay,
            managed: false,
            missing: false,
            was_system_enabled: enabled,
            stage: 0,
            excluded: 0,
            original: None,
            launch_minimized: true,
            rules: Default::default(),
            probes: vec![],
        });
    }

    unsafe {
        let _ = RegCloseKey(hkey);
    }
}

#[cfg(windows)]
fn scan_startup_folder(out: &mut Vec<QueueItem>) {
    let Ok(appdata) = std::env::var("APPDATA") else {
        return;
    };
    let dir = Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup");
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if file_name.eq_ignore_ascii_case("desktop.ini") {
            continue;
        }
        let path_str = path.to_string_lossy().to_string();
        let Some(tier) = classify_entry(file_name, &path_str) else {
            continue;
        };
        let enabled = is_system_enabled(EntrySource::StartupFolder, file_name).unwrap_or(true);
        out.push(QueueItem {
            id: format!("StartupFolder:{}", file_name.to_ascii_lowercase()),
            display_name: path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(file_name)
                .to_string(),
            reg_name: file_name.to_string(),
            publisher: EntrySource::StartupFolder.label().to_string(),
            source: EntrySource::StartupFolder,
            tier,
            command: path_str,
            args: Vec::new(),
            delay_secs: 2,
            condition: LaunchCondition::FixedDelay,
            managed: false,
            missing: false,
            was_system_enabled: enabled,
            stage: 0,
            excluded: 0,
            original: None,
            launch_minimized: true,
            rules: Default::default(),
            probes: vec![],
        });
    }
}

#[cfg(windows)]
pub fn is_system_enabled(source: EntrySource, reg_name: &str) -> io::Result<bool> {
    Ok(raw(source, reg_name)?
        .first()
        .is_none_or(|v| matches!(v, 2 | 6)))
}
pub fn raw(source: EntrySource, reg_name: &str) -> io::Result<Vec<u8>> {
    if source == EntrySource::Manual {
        return Err(io::Error::other("手动项不写注册表"));
    }
    let (root, subkey) = approved_location(source);
    let subkey_w = to_wide(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe { RegOpenKeyExW(root, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey) };
    if status.0 == 2 {
        return Ok(vec![]);
    }
    status.ok()?;

    let name_w = to_wide(reg_name);
    let mut val_type = REG_VALUE_TYPE::default();
    let mut buf = [0u8; 16];
    let mut buf_len = buf.len() as u32;
    let res = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(name_w.as_ptr()),
            None,
            Some(&mut val_type),
            Some(buf.as_mut_ptr()),
            Some(&mut buf_len),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if res.0 == 2 {
        return Ok(vec![]);
    }
    res.ok()?;
    if val_type != REG_BINARY || buf_len != 12 || !matches!(buf[0], 2 | 3 | 6 | 7) {
        return Err(io::Error::other("未知启动状态，已取消操作"));
    }
    Ok(buf[..buf_len as usize].to_vec())
}

#[cfg(windows)]
pub fn set_startup_approved(source: EntrySource, reg_name: &str, enabled: bool) -> io::Result<()> {
    write_raw(source, reg_name, &payload(enabled))
}
pub fn write_raw(source: EntrySource, reg_name: &str, payload: &[u8]) -> io::Result<()> {
    if source == EntrySource::Manual {
        return Err(io::Error::other("手动项不写注册表"));
    }
    let (root, subkey) = approved_location(source);
    let subkey_w = to_wide(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            root,
            PCWSTR(subkey_w.as_ptr()),
            0,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_err() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("无法打开 StartupApproved 注册表键（可能需要管理员权限）: {subkey}"),
        ));
    }

    let name_w = to_wide(reg_name);
    // SAFETY: 键句柄由上方打开，名称和数据在调用期间有效。
    let result = unsafe {
        let r = if payload.is_empty() {
            windows::Win32::System::Registry::RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr()))
        } else {
            RegSetValueExW(hkey, PCWSTR(name_w.as_ptr()), 0, REG_BINARY, Some(payload))
        };
        let _ = RegCloseKey(hkey);
        r
    };
    if !(payload.is_empty() && result.0 == 2) {
        result.ok()?;
    }
    if raw(source, reg_name)? != payload {
        return Err(io::Error::other("启动状态回读不一致"));
    }
    Ok(())
}
pub fn payload(enabled: bool) -> Vec<u8> {
    let mut payload = [0u8; 12];
    payload[0] = if enabled { 0x02 } else { 0x03 };
    if !enabled {
        let unix_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let filetime = (unix_secs + 11_644_473_600) * 10_000_000;
        payload[4..12].copy_from_slice(&filetime.to_le_bytes());
    }

    payload.to_vec()
}

#[cfg(windows)]
fn approved_location(source: EntrySource) -> (HKEY, &'static str) {
    match source {
        EntrySource::HkcuRun => (HKEY_CURRENT_USER, APPROVED_RUN_SUBKEY),
        EntrySource::HklmRun => (HKEY_LOCAL_MACHINE, APPROVED_RUN_SUBKEY),
        EntrySource::Manual => unreachable!("手动项没有注册表位置"),
        EntrySource::StartupFolder => (HKEY_CURRENT_USER, APPROVED_FOLDER_SUBKEY),
    }
}

#[cfg(not(windows))]
fn scan_system_entries() -> Vec<QueueItem> {
    Vec::new()
}

#[cfg(not(windows))]
pub fn is_system_enabled(_source: EntrySource, _reg_name: &str) -> io::Result<bool> {
    Ok(true)
}

#[cfg(not(windows))]
pub fn set_startup_approved(
    _source: EntrySource,
    _reg_name: &str,
    _enabled: bool,
) -> io::Result<()> {
    Ok(())
}

/// 只读取宿主登记的两个登录入口，绝不替用户打开系统自启。
pub fn login_configured() -> bool {
    use std::os::windows::process::CommandExt;
    use windows::{
        core::w,
        Win32::System::Registry::{RegGetValueW, RRF_RT_REG_SZ},
    };
    let mut buf = [0u16; 4096];
    let mut size = std::mem::size_of_val(&buf) as u32;
    // SAFETY: size 以字节计，数据缓冲区与本次调用同寿命。
    let run = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            PCWSTR(to_wide(RUN_SUBKEY).as_ptr()),
            w!("Lumi"),
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if run.is_ok()
        && String::from_utf16_lossy(&buf).contains("--lumi-login")
        && is_system_enabled(EntrySource::HkcuRun, "Lumi").unwrap_or(false)
    {
        return true;
    }
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    let Ok(out) = std::process::Command::new(Path::new(&root).join(r"System32\schtasks.exe"))
        .args(["/Query", "/TN", "LumiAutoStart", "/XML"])
        .creation_flags(0x08000000)
        .output()
    else {
        return false;
    };
    let xml = String::from_utf8_lossy(&out.stdout).replace('\0', "");
    out.status.success()
        && xml.contains("<Arguments>--lumi-login</Arguments>")
        && !xml.contains("<Enabled>false</Enabled>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_prefer_chinese_and_preserve_unknown_names() {
        assert_eq!(friendly_name("QQNT", "QQ.exe"), "腾讯 QQ");
        assert_eq!(friendly_name("自定义名称", "QQ.exe"), "自定义名称");
        assert_eq!(friendly_name("Unknown", "中文应用.exe"), "中文应用");
        assert_eq!(friendly_name("Steam", "steam.exe"), "Steam");
    }

    #[test]
    fn classify_protects_system_and_excludes_lumi() {
        assert_eq!(
            classify_entry("Lumi", r"C:\Program Files\Lumi\lumi.exe"),
            None
        );
        assert_eq!(
            classify_entry("ctfmon", r"C:\Windows\System32\ctfmon.exe"),
            Some(RiskTier::ProtectedSystem)
        );
        assert_eq!(
            classify_entry(
                "AMDNoiseSuppression",
                r"C:\Program Files\AMD\AMDNoiseSuppression.exe"
            ),
            Some(RiskTier::ProtectedSystem)
        );
        assert_eq!(
            classify_entry(
                "RazerAppEngine",
                r"C:\Program Files\Razer\RazerAppEngine.exe"
            ),
            Some(RiskTier::Peripheral)
        );
        assert_eq!(
            classify_entry("Weixin", r"D:\Apps\Weixin\Weixin.exe"),
            Some(RiskTier::Application)
        );
    }

    #[test]
    fn split_command_line_handles_quotes_and_args() {
        let (exe, args) =
            split_command_line(r#""C:\Program Files\Clash Verge\clash-verge.exe" --silent --tray"#);
        assert_eq!(exe, r"C:\Program Files\Clash Verge\clash-verge.exe");
        assert_eq!(args, vec!["--silent", "--tray"]);
    }
}
