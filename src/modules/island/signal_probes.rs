//! 灵动岛表情时间线的轻量系统信号采集器（无阻塞 IO、无额外后台线程、低频缓存）。
//!
//! 统一为 `TimelineContext` 提供以下原先未接通的信号：
//! - `cpu_load_pct`：`GetSystemTimes` 差值采样（每 2s）
//! - `network_online`：UDP `connect` 查内核路由表（零发包、每 2s、2 次防抖）
//! - `dnd_enabled`：`SHQueryUserNotificationState`（每 2s）
//! - `camera_on` / `mic_on`：Windows ConsentStore 注册表 `LastUsedTimeStop == 0`（每 2s）
//! - `auth_status`：`Credential Dialog Xaml Host` 凭据弹窗检测（每 500ms）
//! - `clipboard_event`：`GetClipboardSequenceNumber` 序列号变化检测（每 500ms）

use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::FILETIME,
        System::{
            DataExchange::{GetClipboardSequenceNumber, IsClipboardFormatAvailable},
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_READ, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW,
                RegGetValueW, RegOpenKeyExW,
            },
            Threading::GetSystemTimes,
        },
        UI::{
            Shell::{QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, SHQueryUserNotificationState},
            WindowsAndMessaging::FindWindowW,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

use super::{
    system_auth::SystemAuthStatus,
    timeline_registry::{ClipboardKind, NotifyChannel},
};

const SLOW_SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

pub(crate) struct SignalSnapshot {
    pub cpu_load_pct: u8,
    pub network_online: bool,
    pub dnd_enabled: bool,
    pub camera_on: bool,
    pub mic_on: bool,
    pub auth_status: Option<SystemAuthStatus>,
    pub clipboard_event: Option<ClipboardKind>,
}

pub(crate) struct SignalProbes {
    last_slow_sample: Option<Instant>,
    last_cpu_times: Option<(u64, u64)>,
    cpu_load_pct: u8,
    network_online: bool,
    network_pending: Option<(bool, u8)>,
    dnd_enabled: bool,
    camera_on: bool,
    mic_on: bool,
    last_auth_status: SystemAuthStatus,
    last_clipboard_seq: Option<u32>,
}

impl Default for SignalProbes {
    fn default() -> Self {
        Self {
            last_slow_sample: None,
            last_cpu_times: None,
            cpu_load_pct: 0,
            network_online: true,
            network_pending: None,
            dnd_enabled: false,
            camera_on: false,
            mic_on: false,
            last_auth_status: SystemAuthStatus::None,
            last_clipboard_seq: None,
        }
    }
}

impl SignalProbes {
    /// 推进一次轻量采样并返回最新信号快照（`clipboard_event` 仅在序列号变化时返回 `Some`）。
    pub(crate) fn sample(&mut self, now: Instant) -> SignalSnapshot {
        let do_slow = self
            .last_slow_sample
            .is_none_or(|t| now.saturating_duration_since(t) >= SLOW_SAMPLE_INTERVAL);
        if do_slow {
            self.last_slow_sample = Some(now);
            if let Some(pct) = sample_cpu_load(&mut self.last_cpu_times) {
                self.cpu_load_pct = pct;
            }
            let raw_online = sample_network_online();
            if raw_online == self.network_online {
                self.network_pending = None;
            } else {
                // 连续两次采样（约 2s~4s）一致后再翻转状态，避免短暂抖动误报断网。
                match self.network_pending {
                    Some((state, count)) if state == raw_online && count >= 1 => {
                        self.network_online = raw_online;
                        self.network_pending = None;
                    }
                    Some((state, count)) if state == raw_online => {
                        self.network_pending = Some((state, count.saturating_add(1)));
                    }
                    _ => {
                        self.network_pending = Some((raw_online, 1));
                    }
                }
            }
            self.dnd_enabled = sample_dnd_enabled();
            self.camera_on = is_capability_active(
                w!(
                    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\webcam"
                ),
                IGNORED_CAMERA_PROCESSES,
            );
            self.mic_on = is_capability_active(
                w!(
                    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone"
                ),
                IGNORED_MIC_PROCESSES,
            );
        }

        let auth_now = sample_auth_status();
        let auth_status = if auth_now != self.last_auth_status {
            self.last_auth_status = auth_now;
            Some(auth_now)
        } else {
            None
        };

        let clipboard_event = sample_clipboard_event(&mut self.last_clipboard_seq);

        SignalSnapshot {
            cpu_load_pct: self.cpu_load_pct,
            network_online: self.network_online,
            dnd_enabled: self.dnd_enabled,
            camera_on: self.camera_on,
            mic_on: self.mic_on,
            auth_status,
            clipboard_event,
        }
    }
}

/// 根据通知标题与正文关键字粗分类来源通道，供 `notify_reaction` 使用。
pub(crate) fn classify_notify_channel(title: &str, detail: &str) -> NotifyChannel {
    let text = format!("{title} {detail}").to_ascii_lowercase();
    const WORK_KEYWORDS: &[&str] = &[
        "飞书",
        "feishu",
        "lark",
        "企业微信",
        "企微",
        "wecom",
        "钉钉",
        "dingtalk",
        "teams",
        "slack",
        "outlook",
        "邮件",
        "mail",
    ];
    if WORK_KEYWORDS.iter().any(|kw| text.contains(kw)) {
        return NotifyChannel::Work;
    }
    const SOCIAL_KEYWORDS: &[&str] = &[
        "微信", "wechat", "weixin", "qq", "telegram", "discord", "whatsapp",
    ];
    if SOCIAL_KEYWORDS.iter().any(|kw| text.contains(kw)) {
        return NotifyChannel::Social;
    }
    NotifyChannel::Other
}

fn filetime_to_u64(ft: FILETIME) -> u64 {
    (u64::from(ft.dwHighDateTime) << 32) | u64::from(ft.dwLowDateTime)
}

fn sample_cpu_load(prev: &mut Option<(u64, u64)>) -> Option<u8> {
    let mut idle = FILETIME::default();
    let mut kernel = FILETIME::default();
    let mut user = FILETIME::default();
    // SAFETY: 三个 FILETIME 均为独立栈上可写变量。
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    let idle_ticks = filetime_to_u64(idle);
    let total_ticks = filetime_to_u64(kernel).saturating_add(filetime_to_u64(user));
    let old = prev.replace((idle_ticks, total_ticks))?;
    let total_delta = total_ticks.saturating_sub(old.1);
    if total_delta == 0 {
        return None;
    }
    let idle_delta = idle_ticks.saturating_sub(old.0).min(total_delta);
    let busy_pct = ((total_delta - idle_delta) * 100) / total_delta;
    Some(busy_pct.min(100) as u8)
}

fn sample_network_online() -> bool {
    // UDP connect 仅查询内核默认路由表，不发送任何网络数据包，也不阻塞主线程。
    std::net::UdpSocket::bind("0.0.0.0:0")
        .and_then(|sock| sock.connect("223.5.5.5:53"))
        .is_ok()
}

fn sample_dnd_enabled() -> bool {
    // SAFETY: 查询当前交互会话通知状态，无额外状态副作用。
    unsafe {
        SHQueryUserNotificationState().is_ok_and(|state| {
            state == QUNS_QUIET_TIME || state == QUNS_PRESENTATION_MODE
        })
    }
}

fn sample_auth_status() -> SystemAuthStatus {
    // SAFETY: 仅查询是否存在系统凭据对话框顶层窗口。
    let found = unsafe { FindWindowW(w!("Credential Dialog Xaml Host"), None) }
        .is_ok_and(|hwnd| !hwnd.0.is_null());
    if found {
        SystemAuthStatus::Prompting
    } else {
        SystemAuthStatus::None
    }
}

fn sample_clipboard_event(last_seq: &mut Option<u32>) -> Option<ClipboardKind> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    if seq == 0 {
        return None;
    }
    let Some(prev) = last_seq.replace(seq) else {
        // 首次采样只建立基线，避免启动时误发一次“已复制”脉冲。
        return None;
    };
    if seq == prev {
        return None;
    }
    let has_image = unsafe {
        IsClipboardFormatAvailable(CF_BITMAP).is_ok()
            || IsClipboardFormatAvailable(CF_DIB).is_ok()
            || IsClipboardFormatAvailable(CF_DIBV5).is_ok()
    };
    Some(if has_image {
        ClipboardKind::Image
    } else {
        ClipboardKind::Text
    })
}

/// 常驻后台、并非用户主动语音/录音的外设音频引擎进程（仅用于麦克风监听态过滤）。
/// 匹配时按 ConsentStore 键名的最后一段文件名做大小写不敏感比较。
const IGNORED_MIC_PROCESSES: &[&str] = &["hxn-srv-audio-engine.exe"];

/// Lumi 自有放哨插件进程（仅用于摄像头隐私提示过滤，避免开启放哨时自身把小表情锁死在隐私保护态）。
const IGNORED_CAMERA_PROCESSES: &[&str] = &["plugin-moyu-buddy.exe"];

fn is_capability_active(base_subkey: PCWSTR, ignored_executables: &[&str]) -> bool {
    is_capability_active_in_key(HKEY_CURRENT_USER, base_subkey, true, ignored_executables)
}

fn is_ignored_capability_entry(entry_name: &str, ignored_executables: &[&str]) -> bool {
    if ignored_executables.is_empty() {
        return false;
    }
    // ConsentStore\NonPackaged 下的子键使用 `#` 代替路径分隔符 `\`。
    let leaf = entry_name
        .rsplit(['#', '\\', '/'])
        .next()
        .unwrap_or(entry_name);
    ignored_executables
        .iter()
        .any(|ignored| leaf.eq_ignore_ascii_case(ignored))
}

fn is_capability_active_in_key(
    root: HKEY,
    subkey: PCWSTR,
    recurse_non_packaged: bool,
    ignored_executables: &[&str],
) -> bool {
    let mut hkey = HKEY::default();
    // SAFETY: 打开当前用户隐私授权注册表只读视图，并在返回前关闭句柄。
    if unsafe { RegOpenKeyExW(root, subkey, 0, KEY_READ, &mut hkey) }.is_err() {
        return false;
    }

    let mut active = false;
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
            if is_capability_active_in_key(
                hkey,
                PCWSTR(child_w.as_ptr()),
                false,
                ignored_executables,
            ) {
                active = true;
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
            active = true;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_notify_channels_accurately() {
        assert_eq!(
            classify_notify_channel("飞书", "开会提醒"),
            NotifyChannel::Work
        );
        assert_eq!(
            classify_notify_channel("WeChat", "新消息"),
            NotifyChannel::Social
        );
        assert_eq!(
            classify_notify_channel("系统更新", "已完成下载"),
            NotifyChannel::Other
        );
    }

    #[test]
    fn cpu_load_delta_computes_percentage() {
        let mut prev = Some((500, 1000));
        // 在真实系统上只校验不会 panic，且返回区间在 0..=100。
        if let Some(pct) = sample_cpu_load(&mut prev) {
            assert!(pct <= 100);
        }
    }

    #[test]
    fn ignores_known_background_mic_services_only() {
        assert!(is_ignored_capability_entry(
            "C:#Users#17552#AppData#Local#NGENUITY#current#Assets#Services#AudioEngineService#hxn-srv-audio-engine.exe",
            IGNORED_MIC_PROCESSES,
        ));
        assert!(is_ignored_capability_entry(
            "C:\\Program Files\\NGENUITY\\HXN-SRV-AUDIO-ENGINE.EXE",
            IGNORED_MIC_PROCESSES,
        ));
        assert!(!is_ignored_capability_entry(
            "C:#Users#17552#AppData#Local#NGENUITY#current#Assets#Services#AudioEngineService#hxn-srv-audio-engine.exe",
            &[],
        ));
        assert!(!is_ignored_capability_entry(
            "C:#Program Files#Tencent#WeChat#WeChat.exe",
            IGNORED_MIC_PROCESSES,
        ));
        assert!(!is_ignored_capability_entry(
            "C:#hxn-srv-audio-engine.exe#other.exe",
            IGNORED_MIC_PROCESSES,
        ));
    }

    #[test]
    fn ignores_lumi_moyu_buddy_camera_only() {
        assert!(is_ignored_capability_entry(
            "F:#AiProject#AetherBar#target#release#plugin-moyu-buddy.exe",
            IGNORED_CAMERA_PROCESSES,
        ));
        assert!(is_ignored_capability_entry(
            "C:\\Users\\demo\\Lumi\\plugins\\moyu-buddy\\PLUGIN-MOYU-BUDDY.EXE",
            IGNORED_CAMERA_PROCESSES,
        ));
        assert!(!is_ignored_capability_entry(
            "C:#Program Files#Tencent#WeChat#WeChat.exe",
            IGNORED_CAMERA_PROCESSES,
        ));
    }
}
