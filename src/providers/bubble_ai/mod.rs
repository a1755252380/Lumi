use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use lumi_core::ai::{AiOptions, AiService};
use lumi_core::ai_usage::UsageKind;
use lumi_core::config::{AppConfig, BubbleAi, ProactivityLevel, RobotCompanionStyle};
use lumi_island::{
    BubbleIntent, BubblePoolSource, BubbleRequest, BubbleSlots, sanitize_bubble_copy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use lumi_core::persona::pool_key as bucket_key;
const POOL_TTL_SECS: u64 = 7 * 24 * 3600;
const L2_TIMEOUT_MS: i32 = 12_000;
const L3_TIMEOUT_MS: i32 = 2_500;
const REFILL_CHECK_INTERVAL_SECS: u64 = 60;
const REFILL_FAILURE_BACKOFF_SECS: u64 = 300;

fn pool_cache_path() -> PathBuf {
    AppConfig::data_dir().join("cache").join("bubble-pool.json")
}

use lumi_core::persona::{DOMAINS as CORE_L2_DOMAINS, bubble_prompt};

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
    identity: String,
    rx: Receiver<Option<String>>,
    deadline: Instant,
    fallback: BubbleRequest,
}

/// L2 本地缓存池只读消费句柄（实现 `lumi_island::BubblePoolSource`）。
pub(crate) struct L2PoolHandle {
    fingerprint: String,
    pool: Arc<Mutex<BubblePoolDisk>>,
    cache_path: PathBuf,
}

impl BubblePoolSource for L2PoolHandle {
    fn pop(&mut self, domain: &str, style: RobotCompanionStyle) -> Option<String> {
        let now = now_epoch_secs();
        let key = bucket_key(domain, style, &self.fingerprint);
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
    last_checked_identity: Option<String>,
    /// 后台校验确认无可用凭据（含 Windows 凭据管理器回退）的 identity，配置变更前不再重复起线程。
    unconfigured_identity: Arc<Mutex<Option<String>>>,
    /// 最近一次补货失败后的退避截止时间（避免网络/模型故障时每分钟重试）。
    backoff_until: Arc<Mutex<Option<Instant>>>,
    next_check: Option<Instant>,
    l3_day_key: u64,
    l3_day_count: u8,
}

impl Default for BubbleAiService {
    fn default() -> Self {
        let cache_path = pool_cache_path();
        let disk = load_pool_disk(&cache_path).unwrap_or_default();
        Self {
            pool: Arc::new(Mutex::new(disk)),
            cache_path,
            refill_in_flight: Arc::new(AtomicBool::new(false)),
            pending_l3: None,
            last_checked_identity: None,
            unconfigured_identity: Default::default(),
            backoff_until: Default::default(),
            next_check: None,
            l3_day_key: 0,
            l3_day_count: 0,
        }
    }
}

impl BubbleAiService {
    /// 配置热更新（开关、模型、人格或陪伴风格变更）后重置调度冷却，允许下一轮立即检查补货。
    pub(crate) fn invalidate_schedule(&mut self) {
        self.next_check = None;
        self.last_checked_identity = None;
        if let Ok(mut guard) = self.unconfigured_identity.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = self.backoff_until.lock() {
            *guard = None;
        }
    }

    /// 返回可供 `BubbleCopyEngine::resolve` 使用的 L2 缓存池消费句柄。
    pub(crate) fn pool_source(&self, config: &BubbleAi) -> Option<L2PoolHandle> {
        if !config.l2_enabled {
            return None;
        }
        Some(L2PoolHandle {
            fingerprint: config.pool_identity(""),
            pool: Arc::clone(&self.pool),
            cache_path: self.cache_path.clone(),
        })
    }

    /// 非阻塞初筛：确认任务路由有效且端点/模型非空。
    /// 若 API Key 未写在明文配置中，仍允许交由后台线程检查 Windows 凭据管理器回退。
    fn can_attempt_task(config: &BubbleAi, task: lumi_core::config::AiTask) -> bool {
        let Ok(selected) = config.for_task(task) else {
            return false;
        };
        !selected.resolved_base_url().trim().is_empty()
            && !selected.resolved_model().trim().is_empty()
    }

    /// 检查 L2 桶余量与冷却时间，满足条件时在后台静默批量补货（零阻塞）。
    pub(crate) fn maybe_schedule_refill(
        &mut self,
        config: &BubbleAi,
        style: RobotCompanionStyle,
        local_minute: u16,
    ) {
        if !config.l2_enabled
            || !Self::can_attempt_task(config, lumi_core::config::AiTask::Refill)
        {
            return;
        }
        let identity = config.pool_identity("");
        if self
            .unconfigured_identity
            .lock()
            .is_ok_and(|id| id.as_deref() == Some(identity.as_str()))
        {
            return;
        }
        let now_inst = Instant::now();
        if self
            .backoff_until
            .lock()
            .is_ok_and(|until| until.is_some_and(|t| now_inst < t))
        {
            return;
        }
        if self.next_check.is_some_and(|t| now_inst < t)
            && self.last_checked_identity.as_deref() == Some(identity.as_str())
            || self.refill_in_flight.swap(true, Ordering::AcqRel)
        {
            return;
        }
        self.last_checked_identity = Some(identity.clone());
        self.next_check = Some(now_inst + Duration::from_secs(REFILL_CHECK_INTERVAL_SECS));
        let pool = Arc::clone(&self.pool);
        let unconfigured = Arc::clone(&self.unconfigured_identity);
        let backoff_until = Arc::clone(&self.backoff_until);
        let cache_path = self.cache_path.clone();
        let in_flight = Arc::clone(&self.refill_in_flight);
        let config = config.clone();
        thread::spawn(move || {
            let _guard = FlagResetGuard(in_flight);
            let fingerprint = identity;
            if let Some(disk) = load_pool_disk(&cache_path)
                && let Ok(mut g) = pool.lock()
                && (disk.last_refill_epoch > g.last_refill_epoch || g.buckets.is_empty())
            {
                *g = disk;
            }
            let service = match AiService::for_task(&config, lumi_core::config::AiTask::Refill) {
                Ok(svc) => svc,
                Err(err) => {
                    if let Ok(mut guard) = unconfigured.lock() {
                        *guard = Some(fingerprint);
                    }
                    eprintln!("[bubble_ai] L2 补货跳过（渠道未就绪）：{err}");
                    return;
                }
            };
            let now = now_epoch_secs();
            let cooldown_secs = u64::from(config.refill_cooldown_hours.clamp(1, 48)) * 3600;
            let watermark = config.low_watermark.clamp(1, 10) as usize;

            let needed = {
                let Ok(mut guard) = pool.lock() else {
                    return;
                };
                select_refill_domains(&mut guard, style, &fingerprint, now, cooldown_secs, watermark)
            };

            if needed.is_empty() {
                return;
            }
            let period = period_label(local_minute);
            let style_desc = style_prompt_desc(style);
            let domain_list = needed
                .iter()
                .map(|(k, desc)| format!("- \"{k}\": {desc}"))
                .collect::<Vec<_>>()
                .join("\n");
            let base_system = "你是 Windows 桌面灵动岛小助手 Lumi（微光）的文案生成器。只输出合法 JSON 对象，不要输出任何额外解释或 Markdown。每条文案 4~18 个汉字，硬上限 22 字；口吻自然克制有陪伴感，禁用“主人”“您好”“作为AI”等模板腔；遵循人设的 Emoji 偏好，最多一个。不要在可跨时段复用的台词中提及具体时段。";
            let system_prompt = bubble_prompt(&config.personas, base_system);
            let user_prompt = format!(
                "当前性格：{style_desc}；当前时段：{period}。\n请为以下每个事件 key 生成 4 条各不相同的短气泡文案，返回 JSON 对象（key 为事件名，value 为字符串数组）：\n{domain_list}"
            );

            let options = AiOptions::new(UsageKind::L2, 640, L2_TIMEOUT_MS);
            let parsed = match service.generate_json(&system_prompt, &user_prompt, options) {
                Ok(v) => v,
                Err(err) => {
                    if let Ok(mut guard) = backoff_until.lock() {
                        *guard = Some(Instant::now() + Duration::from_secs(REFILL_FAILURE_BACKOFF_SECS));
                    }
                    eprintln!("[bubble_ai] L2 自动补货请求失败（5 分钟后重试）：{err}");
                    return;
                }
            };
            let now = now_epoch_secs();
            let expires_at = now + POOL_TTL_SECS;

            if let Ok(mut guard) = pool.lock() {
                let mut added = 0usize;
                for (domain, _) in &needed {
                    let Some(arr) = parsed.get(*domain).and_then(Value::as_array) else {
                        continue;
                    };
                    let key = bucket_key(domain, style, &fingerprint);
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
                            added += 1;
                        }
                    }
                    if bucket.len() > 24 {
                        let drain_n = bucket.len() - 24;
                        bucket.drain(..drain_n);
                    }
                }
                if added == 0 {
                    if let Ok(mut backoff) = backoff_until.lock() {
                        *backoff = Some(Instant::now() + Duration::from_secs(REFILL_FAILURE_BACKOFF_SECS));
                    }
                    eprintln!("[bubble_ai] L2 自动补货未提取到有效文案（5 分钟后重试）");
                    return;
                }
                // 仅当当前风格与人格下的全部事件域均已补齐至水位线以上时，才写入全局冷却时间戳；
                // 若分批补货后仍有空桶/低水位域，则允许 60 秒后继续补齐剩余批次。
                let remaining_low = CORE_L2_DOMAINS.iter().any(|(domain, _)| {
                    guard
                        .buckets
                        .get(&bucket_key(domain, style, &fingerprint))
                        .map_or(0, Vec::len)
                        < watermark
                });
                if !remaining_low {
                    guard.last_refill_epoch = now;
                }
                let snapshot = guard.clone();
                drop(guard);
                save_pool_disk(&cache_path, &snapshot);
            }
        });
    }

    /// 按主动打扰档位判定是否允许触发 L3 实时生成。
    pub(crate) fn is_l3_whitelisted(
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        proactivity: ProactivityLevel,
    ) -> bool {
        if proactivity.l3_daily_limit() == 0 {
            return false;
        }
        match intent {
            BubbleIntent::TimeMorning
            | BubbleIntent::TimeOffWork
            | BubbleIntent::TimeLateNight
            | BubbleIntent::LockScreenReunion => true,
            BubbleIntent::FocusStreak => {
                let min_streak = if proactivity.allow_scene_awareness() { 45 } else { 90 };
                slots.streak_min.unwrap_or(0) >= min_streak
            }
            BubbleIntent::SceneSwitch
            | BubbleIntent::MeetingEnd
            | BubbleIntent::MusicComment
            | BubbleIntent::VideoSlacking => proactivity.allow_scene_awareness(),
            BubbleIntent::IdleDaydream => proactivity.allow_daydream_bubble(),
            _ => false,
        }
    }

    /// 发起 L3 实时短句非阻塞生成；超时或失败时由 `poll_l3` 自动降级至 L2/L1。
    pub(crate) fn request_l3(
        &mut self,
        config: &BubbleAi,
        proactivity: ProactivityLevel,
        intent: &BubbleIntent,
        slots: &BubbleSlots,
        fallback: BubbleRequest,
    ) -> bool {
        let daily_limit = proactivity.l3_daily_limit();
        if daily_limit == 0
            || !config.l3_enabled
            || self.pending_l3.is_some()
            || !Self::can_attempt_task(config, lumi_core::config::AiTask::Live)
        {
            return false;
        }
        let identity_for_check = config.pool_identity("");
        if self
            .unconfigured_identity
            .lock()
            .is_ok_and(|id| id.as_deref() == Some(identity_for_check.as_str()))
        {
            return false;
        }
        let today = now_epoch_secs() / 86_400;
        if self.l3_day_key != today {
            self.l3_day_key = today;
            self.l3_day_count = 0;
        }
        if self.l3_day_count >= daily_limit {
            return false;
        }
        let Ok(config) = config.for_task(lumi_core::config::AiTask::Live) else { return false };
        let base_url = config.resolved_base_url().to_owned();
        let model = config.resolved_model().to_owned();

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
            BubbleIntent::FocusStreak => "连续专注一段时间后的专属慰问",
            BubbleIntent::SceneSwitch => "用户刚切换工作或娱乐应用时的随口调侃",
            BubbleIntent::MeetingEnd => "用户刚关闭麦克风或摄像头结束会议时的迎回关怀",
            BubbleIntent::MusicComment => "陪用户听歌或切歌时的自然随口点评",
            BubbleIntent::VideoSlacking => "工作时段发现用户在看视频时的轻松调侃",
            BubbleIntent::IdleDaydream => "桌面闲暇时发呆自言自语主动搭话",
            _ => "日常陪伴短句",
        };
        let streak_hint = slots
            .streak_min
            .filter(|&m| m >= 20)
            .map(|m| format!("，已连续活动 {m} 分钟"))
            .unwrap_or_default();
        let detail_hint = slots
            .detail
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|d| format!("，当前上下文：{d}"))
            .unwrap_or_default();
        let identity = config.personas.fingerprint("");
        thread::spawn(move || {
            let Ok(service) = AiService::from_selected(&config) else {
                return;
            };
            let base_system = "你是桌面灵动岛助手 Lumi（微光）。只输出一句 6~18 字的中文短气泡文案（硬上限 22 字），不带引号、不带解释、禁用“主人/您好/作为AI”，可酌情带 1 个基础 Emoji。";
            let system_prompt = bubble_prompt(&config.personas, base_system);
            let user_prompt = format!(
                "场景：{event_desc}；时段：{period}；性格：{style_desc}{streak_hint}{detail_hint}。请生成 1 句自然有温度的短句。"
            );
            let result = service
                .generate(
                    UsageKind::L3,
                    &system_prompt,
                    &user_prompt,
                    64,
                    L3_TIMEOUT_MS,
                )
                .ok()
                .and_then(|reply| sanitize_bubble_copy(&reply.text));
            let _ = tx.send(result);
        });

        self.pending_l3 = Some(PendingL3 {
            identity,
            rx,
            deadline: Instant::now() + Duration::from_millis(L3_TIMEOUT_MS as u64),
            fallback,
        });
        true
    }

    /// 轮询待返回的 L3 实时结果：命中则立刻发射 L3 文案，超时或失败则无缝降级发射 L2/L1 兜底请求。
    pub(crate) fn poll_l3(&mut self, config: &BubbleAi, allowed: bool) -> Option<BubbleRequest> {
        let pending = self.pending_l3.as_ref()?;
        if !allowed
            || !config.l3_enabled
            || pending.identity != config.personas.fingerprint("")
            || Instant::now() > pending.deadline + Duration::from_secs(1)
        {
            self.pending_l3 = None;
            return None;
        }
        if Instant::now() >= pending.deadline {
            return Some(self.pending_l3.take()?.fallback);
        }
        match pending.rx.try_recv() {
            Ok(Some(l3_text)) => {
                let mut req = self.pending_l3.take()?.fallback;
                if config.personas.current().is_none_or(|p| p.allows(&l3_text)) {
                    req.text = l3_text;
                }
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

    pub(crate) fn cancel_pending(&mut self) {
        self.pending_l3 = None;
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

/// 筛选当前风格与人格下需要补货的事件域（每次最多 5 个）。
/// 若当前风格与人格下尚未建立任何桶，或上次分批补货未触发冷却，则允许立即补货。
fn select_refill_domains(
    disk: &mut BubblePoolDisk,
    style: RobotCompanionStyle,
    fingerprint: &str,
    now: u64,
    cooldown_secs: u64,
    watermark: usize,
) -> Vec<(&'static str, &'static str)> {
    for entries in disk.buckets.values_mut() {
        entries.retain(|e| e.expires_at > now);
    }
    let has_style_bucket = CORE_L2_DOMAINS.iter().any(|(domain, _)| {
        disk.buckets
            .get(&bucket_key(domain, style, fingerprint))
            .is_some_and(|entries| !entries.is_empty())
    });
    if has_style_bucket
        && disk.last_refill_epoch > 0
        && now.saturating_sub(disk.last_refill_epoch) < cooldown_secs
    {
        return Vec::new();
    }
    CORE_L2_DOMAINS
        .iter()
        .copied()
        .filter(|(domain, _)| {
            disk.buckets
                .get(&bucket_key(domain, style, fingerprint))
                .map_or(0, Vec::len)
                < watermark
        })
        .take(5)
        .collect()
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

fn save_pool_disk(path: &PathBuf, disk: &BubblePoolDisk) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(disk) {
        let _ = std::fs::write(path, json);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn disabled_cloud_starts_no_bubble_work() {
        let cfg = BubbleAi { l2_enabled: false, l3_enabled: false, ..Default::default() };
        let mut svc = BubbleAiService::default();
        let slots = BubbleSlots::default();
        svc.maybe_schedule_refill(&cfg, RobotCompanionStyle::Balanced, 600);
        assert!(svc.next_check.is_none());
        assert!(!svc.refill_in_flight.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!svc.request_l3(&cfg, ProactivityLevel::Balanced, &BubbleIntent::TimeMorning, &slots, BubbleRequest::companion("本地")));
        assert!(!svc.has_pending_l3());
        assert_eq!(svc.l3_day_count, 0);
    }

    #[test]
    fn stale_or_switched_l3_never_overwrites() {
        let mut ai = BubbleAi {
            l3_enabled: true,
            ..Default::default()
        };
        let mut svc = BubbleAiService::default();
        let (tx, rx) = mpsc::channel();
        tx.send(Some("旧人格".to_owned())).unwrap();
        svc.pending_l3 = Some(PendingL3 {
            identity: ai.personas.fingerprint(""),
            deadline: Instant::now() + Duration::from_secs(1),
            rx,
            fallback: BubbleRequest::companion("本地"),
        });
        ai.personas.active = "zero".into();
        assert!(svc.poll_l3(&ai, true).is_none());
        let (tx, rx) = mpsc::channel();
        tx.send(Some("超时".to_owned())).unwrap();
        svc.pending_l3 = Some(PendingL3 {
            identity: ai.personas.fingerprint(""),
            deadline: Instant::now(),
            rx,
            fallback: BubbleRequest::companion("本地"),
        });
        assert_eq!(svc.poll_l3(&ai, true).unwrap().text, "本地");
    }

    #[test]
    fn pool_source_reads_preloaded_bucket_without_waiting_for_refill() {
        let cfg = BubbleAi { l2_enabled: true, ..Default::default() };
        let fp = cfg.pool_identity("");
        let mut disk = BubblePoolDisk::default();
        let key = bucket_key("pet_head", RobotCompanionStyle::Playful, &fp);
        disk.buckets.insert(
            key,
            vec![PoolEntry {
                text: "预加载的摸头文案".into(),
                expires_at: now_epoch_secs() + 3600,
            }],
        );
        let svc = BubbleAiService {
            pool: Arc::new(Mutex::new(disk)),
            ..Default::default()
        };
        let mut handle = svc.pool_source(&cfg).expect("L2 enabled should return handle immediately");
        assert_eq!(
            handle.pop("pet_head", RobotCompanionStyle::Playful).as_deref(),
            Some("预加载的摸头文案")
        );
    }

    #[test]
    fn select_refill_domains_handles_staged_batches_and_style_switch() {
        let fp = "test-fp";
        let now = 10_000;
        let mut disk = BubblePoolDisk {
            last_refill_epoch: now - 60,
            ..Default::default()
        };
        // 新风格还没有任何桶，即使 last_refill_epoch 在冷却期内也应允许补货
        let batch1 = select_refill_domains(&mut disk, RobotCompanionStyle::Playful, fp, now, 3600, 3);
        assert_eq!(batch1.len(), 5);

        // 模拟第一批补完前 5 个域，但因为还有 5 个空域未写 last_refill_epoch（保持 0）
        disk.last_refill_epoch = 0;
        for (domain, _) in &batch1 {
            let key = bucket_key(domain, RobotCompanionStyle::Playful, fp);
            disk.buckets.insert(
                key,
                (0..3)
                    .map(|i| PoolEntry {
                        text: format!("文案{i}"),
                        expires_at: now + 3600,
                    })
                    .collect(),
            );
        }
        let batch2 = select_refill_domains(&mut disk, RobotCompanionStyle::Playful, fp, now, 3600, 3);
        assert_eq!(batch2.len(), 5);
        assert_ne!(batch1[0].0, batch2[0].0);

        // 全部补齐并进入冷却后，不再触发补货
        disk.last_refill_epoch = now;
        let batch3 = select_refill_domains(&mut disk, RobotCompanionStyle::Playful, fp, now + 100, 3600, 3);
        assert!(batch3.is_empty());

        // 切换到另一个尚未建桶的陪伴风格，应立即允许补货
        let other_style = select_refill_domains(&mut disk, RobotCompanionStyle::Balanced, fp, now + 100, 3600, 3);
        assert_eq!(other_style.len(), 5);
    }
}
