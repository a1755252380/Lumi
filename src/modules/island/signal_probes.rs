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
        Foundation::{CloseHandle, FILETIME},
        System::{
            DataExchange::{GetClipboardSequenceNumber, IsClipboardFormatAvailable},
            Threading::{
                GetSystemTimes, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{
            Shell::{QUNS_PRESENTATION_MODE, QUNS_QUIET_TIME, SHQueryUserNotificationState},
            WindowsAndMessaging::{
                FindWindowW, GetForegroundWindow, GetWindowThreadProcessId, IsWindowVisible,
            },
        },
    },
    core::{PWSTR, w},
};

#[cfg(test)]
use lumi_core::capability_usage::is_ignored_capability_entry;
use lumi_core::{
    capability_usage::{active_camera_entry, microphone_active},
    diag_log,
};

use super::{
    system_auth::SystemAuthStatus,
    timeline_registry::{ClipboardKind, NotifyChannel},
};

const SLOW_SAMPLE_INTERVAL: Duration = Duration::from_secs(2);
const CF_BITMAP: u32 = 2;
const CF_DIB: u32 = 8;
const CF_DIBV5: u32 = 17;

/// 前台应用粗粒度活动类别（仅根据进程文件名分类，不读取窗口标题或正文）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ForegroundActivity {
    #[default]
    Other,
    Coding,
    Video,
    Chat,
    Docs,
    Game,
}

impl ForegroundActivity {
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Coding => "写代码",
            Self::Video => "看视频刷网页",
            Self::Chat => "聊天摸鱼",
            Self::Docs => "看文档写方案",
            Self::Game => "打游戏",
            Self::Other => "桌面切换",
        }
    }
}

pub(crate) struct SignalSnapshot {
    pub cpu_load_pct: u8,
    pub network_online: bool,
    pub dnd_enabled: bool,
    pub camera_on: bool,
    pub mic_on: bool,
    pub auth_status: Option<SystemAuthStatus>,
    pub clipboard_event: Option<ClipboardKind>,
    pub foreground_activity: ForegroundActivity,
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
    foreground_activity: ForegroundActivity,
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
            foreground_activity: ForegroundActivity::Other,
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
            self.foreground_activity = sample_foreground_activity();
            let camera_hit = active_camera_entry(IGNORED_CAMERA_PROCESSES);
            let next_camera_on = camera_hit.is_some();
            if next_camera_on != self.camera_on {
                self.camera_on = next_camera_on;
                match camera_hit {
                    Some(entry) => {
                        diag_log::log_event("privacy_probe", &format!("camera_on=true entry={entry}"));
                    }
                    None => {
                        diag_log::log_event("privacy_probe", "camera_on=false");
                    }
                }
            }
            self.mic_on = microphone_active(IGNORED_MIC_PROCESSES);
        }

        let auth_now = sample_auth_status();
        let auth_status = if auth_now != self.last_auth_status {
            self.last_auth_status = auth_now;
            diag_log::log_event("privacy_probe", &format!("auth_status={auth_now:?}"));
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
            foreground_activity: self.foreground_activity,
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
    // SAFETY: 仅查询系统凭据对话框顶层窗口是否存在且当前可见，避免隐藏的缓存宿主窗口误锁隐私态。
    let found = unsafe { FindWindowW(w!("Credential Dialog Xaml Host"), None) }
        .is_ok_and(|hwnd| !hwnd.0.is_null() && unsafe { IsWindowVisible(hwnd) }.as_bool());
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

fn sample_foreground_activity() -> ForegroundActivity {
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.0.is_null() {
        return ForegroundActivity::Other;
    }
    let mut pid = 0u32;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return ForegroundActivity::Other;
    }
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return ForegroundActivity::Other;
    };
    let mut buf = [0u16; 260];
    let mut len = buf.len() as u32;
    let ok = unsafe {
        QueryFullProcessImageNameW(handle, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len)
    }
    .is_ok();
    unsafe {
        let _ = CloseHandle(handle);
    }
    if !ok || len == 0 {
        return ForegroundActivity::Other;
    }
    let full = String::from_utf16_lossy(&buf[..len as usize]);
    let exe = full
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    classify_foreground_exe(&exe)
}

fn classify_foreground_exe(exe: &str) -> ForegroundActivity {
    if matches!(
        exe,
        "code.exe"
            | "cursor.exe"
            | "windsurf.exe"
            | "zed.exe"
            | "devenv.exe"
            | "idea64.exe"
            | "clion64.exe"
            | "rustrover64.exe"
            | "pycharm64.exe"
            | "webstorm64.exe"
            | "goland64.exe"
            | "windowsterminal.exe"
            | "wezterm-gui.exe"
            | "alacritty.exe"
            | "powershell.exe"
            | "pwsh.exe"
    ) {
        ForegroundActivity::Coding
    } else if matches!(
        exe,
        "bilibili.exe"
            | "potplayermini64.exe"
            | "vlc.exe"
            | "mpv.exe"
            | "douyin.exe"
            | "iqiyi.exe"
            | "qqlive.exe"
    ) {
        ForegroundActivity::Video
    } else if matches!(
        exe,
        "wechat.exe"
            | "weixin.exe"
            | "qq.exe"
            | "tim.exe"
            | "telegram.exe"
            | "discord.exe"
            | "slack.exe"
            | "feishu.exe"
            | "lark.exe"
            | "dingtalk.exe"
            | "wxwork.exe"
    ) {
        ForegroundActivity::Chat
    } else if matches!(
        exe,
        "winword.exe"
            | "excel.exe"
            | "powerpnt.exe"
            | "wps.exe"
            | "obsidian.exe"
            | "notion.exe"
            | "typora.exe"
    ) {
        ForegroundActivity::Docs
    } else if matches!(
        exe,
        "steam.exe"
            | "genshinimpact.exe"
            | "yuanshen.exe"
            | "starrail.exe"
            | "league of legends.exe"
            | "valorant-win64-shipping.exe"
            | "cs2.exe"
            | "dota2.exe"
    ) {
        ForegroundActivity::Game
    } else {
        ForegroundActivity::Other
    }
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
