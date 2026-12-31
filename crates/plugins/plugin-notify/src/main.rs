#![cfg_attr(not(test), windows_subsystem = "windows")]

use std::{
    collections::{HashMap, VecDeque},
    ffi::{OsStr, OsString},
    fs, io,
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use lumi_sdk::{
    PluginConfig,
    data_plugin::{self, DataPlugin, Outputs, card, preview},
    invalid,
    slots::{SlotAction, SlotContent},
};
use serde::{Deserialize, Deserializer};
use serde_json::json;
use windows::{
    Win32::{
        Foundation::{BOOL, CloseHandle, HINSTANCE, HWND, LPARAM, LRESULT, RECT, TRUE, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED,
                CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
            LibraryLoader::GetModuleHandleW,
            Threading::{
                GetCurrentThreadId, OpenProcess, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
        UI::{
            Accessibility::{
                CUIAutomation, IUIAutomation, IUIAutomationInvokePattern, SetWinEventHook,
                TreeScope_Descendants, UIA_InvokePatternId, UIA_TextControlTypeId, UnhookWinEvent,
                HWINEVENTHOOK,
            },
            Shell::{
                SHQueryUserNotificationState, ShellExecuteW, QUNS_BUSY, QUNS_PRESENTATION_MODE,
                QUNS_RUNNING_D3D_FULL_SCREEN,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW,
                DeregisterShellHookWindow, DestroyWindow, DispatchMessageW, EnumWindows,
                FindWindowW, FlashWindowEx, GetClassNameW, GetForegroundWindow, GetMessageW,
                GetWindow, GetWindowLongPtrW, GetWindowRect, GetWindowTextW,
                GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, PostMessageW,
                PostThreadMessageW, RegisterClassW, RegisterShellHookWindow,
                RegisterWindowMessageW, SetForegroundWindow, ShowWindowAsync, TranslateMessage,
                ASFW_ANY, EVENT_OBJECT_SHOW, EVENT_SYSTEM_FOREGROUND, FLASHWINFO, FLASHW_STOP,
                GWL_EXSTYLE, GWL_STYLE, GW_OWNER, MSG, OBJID_WINDOW, SC_RESTORE, SW_RESTORE,
                SW_SHOWNORMAL, WINDOW_EX_STYLE, WINDOW_STYLE, WINEVENT_OUTOFCONTEXT,
                WINEVENT_SKIPOWNPROCESS, WM_QUIT, WM_SYSCOMMAND, WNDCLASSW, WS_EX_NOACTIVATE,
                WS_EX_TOOLWINDOW, WS_THICKFRAME,
            },
        },
    },
    core::{PCWSTR, PWSTR, w},
};

const MAX_RECENT_ITEMS: usize = 4;
const FLASH_DEBOUNCE: Duration = Duration::from_millis(300);
const FLASH_COOLDOWN: Duration = Duration::from_secs(4);
const FLASH_SESSION_IDLE_RESET: Duration = Duration::from_secs(12);
const FLASH_SUPPRESS_AFTER_RICH: Duration = Duration::from_secs(2);
const RICH_DUPLICATE_WINDOW: Duration = Duration::from_secs(3);
const HSHELL_FLASH_CODE: usize = 0x8006;

static EVENT_TX: OnceLock<Sender<RawEvent>> = OnceLock::new();
static TOAST_TX: OnceLock<Sender<isize>> = OnceLock::new();
static SHELLHOOK_MSG: AtomicU32 = AtomicU32::new(0);

fn deserialize_u32_from_number<'de, D>(deserializer: D) -> Result<u32, D::Error>
where
    D: Deserializer<'de>,
{
    let val = serde_json::Value::deserialize(deserializer)?;
    match val {
        serde_json::Value::Number(num) => {
            if let Some(u) = num.as_u64() {
                Ok(u.min(u32::MAX as u64) as u32)
            } else if let Some(f) = num.as_f64() {
                if f.is_finite() && f >= 0.0 {
                    Ok(f.round().min(u32::MAX as f64) as u32)
                } else {
                    Err(serde::de::Error::custom("negative or non-finite number"))
                }
            } else {
                Err(serde::de::Error::custom("invalid numeric value"))
            }
        }
        _ => Err(serde::de::Error::custom("expected number")),
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NotifyConfig {
    enabled: bool,
    watch_wechat: bool,
    watch_qq: bool,
    watch_feishu: bool,
    watch_wecom: bool,
    island_popup: bool,
    sync_recent: bool,
    privacy_mode: bool,
    fullscreen_downgrade: bool,
    #[serde(deserialize_with = "deserialize_u32_from_number")]
    merge_window_sec: u32,
    #[serde(deserialize_with = "deserialize_u32_from_number")]
    popup_ttl_ms: u32,
}

impl Default for NotifyConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            watch_wechat: true,
            watch_qq: true,
            watch_feishu: true,
            watch_wecom: true,
            island_popup: true,
            sync_recent: true,
            privacy_mode: false,
            fullscreen_downgrade: true,
            merge_window_sec: 4,
            popup_ttl_ms: 4500,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum ImSource {
    WeChat,
    Qq,
    Feishu,
    WeCom,
}

impl ImSource {
    const ALL: [Self; 4] = [Self::WeChat, Self::Qq, Self::Feishu, Self::WeCom];

    fn key(self) -> &'static str {
        match self {
            Self::WeChat => "wechat",
            Self::Qq => "qq",
            Self::Feishu => "feishu",
            Self::WeCom => "wecom",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::WeChat => "微信",
            Self::Qq => "QQ",
            Self::Feishu => "飞书",
            Self::WeCom => "企业微信",
        }
    }

    fn icon_asset(self) -> &'static str {
        match self {
            Self::WeChat => "icons/wechat.png",
            Self::Qq => "icons/qq.png",
            Self::Feishu => "icons/feishu.png",
            Self::WeCom => "icons/wecom.png",
        }
    }

    fn accent_rgb(self) -> [u8; 3] {
        match self {
            Self::WeChat => [7, 193, 96],
            Self::Qq => [18, 183, 245],
            Self::Feishu => [51, 112, 255],
            Self::WeCom => [43, 122, 240],
        }
    }

    fn process_names(self) -> &'static [&'static str] {
        match self {
            Self::WeChat => &["weixin.exe", "wechat.exe"],
            Self::Qq => &["qq.exe"],
            Self::Feishu => &["feishu.exe", "lark.exe"],
            Self::WeCom => &["wxwork.exe"],
        }
    }

    fn preferred_classes(self) -> &'static [&'static str] {
        match self {
            Self::WeChat => &["WeChatMainWndForPC", "Qt51514QWindowIcon"],
            Self::Qq => &["Chrome_WidgetWin_1", "TXGuiFoundation"],
            Self::Feishu => &["Chrome_WidgetWin_1"],
            Self::WeCom => &["WeWorkWindow"],
        }
    }

    fn matches_preferred_class(self, cls: &str) -> bool {
        match self {
            // 微信 4.x 主窗类名为 Qt<版本>QWindowIcon，排除托盘消息窗 Qt*WxTrayIconMessageWindowClass。
            Self::WeChat => {
                cls == "WeChatMainWndForPC"
                    || (cls.starts_with("Qt") && cls.ends_with("QWindowIcon"))
            }
            _ => self.preferred_classes().iter().any(|&c| c == cls),
        }
    }

    fn from_process_name(file_name: &str) -> Option<Self> {
        let lower = file_name.to_ascii_lowercase();
        Self::ALL
            .into_iter()
            .find(|src| src.process_names().iter().any(|p| *p == lower))
    }

    fn from_item_id(item_id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|src| {
            let k = src.key();
            item_id == k || item_id.starts_with(&format!("{k}-"))
        })
    }
}

#[derive(Debug, Clone)]
enum RawEvent {
    Flash {
        source: ImSource,
        hwnd: isize,
        at: Instant,
    },
    RichToast {
        source: ImSource,
        sender: String,
        body: String,
        at: Instant,
    },
    ForegroundChanged {
        source: Option<ImSource>,
        fullscreen: bool,
    },
}

#[derive(Debug, Clone)]
struct PendingFlash {
    hwnd: isize,
    first_at: Instant,
}

#[derive(Debug, Clone)]
struct FlashSession {
    active: bool,
    last_emitted_at: Instant,
    last_seen_at: Instant,
}

#[derive(Debug, Clone)]
struct ChatMessage {
    item_id: String,
    source: ImSource,
    sender: String,
    body: String,
    burst_count: u32,
    unread: u32,
    arrived_at: Instant,
    time_hm: String,
}

struct NotifyPlugin {
    config: NotifyConfig,
    worker_started: bool,
    event_rx: Option<Receiver<RawEvent>>,
    hook_thread_id: Option<u32>,
    next_seq: u64,
    foreground_source: Option<ImSource>,
    is_fullscreen: bool,
    last_hwnd: HashMap<ImSource, isize>,
    last_exe_path: HashMap<ImSource, String>,
    pending_flashes: HashMap<ImSource, PendingFlash>,
    flash_sessions: HashMap<ImSource, FlashSession>,
    last_rich_at: HashMap<ImSource, Instant>,
    last_rich_fingerprint: HashMap<ImSource, (String, Instant)>,
    active_alert: Option<ChatMessage>,
    badge_unreads: HashMap<ImSource, u32>,
    recent_items: VecDeque<ChatMessage>,
    muted_until: Option<Instant>,
}

impl Default for NotifyPlugin {
    fn default() -> Self {
        Self {
            config: NotifyConfig::default(),
            worker_started: false,
            event_rx: None,
            hook_thread_id: None,
            next_seq: 1,
            foreground_source: None,
            is_fullscreen: false,
            last_hwnd: HashMap::new(),
            last_exe_path: HashMap::new(),
            pending_flashes: HashMap::new(),
            flash_sessions: HashMap::new(),
            last_rich_at: HashMap::new(),
            last_rich_fingerprint: HashMap::new(),
            active_alert: None,
            badge_unreads: HashMap::new(),
            recent_items: VecDeque::with_capacity(MAX_RECENT_ITEMS),
            muted_until: None,
        }
    }
}

impl Drop for NotifyPlugin {
    fn drop(&mut self) {
        if let Some(tid) = self.hook_thread_id.take() {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
    }
}

impl NotifyPlugin {
    fn ensure_workers(&mut self) {
        if self.worker_started {
            return;
        }
        self.worker_started = true;

        let (ev_tx, ev_rx) = mpsc::channel();
        let (toast_tx, toast_rx) = mpsc::channel();
        let (tid_tx, tid_rx) = mpsc::channel();

        let _ = EVENT_TX.set(ev_tx.clone());
        let _ = TOAST_TX.set(toast_tx);
        self.event_rx = Some(ev_rx);

        // L2: UI Automation 独立读取线程（纯客户端 COM，无 MSIX 要求、绝不阻塞 RPC）
        let uia_ev_tx = ev_tx.clone();
        let _ = thread::Builder::new()
            .name("notify-uia-reader".into())
            .spawn(move || uia_toast_reader_loop(toast_rx, uia_ev_tx));

        // L1 + L3: 纯 Win32 消息泵线程（HSHELL_FLASH + 前台/全屏事件 + Toast 窗口检测）
        let _ = thread::Builder::new()
            .name("notify-win32-hooks".into())
            .spawn(move || win32_hook_thread(tid_tx, ev_tx));

        if let Ok(tid) = tid_rx.recv_timeout(Duration::from_millis(500)) {
            self.hook_thread_id = Some(tid);
        }
    }

    fn is_source_enabled(&self, source: ImSource) -> bool {
        match source {
            ImSource::WeChat => self.config.watch_wechat,
            ImSource::Qq => self.config.watch_qq,
            ImSource::Feishu => self.config.watch_feishu,
            ImSource::WeCom => self.config.watch_wecom,
        }
    }

    fn is_muted(&mut self, now: Instant) -> bool {
        if let Some(until) = self.muted_until {
            if now < until {
                return true;
            }
            self.muted_until = None;
        }
        false
    }

    fn next_item_id(&mut self, source: ImSource) -> String {
        let seq = self.next_seq;
        self.next_seq = self.next_seq.saturating_add(1);
        format!("{}-{seq}", source.key())
    }

    fn drain_events(&mut self, now: Instant) {
        let mut events = Vec::new();
        if let Some(rx) = &self.event_rx {
            while let Ok(ev) = rx.try_recv() {
                events.push(ev);
            }
        }
        for ev in events {
            self.handle_raw_event(ev, now);
        }
        self.flush_pending_flashes(now);
    }

    fn handle_raw_event(&mut self, event: RawEvent, now: Instant) {
        match event {
            RawEvent::ForegroundChanged { source, fullscreen } => {
                self.foreground_source = source;
                self.is_fullscreen = fullscreen;
                // 切回对应 IM 时，自动消除弹窗与旁侧小图标，并复位上升沿闪烁会话
                if let Some(active_source) = source {
                    self.pending_flashes.remove(&active_source);
                    self.clear_source_unread(active_source, None);
                }
            }
            RawEvent::Flash { source, hwnd, at } => {
                if !self.config.enabled || !self.is_source_enabled(source) {
                    return;
                }
                if hwnd != 0 {
                    self.last_hwnd.insert(source, hwnd);
                    if let Some(path) = hwnd_to_exe_path(HWND(hwnd as *mut core::ffi::c_void)) {
                        self.last_exe_path.insert(source, path);
                    }
                }
                // 正在当前聊天窗口时不打扰，并复位闪烁会话
                if self.foreground_source == Some(source) {
                    self.flash_sessions.remove(&source);
                    return;
                }
                // 刚刚已经收到过该应用的富文本 Toast，直接吞并伴随闪烁
                if let Some(&rich_at) = self.last_rich_at.get(&source) {
                    if at.saturating_duration_since(rich_at) <= FLASH_SUPPRESS_AFTER_RICH {
                        if let Some(session) = self.flash_sessions.get_mut(&source) {
                            session.last_seen_at = at;
                        }
                        return;
                    }
                }

                // 上升沿去重 + 冷却防抖：同一轮持续闪烁只记 1 次，静默超时后才允许重新触发
                if let Some(session) = self.flash_sessions.get_mut(&source) {
                    let idle = at.saturating_duration_since(session.last_seen_at);
                    session.last_seen_at = at;
                    if idle >= FLASH_SESSION_IDLE_RESET {
                        session.active = false;
                    }
                    if session.active {
                        return;
                    }
                    if at.saturating_duration_since(session.last_emitted_at) < FLASH_COOLDOWN {
                        return;
                    }
                }

                // 缓存一小段防抖窗口等待 L2 UIA 正文补位；窗口内连续闪烁不再累加计数
                self.pending_flashes
                    .entry(source)
                    .and_modify(|p| {
                        if hwnd != 0 {
                            p.hwnd = hwnd;
                        }
                    })
                    .or_insert(PendingFlash { hwnd, first_at: at });
            }
            RawEvent::RichToast {
                source,
                sender,
                body,
                at,
            } => {
                if !self.config.enabled || !self.is_source_enabled(source) {
                    return;
                }
                if self.foreground_source == Some(source) {
                    return;
                }

                // 3 秒内相同正文指纹去重，避免系统弹窗重绘重复入队
                let fp = format!("{sender}\x1f{body}");
                if let Some((prev_fp, prev_at)) = self.last_rich_fingerprint.get(&source) {
                    if *prev_fp == fp
                        && at.saturating_duration_since(*prev_at) <= RICH_DUPLICATE_WINDOW
                    {
                        return;
                    }
                }
                self.last_rich_fingerprint.insert(source, (fp, at));
                self.last_rich_at.insert(source, at);
                // 富文本到达，立刻吸收尚未发射的 L1 闪烁占位，并标记本轮闪烁会话已消费
                self.pending_flashes.remove(&source);
                self.flash_sessions.insert(
                    source,
                    FlashSession {
                        active: true,
                        last_emitted_at: at,
                        last_seen_at: at,
                    },
                );

                let item_id = self.next_item_id(source);
                let msg = ChatMessage {
                    item_id,
                    source,
                    sender,
                    body,
                    burst_count: 1,
                    unread: 1,
                    arrived_at: now,
                    time_hm: format_local_hm(),
                };
                self.ingest_message(msg, now);
            }
        }
    }

    fn flush_pending_flashes(&mut self, now: Instant) {
        let mut ready = Vec::new();
        for (&source, pending) in &self.pending_flashes {
            if now.saturating_duration_since(pending.first_at) >= FLASH_DEBOUNCE {
                ready.push((source, pending.clone()));
            }
        }
        for (source, pending) in ready {
            self.pending_flashes.remove(&source);
            if !self.config.enabled
                || !self.is_source_enabled(source)
                || self.foreground_source == Some(source)
            {
                continue;
            }
            if pending.hwnd != 0 {
                self.last_hwnd.insert(source, pending.hwnd);
            }
            // 上升沿正式发射，锁定本轮闪烁会话，后续同批 HSHELL_FLASH 全部拦截
            self.flash_sessions.insert(
                source,
                FlashSession {
                    active: true,
                    last_emitted_at: now,
                    last_seen_at: now,
                },
            );
            let item_id = self.next_item_id(source);
            let msg = ChatMessage {
                item_id,
                source,
                sender: source.label().to_string(),
                body: "收到新消息".to_string(),
                burst_count: 1,
                unread: 1,
                arrived_at: now,
                time_hm: format_local_hm(),
            };
            self.ingest_message(msg, now);
        }
    }

    fn ingest_message(&mut self, mut msg: ChatMessage, now: Instant) {
        let merge_window = Duration::from_secs(self.config.merge_window_sec.max(1) as u64);

        // 最近通知流：同来源同发件人在合并窗口内就地聚合
        if let Some(front) = self.recent_items.front_mut() {
            if front.source == msg.source
                && front.sender == msg.sender
                && now.saturating_duration_since(front.arrived_at) <= merge_window
            {
                front.burst_count = front.burst_count.saturating_add(msg.burst_count);
                front.unread = front.unread.saturating_add(msg.unread);
                front.body = msg.body.clone();
                front.arrived_at = now;
                front.time_hm = msg.time_hm.clone();
                msg.burst_count = front.burst_count;
                msg.unread = front.unread;
            } else {
                self.recent_items.push_front(msg.clone());
                while self.recent_items.len() > MAX_RECENT_ITEMS {
                    self.recent_items.pop_back();
                }
            }
        } else {
            self.recent_items.push_front(msg.clone());
        }

        if self.is_muted(now) {
            return;
        }

        // 路由规则：
        // 1. 隐私模式 -> 仅旁侧小图标
        // 2. 全屏且开启降级 -> 降级为旁侧小图标，不弹抢占横幅
        // 3. 普通模式 -> 弹灵动岛横幅，到期自动收起且不留存旁侧小图标
        let use_side_badge = self.config.privacy_mode
            || (self.config.fullscreen_downgrade && self.is_fullscreen);

        if use_side_badge {
            let entry = self.badge_unreads.entry(msg.source).or_insert(0);
            *entry = entry.saturating_add(msg.unread.max(1));
            self.active_alert = None;
        } else if self.config.island_popup {
            self.active_alert = Some(msg);
        }
    }

    fn render_slots(&mut self, slots: &mut Outputs<'_>, now: Instant) -> io::Result<()> {
        if !self.config.enabled {
            return slots.replace(std::iter::empty());
        }

        let mut cards = Vec::with_capacity(ImSource::ALL.len() + 1 + MAX_RECENT_ITEMS);

        // 1. 旁侧小图标（隐私模式或全屏降级时产生，点击或切回应用后消失）
        for source in ImSource::ALL {
            let unread = self.badge_unreads.get(&source).copied().unwrap_or(0);
            if unread == 0 {
                continue;
            }
            let label = if unread > 1 {
                format!("{} · {} 条新消息", source.label(), unread)
            } else {
                format!("{} · 新消息", source.label())
            };
            cards.push(card(
                "badge",
                source.key(),
                build_badge_content(source, &label, unread, true)?,
            ));
        }

        // 2. 灵动岛弹窗（普通模式使用，到期自动收起且不留存旁侧小图标）
        if !self.config.privacy_mode
            && !(self.config.fullscreen_downgrade && self.is_fullscreen)
            && self.config.island_popup
        {
            let ttl = Duration::from_millis(self.config.popup_ttl_ms.max(1000) as u64);
            if let Some(alert) = &self.active_alert {
                if now.saturating_duration_since(alert.arrived_at) <= ttl {
                    let title = if alert.sender == alert.source.label() {
                        if alert.burst_count > 1 {
                            format!("{} ({}条)", alert.source.label(), alert.burst_count)
                        } else {
                            alert.source.label().to_string()
                        }
                    } else if alert.burst_count > 1 {
                        format!(
                            "{} · {} ({}条)",
                            alert.source.label(),
                            alert.sender,
                            alert.burst_count
                        )
                    } else {
                        format!("{} · {}", alert.source.label(), alert.sender)
                    };
                    cards.push(card(
                        "alert",
                        alert.source.key(),
                        SlotContent::Notice {
                            title: ensure_non_empty(preview(&title, 64), "新消息"),
                            detail: preview(&alert.body, 192),
                        },
                    ));
                } else {
                    // 到期直接清除，不转入旁侧留存
                    self.active_alert = None;
                }
            }
        } else {
            self.active_alert = None;
        }

        // 3. 搭子页「最近通知」流（companion_feed / feed_item）
        if self.config.sync_recent {
            for msg in self.recent_items.iter().take(MAX_RECENT_ITEMS) {
                let (title, detail) = if self.config.privacy_mode {
                    (
                        format!("{} · 新消息", msg.source.label()),
                        "内容已隐藏，点击打开对应窗口".to_string(),
                    )
                } else if msg.sender == msg.source.label() {
                    let body = if msg.burst_count > 1 {
                        format!("收到 {} 条新消息", msg.burst_count)
                    } else {
                        msg.body.clone()
                    };
                    (msg.source.label().to_string(), body)
                } else if msg.burst_count > 1 {
                    (
                        format!("{} · {}", msg.source.label(), msg.sender),
                        format!("({}条) {}", msg.burst_count, msg.body),
                    )
                } else {
                    (
                        format!("{} · {}", msg.source.label(), msg.sender),
                        msg.body.clone(),
                    )
                };

                cards.push(card(
                    "recent",
                    msg.item_id.clone(),
                    build_feed_item_content(
                        msg.source,
                        &title,
                        &detail,
                        &msg.time_hm,
                        msg.unread,
                    )?,
                ));
            }
        }

        slots.replace(cards)
    }

    fn resolve_action_source(&self, action: &SlotAction) -> ImSource {
        ImSource::from_item_id(&action.address.item_id)
            .or_else(|| self.active_alert.as_ref().map(|m| m.source))
            .or_else(|| self.recent_items.front().map(|m| m.source))
            .unwrap_or(ImSource::WeChat)
    }

    fn clear_source_unread(&mut self, source: ImSource, clicked_item_id: Option<&str>) {
        self.badge_unreads.remove(&source);
        self.flash_sessions.remove(&source);
        if self
            .active_alert
            .as_ref()
            .is_some_and(|alert| alert.source == source)
        {
            self.active_alert = None;
        }
        for item in &mut self.recent_items {
            if item.source == source
                && clicked_item_id.is_none_or(|id| id == source.key() || id == item.item_id)
            {
                item.unread = 0;
            }
        }
    }
}

impl DataPlugin for NotifyPlugin {
    fn poll_interval(&self) -> Duration {
        Duration::from_millis(200)
    }

    fn configure(&mut self, config: PluginConfig) -> io::Result<()> {
        let was_privacy = self.config.privacy_mode;
        self.config = serde_json::from_value(serde_json::Value::Object(config.values))?;
        if !self.config.enabled {
            self.active_alert = None;
            self.badge_unreads.clear();
            self.pending_flashes.clear();
            self.flash_sessions.clear();
        } else if was_privacy && !self.config.privacy_mode {
            self.badge_unreads.clear();
        } else if !was_privacy && self.config.privacy_mode {
            self.active_alert = None;
        }
        Ok(())
    }

    fn poll(&mut self, slots: &mut Outputs<'_>) -> io::Result<()> {
        self.ensure_workers();
        let now = Instant::now();
        self.drain_events(now);
        self.render_slots(slots, now)
    }

    fn action(&mut self, action: SlotAction) -> io::Result<()> {
        let source = self.resolve_action_source(&action);
        match action.action.as_str() {
            "open_chat" => {
                self.clear_source_unread(source, Some(&action.address.item_id));
                let cached = self.last_hwnd.get(&source).copied();
                let cached_exe = self.last_exe_path.get(&source).cloned();
                let _ = thread::Builder::new()
                    .name("notify-focus-window".into())
                    .spawn(move || {
                        focus_im_window(source, cached, cached_exe.as_deref());
                    });
                Ok(())
            }
            "mark_read" => {
                self.clear_source_unread(source, None);
                Ok(())
            }
            "mute_30m" => {
                self.active_alert = None;
                self.badge_unreads.clear();
                self.muted_until = Some(Instant::now() + Duration::from_secs(30 * 60));
                Ok(())
            }
            _ => Err(invalid("unknown action")),
        }
    }
}

fn write_status(status: &str) {
    if let Ok(dir) = lumi_sdk::storage::data_dir() {
        let _ = fs::write(dir.join("notify-status.txt"), status);
    }
}

fn win32_hook_thread(tid_tx: Sender<u32>, ev_tx: Sender<RawEvent>) {
    let tid = unsafe { GetCurrentThreadId() };
    let _ = tid_tx.send(tid);

    unsafe {
        let hmod = GetModuleHandleW(None).unwrap_or_default();
        let hinst = HINSTANCE(hmod.0);
        let class_name = w!("AetherNotifyHookClass");

        let wc = WNDCLASSW {
            lpfnWndProc: Some(hook_wnd_proc),
            hInstance: hinst,
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        // 必须创建不可见的顶层窗口（父窗口为 HWND::default()，不能用 HWND_MESSAGE），
        // 否则 RegisterShellHookWindow 收不到 HSHELL_FLASH 广播
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class_name,
            w!("AetherNotifyHook"),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            HWND::default(),
            None,
            hinst,
            None,
        )
        .unwrap_or_default();

        let shell_msg = RegisterWindowMessageW(w!("SHELLHOOK"));
        SHELLHOOK_MSG.store(shell_msg, Ordering::Relaxed);
        let shell_ok = !hwnd.0.is_null() && RegisterShellHookWindow(hwnd).as_bool();

        let fg_hook = SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        let show_hook = SetWinEventHook(
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_SHOW,
            None,
            Some(win_event_proc),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        );

        // 同步初始前台状态
        let initial_fg = GetForegroundWindow();
        let _ = ev_tx.send(RawEvent::ForegroundChanged {
            source: hwnd_to_im_source(initial_fg),
            fullscreen: is_fullscreen_active(initial_fg),
        });

        write_status(&format!(
            "running | l1_shell_hook={shell_ok} | l3_fg_hook={} | l2_show_hook={}",
            !fg_hook.is_invalid(),
            !show_hook.is_invalid(),
        ));

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }

        if !fg_hook.is_invalid() {
            let _ = UnhookWinEvent(fg_hook);
        }
        if !show_hook.is_invalid() {
            let _ = UnhookWinEvent(show_hook);
        }
        if shell_ok {
            let _ = DeregisterShellHookWindow(hwnd);
        }
        if !hwnd.0.is_null() {
            let _ = DestroyWindow(hwnd);
        }
    }
}

unsafe extern "system" fn hook_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let shell_msg = SHELLHOOK_MSG.load(Ordering::Relaxed);
    if shell_msg != 0 && msg == shell_msg && wparam.0 == HSHELL_FLASH_CODE {
        let target_hwnd = HWND(lparam.0 as *mut core::ffi::c_void);
        if let Some(source) = hwnd_to_im_source(target_hwnd) {
            if let Some(tx) = EVENT_TX.get() {
                let _ = tx.send(RawEvent::Flash {
                    source,
                    hwnd: lparam.0,
                    at: Instant::now(),
                });
            }
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    if hwnd.0.is_null() || id_object != OBJID_WINDOW.0 {
        return;
    }

    if event == EVENT_SYSTEM_FOREGROUND {
        if let Some(tx) = EVENT_TX.get() {
            let _ = tx.send(RawEvent::ForegroundChanged {
                source: hwnd_to_im_source(hwnd),
                fullscreen: is_fullscreen_active(hwnd),
            });
        }
    } else if event == EVENT_OBJECT_SHOW && is_windows_toast_window(hwnd) {
        if let Some(tx) = TOAST_TX.get() {
            let _ = tx.send(hwnd.0 as isize);
        }
    }
}

fn is_windows_toast_window(hwnd: HWND) -> bool {
    let class_name = get_window_class(hwnd);
    if class_name != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let title = get_window_title(hwnd);
    let lower = title.to_ascii_lowercase();
    title.contains("通知") || lower.contains("notification")
}

fn uia_toast_reader_loop(toast_rx: Receiver<isize>, ev_tx: Sender<RawEvent>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let uia: IUIAutomation = match unsafe {
        CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)
    } {
        Ok(instance) => instance,
        Err(_) => return,
    };

    while let Ok(raw_hwnd) = toast_rx.recv() {
        // 等待 Toast 弹窗内文本元素完成布局
        thread::sleep(Duration::from_millis(80));
        let hwnd = HWND(raw_hwnd as *mut core::ffi::c_void);
        if !unsafe { IsWindow(hwnd).as_bool() } {
            continue;
        }
        let texts = read_toast_texts(&uia, hwnd);
        if let Some((source, sender, body)) = parse_toast_texts(&texts) {
            let _ = ev_tx.send(RawEvent::RichToast {
                source,
                sender,
                body,
                at: Instant::now(),
            });
        }
    }
}

fn read_toast_texts(uia: &IUIAutomation, hwnd: HWND) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(root) = (unsafe { uia.ElementFromHandle(hwnd) }) else {
        return out;
    };
    let Ok(cond) = (unsafe { uia.CreateTrueCondition() }) else {
        return out;
    };
    let Ok(elements) = (unsafe { root.FindAll(TreeScope_Descendants, &cond) }) else {
        return out;
    };
    let Ok(len) = (unsafe { elements.Length() }) else {
        return out;
    };

    for i in 0..len.min(32) {
        let Ok(el) = (unsafe { elements.GetElement(i) }) else {
            continue;
        };
        let Ok(ctrl_type) = (unsafe { el.CurrentControlType() }) else {
            continue;
        };
        if ctrl_type != UIA_TextControlTypeId {
            continue;
        }
        if let Ok(name) = unsafe { el.CurrentName() } {
            let text = name.to_string();
            let trimmed = text.trim();
            if !trimmed.is_empty() && !out.iter().any(|existing| existing == trimmed) {
                out.push(trimmed.to_string());
            }
        }
    }
    out
}

fn parse_toast_texts(texts: &[String]) -> Option<(ImSource, String, String)> {
    if texts.is_empty() {
        return None;
    }

    let mut source = None;
    let mut start_idx = 0;

    if let Some(s) = classify_app_label(&texts[0]) {
        source = Some(s);
        start_idx = 1;
    } else {
        for (idx, item) in texts.iter().enumerate() {
            if let Some(s) = classify_app_label(item) {
                source = Some(s);
                if idx == 0 {
                    start_idx = 1;
                }
                break;
            }
        }
    }

    let source = source?;
    let payload: Vec<&str> = texts[start_idx..]
        .iter()
        .map(String::as_str)
        .filter(|s| classify_app_label(s) != Some(source))
        .collect();

    if payload.is_empty() {
        return Some((source, source.label().to_string(), "收到新消息".to_string()));
    }

    let sender = payload[0].to_string();
    let body = if payload.len() > 1 {
        payload[1..].join(" ")
    } else {
        "发来一条新消息".to_string()
    };

    Some((source, sender, body))
}

fn classify_app_label(label: &str) -> Option<ImSource> {
    let trimmed = label.trim();
    let lower = trimmed.to_ascii_lowercase();

    // 必须先判断企业微信，避免被「微信」关键词误吞
    if trimmed == "企业微信"
        || trimmed.starts_with("企业微信")
        || lower == "wecom"
        || lower == "wxwork"
        || lower.starts_with("wecom")
    {
        return Some(ImSource::WeCom);
    }
    if trimmed == "飞书"
        || trimmed.starts_with("飞书")
        || lower == "feishu"
        || lower == "lark"
        || lower.starts_with("lark")
    {
        return Some(ImSource::Feishu);
    }
    if trimmed == "微信"
        || lower == "wechat"
        || lower == "weixin"
        || trimmed.starts_with("微信")
    {
        return Some(ImSource::WeChat);
    }
    if lower == "qq" || lower == "qqnt" || trimmed == "腾讯QQ" || lower == "tencent qq" {
        return Some(ImSource::Qq);
    }
    None
}

fn hwnd_to_im_source(hwnd: HWND) -> Option<ImSource> {
    let file_name = hwnd_to_exe_path(hwnd).and_then(|p| {
        Path::new(&p)
            .file_name()
            .and_then(|n| n.to_str())
            .map(ToOwned::to_owned)
    })?;
    ImSource::from_process_name(&file_name)
}

fn hwnd_to_exe_path(hwnd: HWND) -> Option<String> {
    if hwnd.0.is_null() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 {
        return None;
    }
    process_full_path(pid)
}

fn process_full_path(pid: u32) -> Option<String> {
    unsafe {
        let proc_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 512];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            proc_handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(proc_handle);
        if !ok || len == 0 {
            return None;
        }
        let path_os = OsString::from_wide(&buf[..len as usize]);
        path_os.into_string().ok()
    }
}

fn get_window_class(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn get_window_title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    if len <= 0 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..len as usize])
}

fn is_fullscreen_active(fg_hwnd: HWND) -> bool {
    if let Ok(state) = unsafe { SHQueryUserNotificationState() } {
        if matches!(
            state,
            QUNS_BUSY | QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE
        ) {
            return true;
        }
    }

    if fg_hwnd.0.is_null() {
        return false;
    }
    let class_name = get_window_class(fg_hwnd);
    if matches!(
        class_name.as_str(),
        "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
    ) {
        return false;
    }

    let mut rect = RECT::default();
    if unsafe { GetWindowRect(fg_hwnd, &mut rect) }.is_err() {
        return false;
    }
    let monitor = unsafe { MonitorFromWindow(fg_hwnd, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return false;
    }
    let mon = info.rcMonitor;
    rect.left <= mon.left
        && rect.top <= mon.top
        && rect.right >= mon.right
        && rect.bottom >= mon.bottom
}

fn build_badge_content(
    source: ImSource,
    label: &str,
    unread: u32,
    pulse: bool,
) -> io::Result<SlotContent> {
    let payload = json!({
        "template": "badge",
        "icon": { "asset": source.icon_asset() },
        "label": ensure_non_empty(preview(label, 64), "新消息"),
        "unread": unread,
        "pulse": pulse,
        "accent": source.accent_rgb(),
    });
    serde_json::from_value(payload).map_err(io::Error::from)
}

fn build_feed_item_content(
    source: ImSource,
    title: &str,
    detail: &str,
    time_text: &str,
    unread: u32,
) -> io::Result<SlotContent> {
    let payload = json!({
        "template": "feed_item",
        "icon": { "asset": source.icon_asset() },
        "title": ensure_non_empty(preview(title, 64), "新消息"),
        "detail": preview(detail, 128),
        "time_text": preview(time_text, 16),
        "unread": unread,
        "accent": source.accent_rgb(),
    });
    serde_json::from_value(payload).map_err(io::Error::from)
}

fn ensure_non_empty(s: String, fallback: &str) -> String {
    if s.trim().is_empty() {
        fallback.to_string()
    } else {
        s
    }
}

fn format_local_hm() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let local_secs = secs.saturating_add(8 * 3600);
    let hours = (local_secs / 3600) % 24;
    let minutes = (local_secs % 3600) / 60;
    format!("{hours:02}:{minutes:02}")
}

#[derive(Default)]
struct WechatWindows {
    cached: Option<HWND>,
    path: Option<String>,
    versions: u8,
    best: Option<((bool, bool, bool, i64), HWND, u32)>,
}

impl WechatWindows {
    fn consider(&mut self, hwnd: HWND, pid: u32, path: &str, visible: bool, area: i64) {
        let same_path = self
            .path
            .as_ref()
            .is_some_and(|p| p.eq_ignore_ascii_case(path));
        let exact = self.cached == Some(hwnd) && (same_path || self.path.is_none());
        let rank = (exact, same_path, visible, area);
        if self.best.is_none_or(|(old, _, _)| rank > old) {
            self.best = Some((rank, hwnd, pid));
        }
    }
}

fn wechat_main_class(cls: &str, style: u32) -> bool {
    // 4.x 登录窗也用 Qt 类名，仅接受具备可调整尺寸边框的主窗。
    cls == "WeChatMainWndForPC"
        || (ImSource::WeChat.matches_preferred_class(cls) && style & WS_THICKFRAME.0 != 0)
}

struct EnumContext {
    wechat: WechatWindows,
    source: ImSource,
    visible_preferred: Option<(HWND, i64)>,
    visible_fallback: Option<(HWND, i64)>,
    exe_path: Option<String>,
}

fn update_best(slot: &mut Option<(HWND, i64)>, hwnd: HWND, area: i64) {
    if slot.is_none_or(|(_, best_area)| area > best_area) {
        *slot = Some((hwnd, area));
    }
}

/// 仅允许激活无拥有者且非工具/免激活样式的顶层主窗口。
fn is_activatable_app_window_style(ex_style: u32, has_owner: bool) -> bool {
    !has_owner && (ex_style & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0)
}

fn window_area_if_normal(hwnd: HWND) -> Option<i64> {
    unsafe {
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let width = i64::from(rect.right - rect.left);
        let height = i64::from(rect.bottom - rect.top);
        (width >= 200 && height >= 150).then_some(width * height)
    }
}

/// 返回“可见且任务栏最小化”或“可见且具备正常尺寸”主窗的估算面积；
/// 绝不触碰托盘隐藏窗口（!IsWindowVisible）或 DWM 遮蔽窗口，避免外部强显导致 Qt/Electron 冻结。
fn direct_activatable_area(hwnd: HWND) -> Option<i64> {
    unsafe {
        if !IsWindow(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() {
            return None;
        }
        let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let has_owner = GetWindow(hwnd, GW_OWNER).is_ok();
        if !is_activatable_app_window_style(ex_style, has_owner) {
            return None;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        );
        if cloaked != 0 {
            return None;
        }
        if IsIconic(hwnd).as_bool() {
            return Some(1);
        }
        window_area_if_normal(hwnd)
    }
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let ctx = &mut *(lparam.0 as *mut EnumContext);

    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, Some(&mut pid));
    if pid == 0 {
        return TRUE;
    }

    let Some(full_path) = process_full_path(pid) else {
        return TRUE;
    };
    let Some(file_name) = Path::new(&full_path).file_name().and_then(|n| n.to_str()) else {
        return TRUE;
    };
    if ImSource::from_process_name(file_name) != Some(ctx.source) {
        return TRUE;
    }

    if ctx.source == ImSource::WeChat {
        ctx.wechat.versions |= if file_name.eq_ignore_ascii_case("weixin.exe") {
            2
        } else {
            1
        };
        if !wechat_main_class(
            &get_window_class(hwnd),
            GetWindowLongPtrW(hwnd, GWL_STYLE) as u32,
        ) {
            return TRUE;
        }
        if let Some(area) = direct_activatable_area(hwnd) {
            ctx.wechat.consider(hwnd, pid, &full_path, true, area);
        } else if !IsWindowVisible(hwnd).as_bool()
            && is_activatable_app_window_style(
                GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
                GetWindow(hwnd, GW_OWNER).is_ok(),
            )
        {
            if let Some(area) = window_area_if_normal(hwnd) {
                ctx.wechat.consider(hwnd, pid, &full_path, false, area);
            }
        }
        return TRUE;
    }

    // 即使主窗收在托盘里，也先记下进程 exe 路径，供托盘单实例唤起使用
    if ctx.exe_path.is_none() {
        ctx.exe_path = Some(full_path);
    }

    let cls = get_window_class(hwnd);
    let is_preferred = ctx.source.matches_preferred_class(&cls);

    if let Some(area) = direct_activatable_area(hwnd) {
        if is_preferred {
            update_best(&mut ctx.visible_preferred, hwnd, area);
        } else if !get_window_title(hwnd).is_empty() {
            update_best(&mut ctx.visible_fallback, hwnd, area);
        }
    }

    TRUE
}

fn activate_visible_window(hwnd: HWND) -> bool {
    if direct_activatable_area(hwnd).is_none() {
        return false;
    }

    unsafe {
        let stop = FLASHWINFO {
            cbSize: size_of::<FLASHWINFO>() as u32,
            hwnd,
            dwFlags: FLASHW_STOP,
            uCount: 0,
            dwTimeout: 0,
        };
        let _ = FlashWindowEx(&stop);

        // 仅对可见且真正处于最小化状态的窗口发起异步恢复，避免跨进程同步调用卡死目标 UI 线程
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindowAsync(hwnd, SW_RESTORE);
            thread::sleep(Duration::from_millis(50));
        }

        let mut target_pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut target_pid));
        let _ = AllowSetForegroundWindow(if target_pid != 0 {
            target_pid
        } else {
            ASFW_ANY
        });
        let _ = SetForegroundWindow(hwnd);
    }
    // 只要已定位到可见/最小化主窗并完成激活请求，就不回退 ShellExecute 重复拉起客户端。
    true
}

fn launch_single_instance_fallback(exe_path: &str) -> bool {
    if exe_path.is_empty() {
        return false;
    }
    let wide: Vec<u16> = OsStr::new(exe_path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        let co_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let res = ShellExecuteW(
            HWND::default(),
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
        if co_ok {
            CoUninitialize();
        }
        (res.0 as isize) > 32
    }
}

fn wechat_tray_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "微信" | "wechat" | "weixin"
    )
}

// 在点击工作线程内调用系统托盘的默认操作，让微信自行恢复 Qt 状态。
// 多个同名图标无法确认所属进程，交由指定 HWND 处理。
fn wechat_tray_action() -> Option<IUIAutomationInvokePattern> {
    // SAFETY: 调用方已初始化 COM，所有接口均在此线程释放。
    unsafe {
        let uia: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let cond = uia.CreateTrueCondition().ok()?;
        let mut button = None;
        for cls in [
            w!("Shell_TrayWnd"),
            w!("TopLevelWindowForOverflowXamlIsland"),
            w!("NotifyIconOverflowWindow"),
        ] {
            let Ok(shell) = FindWindowW(cls, PCWSTR::null()) else {
                continue;
            };
            let root = uia.ElementFromHandle(shell).ok()?;
            let elements = root.FindAll(TreeScope_Descendants, &cond).ok()?;
            for i in 0..elements.Length().ok()? {
                let Ok(el) = elements.GetElement(i) else {
                    continue;
                };
                if !el
                    .CurrentClassName()
                    .is_ok_and(|c| c.to_string() == "SystemTray.NormalButton")
                    || !el
                        .CurrentName()
                        .is_ok_and(|n| wechat_tray_name(&n.to_string()))
                {
                    continue;
                }
                if button.replace(el).is_some() {
                    return None;
                }
            }
        }
        let invoke: IUIAutomationInvokePattern =
            button?.GetCurrentPatternAs(UIA_InvokePatternId).ok()?;
        Some(invoke)
    }
}

fn focus_wechat(windows: WechatWindows) {
    let Some((_, hwnd, pid)) = windows.best else {
        return;
    };
    // SAFETY: 重查窗口进程，避免枚举结束后句柄被复用。不强显隐藏窗口，也不启动新实例。
    unsafe {
        let mut current = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut current));
        if current != pid || activate_visible_window(hwnd) || IsWindowVisible(hwnd).as_bool() {
            return;
        }
        let _ = AllowSetForegroundWindow(pid);
        if windows.versions.count_ones() == 1 && CoInitializeEx(None, COINIT_MULTITHREADED).is_ok()
        {
            let invoked = wechat_tray_action().is_some_and(|action| action.Invoke().is_ok());
            CoUninitialize();
            if invoked {
                return;
            }
        }
        GetWindowThreadProcessId(hwnd, Some(&mut current));
        if current == pid && !IsWindowVisible(hwnd).as_bool() {
            let _ = PostMessageW(hwnd, WM_SYSCOMMAND, WPARAM(SC_RESTORE as usize), LPARAM(0));
        }
    }
}

fn focus_im_window(source: ImSource, cached_hwnd: Option<isize>, cached_exe_path: Option<&str>) {
    // 1. 仅当缓存句柄仍归属该来源且是可见/最小化主窗时，直接异步激活并返回
    if let Some(raw) = cached_hwnd.filter(|_| source != ImSource::WeChat) {
        if raw != 0 {
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            if hwnd_to_im_source(hwnd) == Some(source) && activate_visible_window(hwnd) {
                return;
            }
        }
    }

    // 2. 枚举当前可见/最小化主窗，同时记录运行中的 exe 路径
    let mut ctx = EnumContext {
        source,
        wechat: WechatWindows {
            cached: cached_hwnd.map(|raw| HWND(raw as *mut core::ffi::c_void)),
            path: cached_exe_path.map(str::to_owned),
            ..Default::default()
        },
        visible_preferred: None,
        visible_fallback: None,
        exe_path: None,
    };
    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut ctx as *mut EnumContext as isize),
        );
    }

    if source == ImSource::WeChat {
        return focus_wechat(ctx.wechat);
    }

    if let Some((hwnd, _)) = ctx.visible_preferred.or(ctx.visible_fallback) {
        if activate_visible_window(hwnd) {
            return;
        }
    }

    // 3. 未找到可见/最小化主窗（如隐藏在系统托盘）时，通过应用自身单实例入口唤起，
    //    让 Qt/Electron/企微等客户端在自身 UI 线程安全恢复窗口状态，避免外部强显冻结。
    if let Some(exe_path) = ctx.exe_path.as_deref().or(cached_exe_path) {
        let _ = launch_single_instance_fallback(exe_path);
    }
}

fn main() -> io::Result<()> {
    data_plugin::run("notify", NotifyPlugin::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_is_valid_and_parses_default_config() {
        let manifest: lumi_sdk::Manifest =
            serde_json::from_str(include_str!("../manifest.json")).unwrap();
        manifest.validate().unwrap();
        let values = manifest.config_values(Default::default()).unwrap();
        let cfg: NotifyConfig = serde_json::from_value(serde_json::Value::Object(values)).unwrap();
        assert!(cfg.enabled);
        assert!(cfg.watch_wechat);
        assert!(cfg.watch_qq);
        assert!(cfg.watch_feishu);
        assert!(cfg.watch_wecom);
        assert!(!cfg.privacy_mode);
        assert!(cfg.fullscreen_downgrade);
        assert_eq!(cfg.merge_window_sec, 4);
        assert_eq!(cfg.popup_ttl_ms, 4500);
    }

    #[test]
    fn badge_and_feed_item_validate_against_sdk() {
        let badge = build_badge_content(ImSource::WeChat, "微信 · 新消息", 2, true).unwrap();
        badge.validate("badge").unwrap();

        let feed = build_feed_item_content(
            ImSource::Feishu,
            "飞书 · 项目群",
            "评审会议提前到三点",
            "14:30",
            1,
        )
        .unwrap();
        feed.validate("feed_item").unwrap();
    }

    #[test]
    fn item_id_routes_back_to_source() {
        assert_eq!(ImSource::from_item_id("wechat"), Some(ImSource::WeChat));
        assert_eq!(ImSource::from_item_id("wechat-42"), Some(ImSource::WeChat));
        assert_eq!(ImSource::from_item_id("qq"), Some(ImSource::Qq));
        assert_eq!(ImSource::from_item_id("qq-7"), Some(ImSource::Qq));
        assert_eq!(ImSource::from_item_id("feishu-3"), Some(ImSource::Feishu));
        assert_eq!(ImSource::from_item_id("wecom-9"), Some(ImSource::WeCom));
        assert_eq!(ImSource::from_item_id("other"), None);
    }

    #[test]
    fn rising_edge_dedups_continuous_taskbar_flashes() {
        let mut plugin = NotifyPlugin::default();
        plugin.config.privacy_mode = true; // 便于直接断言 badge_unreads
        let t0 = Instant::now();

        // 同一条消息连续闪 4 次（每 500ms 一次），只应记为 1 条未读
        for i in 0..4 {
            let at = t0 + Duration::from_millis(i * 500);
            plugin.handle_raw_event(
                RawEvent::Flash {
                    source: ImSource::WeChat,
                    hwnd: 1001,
                    at,
                },
                at,
            );
            plugin.flush_pending_flashes(at + Duration::from_millis(350));
        }
        assert_eq!(plugin.badge_unreads.get(&ImSource::WeChat), Some(&1));

        // 切回微信再切走后，新来的闪烁应立刻作为新的上升沿触发
        let t_focus = t0 + Duration::from_secs(3);
        plugin.handle_raw_event(
            RawEvent::ForegroundChanged {
                source: Some(ImSource::WeChat),
                fullscreen: false,
            },
            t_focus,
        );
        assert_eq!(plugin.badge_unreads.get(&ImSource::WeChat), None);

        plugin.handle_raw_event(
            RawEvent::ForegroundChanged {
                source: None,
                fullscreen: false,
            },
            t_focus + Duration::from_millis(100),
        );
        let t_next = t_focus + Duration::from_millis(500);
        plugin.handle_raw_event(
            RawEvent::Flash {
                source: ImSource::WeChat,
                hwnd: 1001,
                at: t_next,
            },
            t_next,
        );
        plugin.flush_pending_flashes(t_next + Duration::from_millis(350));
        assert_eq!(plugin.badge_unreads.get(&ImSource::WeChat), Some(&1));
    }

    #[test]
    fn fusion_dedups_flash_downgrades_fullscreen_and_clears_on_focus() {
        let mut plugin = NotifyPlugin::default();
        let t0 = Instant::now();

        // 1. L2 富文本先到达 -> 产生弹窗，不挂旁侧小图标
        plugin.handle_raw_event(
            RawEvent::RichToast {
                source: ImSource::WeChat,
                sender: "张三".into(),
                body: "在吗".into(),
                at: t0,
            },
            t0,
        );
        assert!(plugin.active_alert.is_some());
        assert!(plugin.badge_unreads.is_empty());

        // 2. 随后 1 秒内的伴随 L1 闪烁应被吞并
        plugin.handle_raw_event(
            RawEvent::Flash {
                source: ImSource::WeChat,
                hwnd: 123,
                at: t0 + Duration::from_millis(500),
            },
            t0 + Duration::from_millis(500),
        );
        assert!(plugin.pending_flashes.is_empty());

        // 3. 切入全屏后，QQ 来消息应降级为旁侧小图标，不弹横幅
        plugin.handle_raw_event(
            RawEvent::ForegroundChanged {
                source: None,
                fullscreen: true,
            },
            t0 + Duration::from_secs(1),
        );
        plugin.handle_raw_event(
            RawEvent::Flash {
                source: ImSource::Qq,
                hwnd: 456,
                at: t0 + Duration::from_secs(1),
            },
            t0 + Duration::from_secs(1),
        );
        plugin.flush_pending_flashes(t0 + Duration::from_millis(1400));
        assert!(plugin.active_alert.is_none());
        assert_eq!(plugin.badge_unreads.get(&ImSource::Qq), Some(&1));

        // 4. 手动切回 QQ 窗口，旁侧小图标自动消失
        plugin.handle_raw_event(
            RawEvent::ForegroundChanged {
                source: Some(ImSource::Qq),
                fullscreen: false,
            },
            t0 + Duration::from_secs(2),
        );
        assert_eq!(plugin.badge_unreads.get(&ImSource::Qq), None);
    }

    #[test]
    fn parse_toast_texts_extracts_all_four_ims() {
        let wechat = parse_toast_texts(&[
            "微信".into(),
            "产品群".into(),
            "明天上午十点评审".into(),
        ])
        .unwrap();
        assert_eq!(wechat.0, ImSource::WeChat);
        assert_eq!(wechat.1, "产品群");
        assert_eq!(wechat.2, "明天上午十点评审");

        let qq = parse_toast_texts(&["QQ".into(), "阿明".into(), "上线了吗".into()]).unwrap();
        assert_eq!(qq.0, ImSource::Qq);

        let feishu =
            parse_toast_texts(&["飞书".into(), "研发组".into(), "构建已通过".into()]).unwrap();
        assert_eq!(feishu.0, ImSource::Feishu);
        assert_eq!(feishu.1, "研发组");

        let wecom =
            parse_toast_texts(&["企业微信".into(), "运维通知".into(), "通道已恢复".into()])
                .unwrap();
        assert_eq!(wecom.0, ImSource::WeCom);
        assert_eq!(wecom.1, "运维通知");
    }

    #[test]
    fn wechat_flash_prefers_its_own_hidden_version_in_either_order() {
        for reverse in [false, true] {
            let mut candidates = WechatWindows {
                path: Some("WEIXIN.exe".into()),
                ..Default::default()
            };
            let mut items = [("WeChat.exe", true, 1), ("Weixin.exe", false, 2)];
            if reverse {
                items.reverse();
            }
            for (path, visible, pid) in items {
                candidates.consider(HWND::default(), pid, path, visible, 500000);
            }
            assert_eq!(candidates.best.unwrap().2, 2);
        }
    }

    #[test]
    fn wechat_excludes_login_and_unrelated_tray_buttons() {
        assert!(!wechat_main_class("WeChatLoginWndForPC", WS_THICKFRAME.0));
        assert!(!wechat_main_class("Qt51514QWindowIcon", 0x86c30000));
        assert!(wechat_main_class("Qt51514QWindowIcon", 0x86c70000));
        assert!(wechat_main_class("WeChatMainWndForPC", 0));
        assert!(wechat_tray_name(" 微信"));
        assert!(!wechat_tray_name("企业微信"));
        assert!(!wechat_tray_name("微信文件传输助手"));
    }

    #[test]
    #[ignore = "需要本机运行微信并显示唯一微信托盘图标，仅探测，不执行点击"]
    fn probe_wechat_target() {
        let mut ctx = EnumContext {
            source: ImSource::WeChat,
            wechat: WechatWindows::default(),
            visible_preferred: None,
            visible_fallback: None,
            exe_path: None,
        };
        unsafe {
            EnumWindows(Some(enum_windows_proc), LPARAM(&mut ctx as *mut EnumContext as isize)).unwrap();
            assert!(ctx.wechat.best.is_some());
            assert!(ctx.exe_path.is_none());
            CoInitializeEx(None, COINIT_MULTITHREADED).ok().unwrap();
            let found = wechat_tray_action().is_some();
            CoUninitialize();
            assert!(found);
        }
    }

    #[test]
    fn wechat_preferred_class_and_activatable_style_filter() {
        assert!(ImSource::WeChat.matches_preferred_class("WeChatMainWndForPC"));
        assert!(ImSource::WeChat.matches_preferred_class("Qt51514QWindowIcon"));
        assert!(ImSource::WeChat.matches_preferred_class("Qt670QWindowIcon"));
        assert!(!ImSource::WeChat.matches_preferred_class("Qt51514WxTrayIconMessageWindowClass"));
        assert!(!ImSource::WeChat.matches_preferred_class("Base_PowerMessageWindow"));

        // 仅允许无拥有者且非工具/免激活样式的顶层主窗口
        assert!(is_activatable_app_window_style(0x0000_0100, false));
        assert!(!is_activatable_app_window_style(WS_EX_TOOLWINDOW.0, false));
        assert!(!is_activatable_app_window_style(WS_EX_NOACTIVATE.0, false));
        assert!(!is_activatable_app_window_style(0x0000_0100, true));
    }
}