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

use lumi_core::ai::{Message, post_messages};
use lumi_core::ai_usage::{UsageKind, global as usage_ledger};
use lumi_core::chat_context::estimate_cost;
use lumi_core::config::{BubbleAi, RobotCompanionStyle};
use lumi_island::{
    BubbleIntent, BubblePoolSource, BubbleRequest, BubbleSlots, sanitize_bubble_copy,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
const POOL_CACHE_PATH: &str = "config/cache/bubble-pool.json";
use lumi_core::persona::pool_key as bucket_key;
const POOL_TTL_SECS: u64 = 7 * 24 * 3600;
const L2_TIMEOUT_MS: i32 = 12_000;
const L3_TIMEOUT_MS: i32 = 1_200;
const L3_MAX_PER_DAY: u8 = 2;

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
    context: Arc<Mutex<Option<(String, String)>>>,
    next_check: Option<Instant>,
    l3_day_key: u64,
    l3_day_count: u8,
}

impl Default for BubbleAiService {
    fn default() -> Self {
        let cache_path = PathBuf::from(POOL_CACHE_PATH);
        let disk = BubblePoolDisk::default();
        Self {
            pool: Arc::new(Mutex::new(disk)),
            cache_path,
            refill_in_flight: Arc::new(AtomicBool::new(false)),
            pending_l3: None,
            context: Default::default(),
            next_check: None,
            l3_day_key: 0,
            l3_day_count: 0,
        }
    }
}

impl BubbleAiService {
    /// 返回可供 `BubbleCopyEngine::resolve` 使用的 L2 缓存池消费句柄。
    pub(crate) fn pool_source(&self, config: &BubbleAi) -> Option<L2PoolHandle> {
        if !config.l2_enabled {
            return None;
        }
        let identity = config.pool_identity("");
        let cached = self.context.lock().ok()?;
        let (id, fingerprint) = cached.as_ref()?;
        if *id != identity {
            return None;
        }
        Some(L2PoolHandle {
            fingerprint: fingerprint.clone(),
            pool: Arc::clone(&self.pool),
            cache_path: self.cache_path.clone(),
        })
    }

    /// 检查 L2 桶余量与冷却时间，满足条件时在后台静默批量补货（零阻塞）。
    pub(crate) fn maybe_schedule_refill(
        &mut self,
        config: &BubbleAi,
        style: RobotCompanionStyle,
        local_minute: u16,
    ) {
        if !config.l2_enabled {
            return;
        }
        if self.next_check.is_some_and(|t| Instant::now() < t)
            && self.context.lock().is_ok_and(|ctx| {
                ctx.as_ref().is_some_and(|(id, _)| {
                    id == &config.pool_identity("")
                })
            })
            || self.refill_in_flight.swap(true, Ordering::AcqRel)
        {
            return;
        }
        self.next_check = Some(Instant::now() + Duration::from_secs(60));
        let pool = Arc::clone(&self.pool);
        let context = Arc::clone(&self.context);
        let cache_path = self.cache_path.clone();
        let in_flight = Arc::clone(&self.refill_in_flight);
        let config = config.clone();
        thread::spawn(move || {
            let _guard = FlagResetGuard(in_flight);
            let fingerprint = config.pool_identity("");
            if let Ok(mut ctx) = context.lock() {
                *ctx = Some((
                    config.pool_identity(""),
                    fingerprint.clone(),
                ));
            }
            if let Some(disk) = load_pool_disk(&cache_path)
                && let Ok(mut g) = pool.lock()
                && disk.last_refill_epoch > g.last_refill_epoch
            {
                *g = disk;
            }
            let Ok(config) = config.for_task(lumi_core::config::AiTask::Refill) else { return };
            let base_url = config.resolved_base_url().to_owned();
            let model = config.resolved_model().to_owned();
            let Some(api_key) = config.resolved_api_key() else {
                return;
            };
            let now = now_epoch_secs();
            let cooldown_secs = u64::from(config.refill_cooldown_hours.clamp(1, 48)) * 3600;
            let watermark = config.low_watermark.clamp(1, 10) as usize;

            let needed: Vec<(&'static str, &'static str)> = {
                let Ok(mut guard) = pool.lock() else {
                    return;
                };
                if guard.buckets.keys().any(|k| k.contains(&fingerprint))
                    && guard.last_refill_epoch > 0
                    && now.saturating_sub(guard.last_refill_epoch) < cooldown_secs
                {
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
                            .get(&bucket_key(domain, style, &fingerprint))
                            .map_or(0, Vec::len)
                            < watermark
                    })
                    .take(5)
                    .collect()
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

            let est_in = estimate_cost(&system_prompt) + estimate_cost(&user_prompt);
            let Ok(reservation) = usage_ledger().reserve(UsageKind::L2, est_in, 640) else {
                return;
            };
            let Ok(reply) = post_messages(
                &base_url,
                &api_key,
                &model,
                &[
                    Message::System(&system_prompt),
                    Message::User(&user_prompt),
                ],
                640,
                L2_TIMEOUT_MS,
            ) else {
                return;
            };
            reservation.commit(reply.input, reply.output);
            let content = reply.text;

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
            BubbleIntent::FocusStreak => "连续专注超过 90 分钟后的专属慰问",
            _ => "日常陪伴短句",
        };
        let streak_hint = slots
            .streak_min
            .filter(|&m| m >= 30)
            .map(|m| format!("，已连续专注 {m} 分钟"))
            .unwrap_or_default();
        let identity = config.personas.fingerprint("");
        thread::spawn(move || {
            let Some(api_key) = config.resolved_api_key() else {
                return;
            };
            let base_system = "你是桌面灵动岛助手 Lumi（微光）。只输出一句 6~18 字的中文短气泡文案（硬上限 22 字），不带引号、不带解释、禁用“主人/您好/作为AI”，可酌情带 1 个基础 Emoji。";
            let system_prompt = bubble_prompt(&config.personas, base_system);
            let user_prompt = format!(
                "场景：{event_desc}；时段：{period}；性格：{style_desc}{streak_hint}。请生成 1 句自然有温度的短句。"
            );
            let est_in = estimate_cost(&system_prompt) + estimate_cost(&user_prompt);
            let Ok(reservation) = usage_ledger().reserve(UsageKind::L3, est_in, 64) else {
                let _ = tx.send(None);
                return;
            };
            let result = post_messages(
                &base_url,
                &api_key,
                &model,
                &[
                    Message::System(&system_prompt),
                    Message::User(&user_prompt),
                ],
                64,
                L3_TIMEOUT_MS,
            )
            .ok()
            .and_then(|reply| {
                reservation.commit(reply.input, reply.output);
                sanitize_bubble_copy(&reply.text)
            });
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
    if end < start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end])
        .ok()
        .filter(Value::is_object)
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
        assert!(!svc.request_l3(&cfg, &BubbleIntent::TimeMorning, &slots, BubbleRequest::companion("本地")));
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
}
