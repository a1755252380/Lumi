use std::{
    collections::HashMap,
    ffi::c_void,
    path::PathBuf,
    ptr::null_mut,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use lumi_core::config::{BubbleAi, RobotCompanionStyle};
use lumi_island::{BubbleIntent, BubblePoolSource, BubbleRequest, BubbleSlots, sanitize_bubble_copy};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use windows::{
    Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts,
    },
    core::{HSTRING, PCWSTR, w},
};

const POOL_CACHE_PATH: &str = "config/cache/bubble-pool.json";
const DEFAULT_SKILL_MD_PATH: &str = "config/bubble_ai_skill.md";
const MAX_SKILL_MD_CHARS: usize = 4000;
const POOL_TTL_SECS: u64 = 7 * 24 * 3600;
const L2_TIMEOUT_MS: i32 = 12_000;
const L3_TIMEOUT_MS: i32 = 1_200;
const L3_MAX_PER_DAY: u8 = 2;
const MAX_HTTP_BODY: usize = 256 * 1024;

const CORE_L2_DOMAINS: &[(&str, &str)] = &[
    ("time_rituals", "日常问候/饭点/下班/深夜提醒"),
    ("focus_streak", "连续专注提醒喝水或远眺"),
    ("fullscreen_return", "刚退出全屏游戏或视频回来"),
    ("petting", "被摸头或轻戳互动"),
    ("clipboard", "复制文本或高频复制"),
    ("high_load", "电脑 CPU 负载高或降温恢复"),
    ("notify", "收到新通知或消息刷屏"),
];

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PoolEntry {
    text: String,
    expires_at: u64,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct BubblePoolDisk {
    #[serde(default = "default_pool_version")]
    version: u32,
    #[serde(default)]
    last_refill_epoch: u64,
    #[serde(default)]
    buckets: HashMap<String, Vec<PoolEntry>>,
}

fn default_pool_version() -> u32 {
    1
}

struct PendingL3 {
    rx: Receiver<Option<String>>,
    deadline: Instant,
    fallback: BubbleRequest,
}

/// L2 本地缓存池只读消费句柄（实现 `lumi_island::BubblePoolSource`）。
pub(crate) struct L2PoolHandle {
    pool: Arc<Mutex<BubblePoolDisk>>,
    cache_path: PathBuf,
}

impl BubblePoolSource for L2PoolHandle {
    fn pop(&mut self, domain: &str, style: RobotCompanionStyle) -> Option<String> {
        let now = now_epoch_secs();
        let key = bucket_key(domain, style);
        let mut guard = self.pool.lock().ok()?;
        let entries = guard.buckets.get_mut(&key)?;
        entries.retain(|e| e.expires_at > now);
        let popped = if entries.is_empty() {
            None
        } else {
            Some(entries.remove(0).text)
        };
        if popped.is_some() {
            let snapshot = guard.clone();
            let path = self.cache_path.clone();
            drop(guard);
            thread::spawn(move || {
                save_pool_disk(&path, &snapshot);
            });
        }
        popped
    }
}

/// L2 后台异步“进货”池 + L3 稀有高价值节点实时生成服务。
/// 所有网络请求均在独立后台线程通过 Windows 原生 WinHTTP 执行，严禁阻塞 UI 线程。
pub(crate) struct BubbleAiService {
    pool: Arc<Mutex<BubblePoolDisk>>,
    cache_path: PathBuf,
    refill_in_flight: Arc<AtomicBool>,
    pending_l3: Option<PendingL3>,
    l3_day_key: u64,
    l3_day_count: u8,
}

impl Default for BubbleAiService {
    fn default() -> Self {
        let cache_path = PathBuf::from(POOL_CACHE_PATH);
        let disk = load_pool_disk(&cache_path).unwrap_or_default();
        Self {
            pool: Arc::new(Mutex::new(disk)),
            cache_path,
            refill_in_flight: Arc::new(AtomicBool::new(false)),
            pending_l3: None,
            l3_day_key: 0,
            l3_day_count: 0,
        }
    }
}

impl BubbleAiService {
    /// 返回可供 `BubbleCopyEngine::resolve` 使用的 L2 缓存池消费句柄。
    pub(crate) fn pool_source(&self, config: &BubbleAi) -> Option<L2PoolHandle> {
        config.l2_enabled.then(|| L2PoolHandle {
            pool: Arc::clone(&self.pool),
            cache_path: self.cache_path.clone(),
        })
    }

    /// 检查 L2 桶余量与冷却时间，满足条件时在后台静默批量补货（零阻塞）。
    pub(crate) fn maybe_schedule_refill(
        &self,
        config: &BubbleAi,
        style: RobotCompanionStyle,
        local_minute: u16,
    ) {
        if !config.l2_enabled {
            return;
        }
        let base_url = config.resolved_base_url().to_owned();
        let model = config.resolved_model().to_owned();
        let Some(api_key) = config.resolved_api_key() else {
            return;
        };
        if base_url.is_empty() || model.is_empty() {
            return;
        }
        if self.refill_in_flight.load(Ordering::Acquire) {
            return;
        }

        let now = now_epoch_secs();
        let cooldown_secs = u64::from(config.refill_cooldown_hours.clamp(1, 48)) * 3600;
        let watermark = config.low_watermark.clamp(1, 10) as usize;

        let needed: Vec<(&'static str, &'static str)> = {
            let Ok(mut guard) = self.pool.lock() else {
                return;
            };
            if guard.last_refill_epoch > 0 && now.saturating_sub(guard.last_refill_epoch) < cooldown_secs {
                return;
            }
            for entries in guard.buckets.values_mut() {
                entries.retain(|e| e.expires_at > now);
            }
            CORE_L2_DOMAINS
                .iter()
                .copied()
                .filter(|(domain, _)| {
                    guard
                        .buckets
                        .get(&bucket_key(domain, style))
                        .map_or(0, Vec::len)
                        < watermark
                })
                .take(5)
                .collect()
        };

        if needed.is_empty() {
            return;
        }
        if self
            .refill_in_flight
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }

        let pool = Arc::clone(&self.pool);
        let in_flight = Arc::clone(&self.refill_in_flight);
        let cache_path = self.cache_path.clone();
        let period = period_label(local_minute);
        let custom_skill = load_custom_skill_md(config);

        thread::spawn(move || {
            let _guard = FlagResetGuard(in_flight);
            let style_desc = style_prompt_desc(style);
            let domain_list = needed
                .iter()
                .map(|(k, desc)| format!("- \"{k}\": {desc}"))
                .collect::<Vec<_>>()
                .join("\n");
            let base_system = "你是 Windows 桌面灵动岛小助手 Lumi（微光）的文案生成器。只输出合法 JSON 对象，不要输出任何额外解释或 Markdown。每条文案 4~18 个汉字，硬上限 22 字；口吻自然克制有陪伴感，禁用“主人”“您好”“作为AI”等模板腔；约 25% 的句子可点缀 1 个常见基础 Emoji，其余保持纯文字。";
            let system_prompt = match custom_skill {
                Some(skill) => format!(
                    "{base_system}\n\n以下为用户导入的定制 Skill 规范（在不违反 JSON 格式与 22 字上限的前提下优先遵循）：\n{skill}"
                ),
                None => base_system.to_owned(),
            };
            let user_prompt = format!(
                "当前性格：{style_desc}；当前时段：{period}。\n请为以下每个事件 key 生成 4 条各不相同的短气泡文案，返回 JSON 对象（key 为事件名，value 为字符串数组）：\n{domain_list}"
            );

            let Ok(content) = post_chat_completions(
                &base_url,
                &api_key,
                &model,
                &system_prompt,
                &user_prompt,
                640,
                L2_TIMEOUT_MS,
            ) else {
                return;
            };

            let Some(parsed) = parse_json_object(&content) else {
                return;
            };
            let now = now_epoch_secs();
            let expires_at = now + POOL_TTL_SECS;

            if let Ok(mut guard) = pool.lock() {
                guard.last_refill_epoch = now;
                for (domain, _) in &needed {
                    let Some(arr) = parsed.get(*domain).and_then(Value::as_array) else {
                        continue;
                    };
                    let key = bucket_key(domain, style);
                    let bucket = guard.buckets.entry(key).or_default();
                    bucket.retain(|e| e.expires_at > now);
                    for item in arr {
                        if let Some(raw) = item.as_str()
                            && let Some(clean) = sanitize_bubble_copy(raw)
                            && !bucket.iter().any(|e| e.text == clean)
                        {
                            bucket.push(PoolEntry {
                                text: clean,
                                expires_at,
                            });
                        }
                    }
                    if bucket.len() > 24 {
                        let drain_n = bucket.len() - 24;
                        bucket.drain(..drain_n);
                    }
                }
                let snapshot = guard.clone();
                drop(guard);
                save_pool_disk(&cache_path, &snapshot);
            }
        });
    }

    /// 严格 L3 高价值稀有节点白名单（仅每日首次问候、下班/深夜关怀、超长专注 >=90 分钟、锁屏久别重逢）。
    pub(crate) fn is_l3_whitelisted(intent: &BubbleIntent, slots: &BubbleSlots) -> bool {
        match intent {
            BubbleIntent::TimeMorning
            | BubbleIntent::TimeOffWork
            | BubbleIntent::TimeLateNight
            | BubbleIntent::LockScreenReunion => true,
            BubbleIntent::FocusStreak => slots.streak_min.unwrap_or(0) >= 90,
            _ => false,
        }
    }

    /// 发起 L3 稀有节点非阻塞实时生成；严格 1200ms 硬超时，超时或失败时由 `poll_l3` 自动降级至 L2/L1。
    pub(crate) fn request_l3(
        &mut self,
        config: &BubbleAi,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        fallback: BubbleRequest,
    ) -> bool {
        if !config.l3_enabled || self.pending_l3.is_some() {
            return false;
        }
        let today = now_epoch_secs() / 86_400;
        if self.l3_day_key != today {
            self.l3_day_key = today;
            self.l3_day_count = 0;
        }
        if self.l3_day_count >= L3_MAX_PER_DAY {
            return false;
        }
        let base_url = config.resolved_base_url().to_owned();
        let model = config.resolved_model().to_owned();
        let Some(api_key) = config.resolved_api_key() else {
            return false;
        };
        if base_url.is_empty() || model.is_empty() {
            return false;
        }

        self.l3_day_count += 1;
        let (tx, rx) = mpsc::channel();
        let style_desc = style_prompt_desc(slots.style);
        let period = slots.period_label();
        let event_desc = match intent {
            BubbleIntent::TimeMorning => "每日首次见面早安问候",
            BubbleIntent::TimeOffWork => "结束一天工作的下班问候",
            BubbleIntent::TimeLateNight => "深夜仍在电脑前的温柔劝睡",
            BubbleIntent::LockScreenReunion => "离开电脑锁屏很久后的重逢问候",
            BubbleIntent::FocusStreak => "连续专注超过 90 分钟后的专属慰问",
            _ => "日常陪伴短句",
        };
        let streak_hint = slots
            .streak_min
            .filter(|&m| m >= 30)
            .map(|m| format!("，已连续专注 {m} 分钟"))
            .unwrap_or_default();
        let custom_skill = load_custom_skill_md(config);

        thread::spawn(move || {
            let base_system = "你是桌面灵动岛助手 Lumi（微光）。只输出一句 6~18 字的中文短气泡文案（硬上限 22 字），不带引号、不带解释、禁用“主人/您好/作为AI”，可酌情带 1 个基础 Emoji。";
            let system_prompt = match custom_skill {
                Some(skill) => format!(
                    "{base_system}\n\n以下为用户导入的定制 Skill 规范（在不违反单句输出与 22 字上限的前提下优先遵循）：\n{skill}"
                ),
                None => base_system.to_owned(),
            };
            let user_prompt = format!(
                "场景：{event_desc}；时段：{period}；性格：{style_desc}{streak_hint}。请生成 1 句自然有温度的短句。"
            );
            let result = post_chat_completions(
                &base_url,
                &api_key,
                &model,
                &system_prompt,
                &user_prompt,
                64,
                L3_TIMEOUT_MS,
            )
            .ok()
            .and_then(|raw| sanitize_bubble_copy(&raw));
            let _ = tx.send(result);
        });

        self.pending_l3 = Some(PendingL3 {
            rx,
            deadline: Instant::now() + Duration::from_millis(L3_TIMEOUT_MS as u64),
            fallback,
        });
        true
    }

    /// 轮询待返回的 L3 实时结果：命中则立刻发射 L3 文案，超时或失败则无缝降级发射 L2/L1 兜底请求。
    pub(crate) fn poll_l3(&mut self) -> Option<BubbleRequest> {
        let pending = self.pending_l3.as_ref()?;
        match pending.rx.try_recv() {
            Ok(Some(l3_text)) => {
                let mut req = self.pending_l3.take()?.fallback;
                req.text = l3_text;
                Some(req)
            }
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                Some(self.pending_l3.take()?.fallback)
            }
            Err(mpsc::TryRecvError::Empty) => {
                if Instant::now() >= pending.deadline {
                    Some(self.pending_l3.take()?.fallback)
                } else {
                    None
                }
            }
        }
    }

    pub(crate) fn has_pending_l3(&self) -> bool {
        self.pending_l3.is_some()
    }
}

struct FlagResetGuard(Arc<AtomicBool>);
impl Drop for FlagResetGuard {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

fn bucket_key(domain: &str, style: RobotCompanionStyle) -> String {
    let st = match style {
        RobotCompanionStyle::Quiet => "quiet",
        RobotCompanionStyle::Balanced => "balanced",
        RobotCompanionStyle::Playful => "playful",
    };
    format!("{domain}:{st}")
}

fn style_prompt_desc(style: RobotCompanionStyle) -> &'static str {
    match style {
        RobotCompanionStyle::Quiet => "安静极简、克制少言",
        RobotCompanionStyle::Balanced => "温和有分寸的日常陪伴",
        RobotCompanionStyle::Playful => "活泼俏皮、略带轻松吐槽",
    }
}

fn period_label(local_minute: u16) -> &'static str {
    match local_minute / 60 {
        5..=8 => "清晨",
        9..=11 => "上午",
        12..=13 => "中午",
        14..=17 => "下午",
        18..=21 => "傍晚",
        22..=23 => "深夜",
        _ => "凌晨",
    }
}

fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn load_pool_disk(path: &PathBuf) -> Option<BubblePoolDisk> {
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

/// 加载用户自定义的 Skill Markdown 文件（优先配置路径，其次 `config/bubble_ai_skill.md`），
/// 自动去除 BOM 并限制最大 4000 字符，防止误传超大文件消耗过多 token。
fn load_custom_skill_md(config: &BubbleAi) -> Option<String> {
    let candidate = {
        let custom = config.skill_md_path.trim();
        if !custom.is_empty() {
            PathBuf::from(custom)
        } else {
            PathBuf::from(DEFAULT_SKILL_MD_PATH)
        }
    };
    let raw = std::fs::read_to_string(candidate).ok()?;
    let trimmed = raw.trim_start_matches('\u{feff}').trim();
    if trimmed.is_empty() {
        return None;
    }
    let truncated: String = trimmed.chars().take(MAX_SKILL_MD_CHARS).collect();
    Some(truncated)
}

fn save_pool_disk(path: &PathBuf, disk: &BubblePoolDisk) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(disk) {
        let _ = std::fs::write(path, json);
    }
}

fn parse_json_object(raw: &str) -> Option<Value> {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed)
        && v.is_object()
    {
        return Some(v);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    serde_json::from_str::<Value>(&trimmed[start..=end])
        .ok()
        .filter(Value::is_object)
}

fn parse_endpoint(base_url: &str) -> Result<(bool, String, u16, String), String> {
    let trimmed = base_url.trim().trim_end_matches('/');
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("Base URL 必须以 https:// 或 http:// 开头".into());
    };
    let (host_port, base_path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, ""),
    };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => {
            (h.to_owned(), p.parse::<u16>().unwrap_or(if https { 443 } else { 80 }))
        }
        _ => (host_port.to_owned(), if https { 443 } else { 80 }),
    };
    if host.is_empty() {
        return Err("Base URL 缺少主机名".into());
    }
    let path = if base_path.ends_with("/chat/completions") {
        base_path.to_owned()
    } else {
        format!("{base_path}/chat/completions")
    };
    Ok((https, host, port, path))
}

struct WinHttpGuard(*mut c_void);
impl Drop for WinHttpGuard {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

/// 通过 Windows 原生 WinHTTP 调用标准 OpenAI 兼容 `/chat/completions` 接口。
fn post_chat_completions(
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
    timeout_ms: i32,
) -> Result<String, String> {
    let (https, host, port, path) = parse_endpoint(base_url)?;
    let payload = json!({
        "model": model,
        "temperature": 0.85,
        "max_tokens": max_tokens,
        "messages": [
            { "role": "system", "content": system_prompt },
            { "role": "user", "content": user_prompt }
        ]
    });
    let body_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let headers = HSTRING::from(format!(
        "Content-Type: application/json\r\nAuthorization: Bearer {api_key}\r\n"
    ));

    unsafe {
        let session = WinHttpOpen(
            w!("Lumi-BubbleAI/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("WinHttpOpen failed".into());
        }
        let _session_guard = WinHttpGuard(session);
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        let host_h = HSTRING::from(host);
        let connect = WinHttpConnect(session, &host_h, port, 0);
        if connect.is_null() {
            return Err("WinHttpConnect failed".into());
        }
        let _connect_guard = WinHttpGuard(connect);

        let path_h = HSTRING::from(path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let request = WinHttpOpenRequest(
            connect,
            w!("POST"),
            &path_h,
            PCWSTR::null(),
            PCWSTR::null(),
            null_mut(),
            flags,
        );
        if request.is_null() {
            return Err("WinHttpOpenRequest failed".into());
        }
        let _req_guard = WinHttpGuard(request);

        WinHttpSendRequest(
            request,
            Some(headers.as_wide()),
            Some(body_bytes.as_ptr().cast()),
            body_bytes.len() as u32,
            body_bytes.len() as u32,
            0,
        )
        .map_err(|e| format!("WinHttpSendRequest failed: {e}"))?;

        WinHttpReceiveResponse(request, null_mut())
            .map_err(|e| format!("WinHttpReceiveResponse failed: {e}"))?;

        let mut status: u32 = 0;
        let mut status_len = size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut status_len,
            null_mut(),
        )
        .map_err(|e| format!("WinHttpQueryHeaders failed: {e}"))?;

        let mut response_bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            WinHttpReadData(
                request,
                chunk.as_mut_ptr().cast(),
                chunk.len() as u32,
                &mut read,
            )
            .map_err(|e| format!("WinHttpReadData failed: {e}"))?;
            if read == 0 {
                break;
            }
            if response_bytes.len() + read as usize > MAX_HTTP_BODY {
                break;
            }
            response_bytes.extend_from_slice(&chunk[..read as usize]);
        }

        if status != 200 {
            return Err(format!("HTTP {status}"));
        }
        let json: Value = serde_json::from_slice(&response_bytes).map_err(|e| e.to_string())?;
        json.get("choices")
            .and_then(Value::as_array)
            .and_then(|arr| arr.first())
            .and_then(|c| c.get("message"))
            .and_then(|m| m.get("content"))
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| "响应缺少 choices[0].message.content".into())
    }
}
