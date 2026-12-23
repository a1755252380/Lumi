use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use chrono::{DateTime, Local, Utc};
use slint::{ComponentHandle, ModelRc, VecModel};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::{
            Diagnostics::ToolHelp::{
                CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
                TH32CS_SNAPPROCESS,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, REG_QWORD, REG_VALUE_TYPE, RegCloseKey,
                RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW,
            },
            Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::{PCWSTR, PWSTR, w},
};

use crate::{DeviceAuditRow, Settings, SettingsCenter};

static REQUEST_ID: AtomicU64 = AtomicU64::new(0);
static LAST_SNAPSHOT: Mutex<Option<ScanSnapshot>> = Mutex::new(None);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum DeviceKind {
    Webcam,
    Microphone,
    Location,
}

impl DeviceKind {
    fn key(self) -> &'static str {
        match self {
            Self::Webcam => "webcam",
            Self::Microphone => "microphone",
            Self::Location => "location",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Webcam => "摄像头",
            Self::Microphone => "麦克风",
            Self::Location => "位置",
        }
    }

    fn sort_order(self) -> u8 {
        match self {
            Self::Webcam => 0,
            Self::Microphone => 1,
            Self::Location => 2,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct SessionKey {
    device: DeviceKind,
    app_path: String,
    is_uwp: bool,
}

#[derive(Debug, Clone)]
struct DeviceUsageEntry {
    device: DeviceKind,
    app_name: String,
    app_path: String,
    is_uwp: bool,
    is_internal: bool,
    start_unix_ms: i64,
}

#[derive(Debug, Clone)]
struct ScanSnapshot {
    scanned_at_ms: i64,
    scanned_at_label: String,
    entries: Vec<DeviceUsageEntry>,
}

/// 打开设备占用查看弹窗并触发一次按需检索（后台线程执行，静默不常驻监听）。
pub(super) fn open(ui: &SettingsCenter) {
    let settings = ui.global::<Settings>();
    settings.set_device_audit_open(true);
    let current_filter = normalize_filter(&settings.get_device_audit_filter());
    settings.set_device_audit_filter(current_filter.into());
    refresh(ui);
}

/// 切换设备筛选标签；直接复用最近一次检索结果，不额外扫描注册表。
pub(super) fn select(ui: &SettingsCenter, filter: &str) {
    let normalized = normalize_filter(filter);
    let settings = ui.global::<Settings>();
    settings.set_device_audit_filter(normalized.into());
    if settings.get_device_audit_loading() {
        return;
    }
    let snapshot = LAST_SNAPSHOT.lock().ok().and_then(|guard| guard.clone());
    if let Some(snapshot) = snapshot {
        apply_snapshot(ui, &snapshot, normalized);
    }
}

/// 主动重新检索一次当前设备占用情况。
pub(super) fn refresh(ui: &SettingsCenter) {
    let settings = ui.global::<Settings>();
    let filter = normalize_filter(&settings.get_device_audit_filter()).to_owned();
    settings.set_device_audit_loading(true);
    settings.set_device_audit_meta("正在检索…".into());
    settings.set_device_audit_empty_text("正在检索当前设备占用情况…".into());
    settings.set_device_audit_rows(ModelRc::new(VecModel::default()));

    let request_id = REQUEST_ID.fetch_add(1, Ordering::AcqRel) + 1;
    let weak = ui.as_weak();
    std::thread::Builder::new()
        .name("lumi-device-audit-scan".into())
        .spawn(move || {
            let snapshot = scan_active_devices();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                // 丢弃已过期的后台扫描结果，防止连续刷新时旧结果覆盖新结果。
                if REQUEST_ID.load(Ordering::Acquire) != request_id {
                    return;
                }
                if let Ok(mut guard) = LAST_SNAPSHOT.lock() {
                    *guard = Some(snapshot.clone());
                }
                let active_filter = normalize_filter(&ui.global::<Settings>().get_device_audit_filter());
                let target_filter = if active_filter.is_empty() {
                    filter.as_str()
                } else {
                    active_filter
                };
                apply_snapshot(&ui, &snapshot, target_filter);
            });
        })
        .ok();
}

/// 将当前筛选视图下的设备占用结果复制到剪贴板。
pub(super) fn copy(ui: &SettingsCenter) -> bool {
    let filter = normalize_filter(&ui.global::<Settings>().get_device_audit_filter());
    let Some(snapshot) = LAST_SNAPSHOT.lock().ok().and_then(|guard| guard.clone()) else {
        return false;
    };
    let filtered: Vec<&DeviceUsageEntry> = snapshot
        .entries
        .iter()
        .filter(|entry| matches_filter(entry.device, filter))
        .collect();
    if filtered.is_empty() {
        return false;
    }

    let mut lines = Vec::with_capacity(filtered.len() + 1);
    lines.push(format!(
        "Lumi 设备占用快照（扫描时间：{}，筛选：{}，共 {} 项）",
        snapshot.scanned_at_label,
        filter_label(filter),
        filtered.len()
    ));
    for entry in filtered {
        let source = if entry.is_uwp {
            "UWP"
        } else if entry.is_internal {
            "Lumi 内部"
        } else {
            "Win32"
        };
        lines.push(format!(
            "[{}] {} ({}) | 开始：{} | 已持续：{} | 路径：{}",
            entry.device.label(),
            entry.app_name,
            source,
            format_start_time(entry.start_unix_ms),
            format_duration(snapshot.scanned_at_ms.saturating_sub(entry.start_unix_ms)),
            entry.app_path
        ));
    }
    crate::weather::copy_text_to_clipboard(&lines.join("\n"))
}

fn normalize_filter(filter: &str) -> &'static str {
    match filter {
        "webcam" => "webcam",
        "microphone" => "microphone",
        "location" => "location",
        _ => "all",
    }
}

fn filter_label(filter: &str) -> &'static str {
    match filter {
        "webcam" => "摄像头",
        "microphone" => "麦克风",
        "location" => "位置",
        _ => "全部",
    }
}

fn matches_filter(device: DeviceKind, filter: &str) -> bool {
    filter == "all" || device.key() == filter
}

fn apply_snapshot(ui: &SettingsCenter, snapshot: &ScanSnapshot, filter: &str) {
    let settings = ui.global::<Settings>();
    let mut rows = Vec::new();
    for entry in snapshot
        .entries
        .iter()
        .filter(|entry| matches_filter(entry.device, filter))
    {
        let tag = if entry.is_uwp {
            "UWP"
        } else if entry.is_internal {
            "Lumi 内部"
        } else {
            "Win32"
        };
        rows.push(DeviceAuditRow {
            device: entry.device.label().into(),
            device_kind: entry.device.key().into(),
            app_name: entry.app_name.clone().into(),
            app_path: entry.app_path.clone().into(),
            tag: tag.into(),
            started_at: format_start_time(entry.start_unix_ms).into(),
            duration: format_duration(snapshot.scanned_at_ms.saturating_sub(entry.start_unix_ms))
                .into(),
        });
    }

    let count = rows.len();
    let meta = if count == 0 {
        format!("无占用 · 检索于 {}", snapshot.scanned_at_label)
    } else {
        format!("共 {count} 项 · 检索于 {}", snapshot.scanned_at_label)
    };
    let empty_text = if filter == "all" {
        "当前未检测到摄像头、麦克风或位置服务占用。\n仅在打开本窗口或点击刷新时检索一次，后台保持静默不监听。"
    } else {
        "当前筛选分类下未检测到正在占用的应用。\n仅在打开本窗口或点击刷新时检索一次，后台保持静默不监听。"
    };

    settings.set_device_audit_loading(false);
    settings.set_device_audit_meta(meta.into());
    settings.set_device_audit_empty_text(empty_text.into());
    settings.set_device_audit_rows(ModelRc::new(VecModel::from(rows)));
}

/// 按需单次扫描 Windows ConsentStore 注册表，仅返回当前活跃的设备占用会话。
fn scan_active_devices() -> ScanSnapshot {
    let lumi_dir_lower = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_lowercase()))
        .unwrap_or_default();
    let running_exes = snapshot_running_exe_paths();

    let targets = [
        (
            DeviceKind::Webcam,
            w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"),
        ),
        (
            DeviceKind::Microphone,
            w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"),
        ),
        (
            DeviceKind::Location,
            w!(r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\location"),
        ),
    ];

    let mut active: HashMap<SessionKey, DeviceUsageEntry> = HashMap::new();
    unsafe {
        for (kind, path) in targets {
            let mut hkey = HKEY::default();
            if RegOpenKeyExW(HKEY_CURRENT_USER, path, 0, KEY_READ, &mut hkey).is_ok() {
                active.extend(scan_device_active(hkey, kind, &lumi_dir_lower, &running_exes));
                let _ = RegCloseKey(hkey);
            }
        }
    }

    let mut entries: Vec<DeviceUsageEntry> = active.into_values().collect();
    entries.sort_by(|a, b| {
        a.device
            .sort_order()
            .cmp(&b.device.sort_order())
            .then_with(|| b.start_unix_ms.cmp(&a.start_unix_ms))
            .then_with(|| a.app_name.cmp(&b.app_name))
    });

    let now = Local::now();
    ScanSnapshot {
        scanned_at_ms: Utc::now().timestamp_millis(),
        scanned_at_label: now.format("%H:%M:%S").to_string(),
        entries,
    }
}

/// Windows FILETIME (1601-01-01 起每 100ns) -> Unix 毫秒时间戳。
fn filetime_to_unix_ms(ft: u64) -> i64 {
    const EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;
    if ft <= EPOCH_DIFF_100NS {
        return 0;
    }
    ((ft - EPOCH_DIFF_100NS) / 10_000) as i64
}

fn format_start_time(unix_ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(unix_ms)
        .map(|dt| dt.with_timezone(&Local).format("%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "未知".to_owned())
}

fn format_duration(duration_ms: i64) -> String {
    let total_secs = (duration_ms.max(0)) / 1000;
    let hours = total_secs / 3600;
    let mins = (total_secs % 3600) / 60;
    let secs = total_secs % 60;
    if hours > 0 {
        format!("{hours} 小时 {mins} 分 {secs} 秒")
    } else if mins > 0 {
        format!("{mins} 分 {secs} 秒")
    } else {
        format!("{secs} 秒")
    }
}

/// 读取注册表 REG_QWORD。
unsafe fn read_qword(hkey: HKEY, name: PCWSTR) -> Option<u64> {
    let mut val: u64 = 0;
    let mut size = std::mem::size_of::<u64>() as u32;
    let mut reg_type = REG_VALUE_TYPE(0);
    let status = unsafe {
        RegQueryValueExW(
            hkey,
            name,
            None,
            Some(&mut reg_type),
            Some(&mut val as *mut u64 as *mut u8),
            Some(&mut size),
        )
    };
    if status.is_ok() && reg_type == REG_QWORD {
        Some(val)
    } else {
        None
    }
}

/// 枚举某个 HKEY 下的所有直接子键名。
unsafe fn enum_subkeys(hkey: HKEY) -> Vec<String> {
    let mut keys = Vec::new();
    let mut index = 0;
    let mut buf = [0u16; 512];
    loop {
        let mut len = buf.len() as u32;
        let status = unsafe {
            RegEnumKeyExW(
                hkey,
                index,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
                None,
                PWSTR::null(),
                None,
                None,
            )
        };
        if status.is_err() {
            break;
        }
        keys.push(String::from_utf16_lossy(&buf[..len as usize]));
        index += 1;
    }
    keys
}

/// 获取当前系统所有存活进程的完整路径（小写）集合，用于剔除僵尸占用。
fn snapshot_running_exe_paths() -> HashSet<String> {
    let mut paths = HashSet::new();
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return paths;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                if let Ok(proc_handle) =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID)
                {
                    let mut buf = [0u16; 512];
                    let mut size = buf.len() as u32;
                    if QueryFullProcessImageNameW(
                        proc_handle,
                        Default::default(),
                        PWSTR(buf.as_mut_ptr()),
                        &mut size,
                    )
                    .is_ok()
                    {
                        let p = String::from_utf16_lossy(&buf[..size as usize]).to_lowercase();
                        paths.insert(p);
                    }
                    let _ = CloseHandle(proc_handle);
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(HANDLE(snap.0));
    }
    paths
}

/// 扫描单个 ConsentStore 节点下所有正在占用的会话。
unsafe fn scan_device_active(
    root_hkey: HKEY,
    device: DeviceKind,
    lumi_dir_lower: &str,
    running_exes: &HashSet<String>,
) -> HashMap<SessionKey, DeviceUsageEntry> {
    let mut active = HashMap::new();

    let subkeys = unsafe { enum_subkeys(root_hkey) };
    for key_name in subkeys {
        if key_name.eq_ignore_ascii_case("NonPackaged") {
            let mut np_key = HKEY::default();
            if unsafe { RegOpenKeyExW(root_hkey, w!("NonPackaged"), 0, KEY_READ, &mut np_key) }
                .is_ok()
            {
                for app_raw in unsafe { enum_subkeys(np_key) } {
                    let wide: Vec<u16> = app_raw.encode_utf16().chain(Some(0)).collect();
                    let mut app_hkey = HKEY::default();
                    if unsafe {
                        RegOpenKeyExW(np_key, PCWSTR(wide.as_ptr()), 0, KEY_READ, &mut app_hkey)
                    }
                    .is_ok()
                    {
                        let start =
                            unsafe { read_qword(app_hkey, w!("LastUsedTimeStart")) }.unwrap_or(0);
                        let stop =
                            unsafe { read_qword(app_hkey, w!("LastUsedTimeStop")) }.unwrap_or(0);
                        unsafe {
                            let _ = RegCloseKey(app_hkey);
                        }

                        if start > 0 && (stop == 0 || stop < start) {
                            let real_path = app_raw.replace('#', "\\");
                            let lower_path = real_path.to_lowercase();

                            // 僵尸进程校验：进程已退出但注册表未写入 Stop 时跳过。
                            if !running_exes.contains(&lower_path) {
                                continue;
                            }

                            let app_name = Path::new(&real_path)
                                .file_name()
                                .map(|s| s.to_string_lossy().into_owned())
                                .unwrap_or_else(|| real_path.clone());
                            let is_internal =
                                !lumi_dir_lower.is_empty() && lower_path.starts_with(lumi_dir_lower);

                            active.insert(
                                SessionKey {
                                    device,
                                    app_path: real_path.clone(),
                                    is_uwp: false,
                                },
                                DeviceUsageEntry {
                                    device,
                                    app_name,
                                    app_path: real_path,
                                    is_uwp: false,
                                    is_internal,
                                    start_unix_ms: filetime_to_unix_ms(start),
                                },
                            );
                        }
                    }
                }
                unsafe {
                    let _ = RegCloseKey(np_key);
                }
            }
        } else {
            let wide: Vec<u16> = key_name.encode_utf16().chain(Some(0)).collect();
            let mut app_hkey = HKEY::default();
            if unsafe {
                RegOpenKeyExW(root_hkey, PCWSTR(wide.as_ptr()), 0, KEY_READ, &mut app_hkey)
            }
            .is_ok()
            {
                let start = unsafe { read_qword(app_hkey, w!("LastUsedTimeStart")) }.unwrap_or(0);
                let stop = unsafe { read_qword(app_hkey, w!("LastUsedTimeStop")) }.unwrap_or(0);
                unsafe {
                    let _ = RegCloseKey(app_hkey);
                }

                if start > 0 && (stop == 0 || stop < start) {
                    let app_name = key_name.split('_').next().unwrap_or(&key_name).to_string();
                    active.insert(
                        SessionKey {
                            device,
                            app_path: key_name.clone(),
                            is_uwp: true,
                        },
                        DeviceUsageEntry {
                            device,
                            app_name,
                            app_path: key_name,
                            is_uwp: true,
                            is_internal: false,
                            start_unix_ms: filetime_to_unix_ms(start),
                        },
                    );
                }
            }
        }
    }

    active
}
