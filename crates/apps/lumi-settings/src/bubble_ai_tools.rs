use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use chrono::Timelike;
use lumi_core::ai::{Message, post_chat_completions, post_messages, winhttp_request};
use lumi_core::config::{BUBBLE_AI_PRESETS, BubbleAi, RobotCompanionStyle};
use lumi_island::sanitize_bubble_copy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
const POOL_CACHE_PATH: &str = "config/cache/bubble-pool.json";
use lumi_core::persona::pool_key as bucket_key;
const POOL_TTL_SECS: u64 = 7 * 24 * 3600;
const TEST_TIMEOUT_MS: i32 = 10_000;
const REFILL_TIMEOUT_MS: i32 = 15_000;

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

pub enum ModelSelection {
    Value(String),
    Custom,
}

/// 生成渠道网格展示数据（标注当前选中状态及各渠道是否已独立配置 API Key）。
pub fn provider_rows(config: &BubbleAi) -> Vec<crate::BubbleProviderItem> {
    let active_id = config.preset().id;
    BUBBLE_AI_PRESETS
        .iter()
        .map(|preset| crate::BubbleProviderItem {
            id: preset.id.into(),
            // 将计费条件独立成行，窄窗中避免末尾仅剩一两个字。
            label: preset.label.replacen('（', "\n（", 1).into(),
            selected: preset.id == active_id,
            configured: config.has_configured_key(preset.id),
        })
        .collect()
}

/// 合并当前渠道的预设推荐模型与 `/models` 在线拉取缓存（去重、保序）。
fn merged_provider_models(config: &BubbleAi) -> Vec<String> {
    let preset = config.preset();
    let profile = config.active_profile();
    let mut list = Vec::with_capacity(preset.models.len() + profile.cached_models.len());
    for &m in preset.models {
        if !list.iter().any(|x: &String| x.eq_ignore_ascii_case(m)) {
            list.push(m.to_owned());
        }
    }
    for m in &profile.cached_models {
        let trimmed = m.trim();
        if !trimmed.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(trimmed)) {
            list.push(trimmed.to_owned());
        }
    }
    list
}

/// 生成当前渠道的模型下拉框选项、当前选中索引，以及是否需要展开自定义模型输入框。
pub fn model_dropdown_items(config: &BubbleAi) -> (Vec<String>, i32, bool) {
    let preset = config.preset();
    let profile = config.active_profile();
    let merged = merged_provider_models(config);
    let mut items = Vec::with_capacity(merged.len() + 2);
    if preset.default_model.is_empty() {
        items.push("自动推荐（需手动输入）".to_owned());
    } else {
        items.push(format!("自动推荐（{}）", preset.default_model));
    }
    items.extend(merged.iter().cloned());
    items.push("自定义模型…".to_owned());
    let custom_idx = (items.len() - 1) as i32;

    let current = profile.model.trim();
    if current.is_empty() {
        return (items, 0, preset.default_model.is_empty());
    }
    if let Some(pos) = merged.iter().position(|m| m.eq_ignore_ascii_case(current)) {
        return (items, (pos + 1) as i32, false);
    }
    (items, custom_idx, true)
}

/// 将模型下拉框的选中索引映射为要写入当前渠道 profile 的模型值或进入自定义输入模式。
pub fn model_selection_for_index(config: &BubbleAi, index: usize) -> ModelSelection {
    if index == 0 {
        return ModelSelection::Value(String::new());
    }
    let merged = merged_provider_models(config);
    if let Some(model) = merged.get(index - 1) {
        ModelSelection::Value(model.clone())
    } else {
        ModelSelection::Custom
    }
}

/// 调用当前渠道的 OpenAI 兼容 `GET /models` 接口拉取可用模型列表（应在后台线程调用）。
pub fn fetch_models(config: &BubbleAi) -> Result<Vec<String>, String> {
    let base_url = config.resolved_base_url().trim().to_owned();
    if base_url.is_empty() {
        return Err("请先填写该渠道的自定义 Base URL".into());
    }
    let api_key = config.resolved_api_key().ok_or_else(|| {
        "请先填写该渠道的 API Key（或配置 Windows 凭据 bubble_ai_api_key）".to_owned()
    })?;
    let body_text = winhttp_request(&base_url, "/models", &api_key, None, TEST_TIMEOUT_MS)?;
    let parsed: Value =
        serde_json::from_str(&body_text).map_err(|e| format!("解析模型列表 JSON 失败：{e}"))?;
    let mut models: Vec<String> = parsed
        .get("data")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("id").and_then(Value::as_str))
                .map(|id| id.trim().trim_start_matches("models/").to_owned())
                .filter(|id| !id.is_empty())
                .collect()
        })
        .unwrap_or_default();
    models.sort();
    models.dedup();
    models.truncate(80);
    if models.is_empty() {
        return Err("接口已返回，但未解析到可用模型（可点击「官方列表 ↗」查看）".into());
    }
    Ok(models)
}

/// 只读取当前人格 匹配的未过期文案，供设置中心抽屉快速查看与预览。
pub fn load_pool_rows(ai: &BubbleAi, style: RobotCompanionStyle) -> Vec<crate::BubblePoolRow> {
    let suffix = bucket_key(
        "",
        style,
        &ai.pool_identity(""),
    );
    let path = PathBuf::from(POOL_CACHE_PATH);
    let Some(disk) = load_pool_disk(&path) else {
        return Vec::new();
    };
    let now = now_epoch_secs();
    let mut keys: Vec<&String> = disk.buckets.keys().collect();
    keys.sort();
    let mut rows = Vec::new();
    for key in keys {
        if !key.ends_with(&suffix) {
            continue;
        }
        let Some(entries) = disk.buckets.get(key) else {
            continue;
        };
        let (domain_raw, style_raw) = key.split_once(':').unwrap_or((key.as_str(), ""));
        let domain = domain_label(domain_raw);
        let style = style_label(style_raw.rsplit(':').next().unwrap_or_default());
        for entry in entries {
            if entry.expires_at <= now {
                continue;
            }
            let left_secs = entry.expires_at.saturating_sub(now);
            let remaining = if left_secs >= 86400 {
                format!("剩 {} 天", left_secs / 86400)
            } else if left_secs >= 3600 {
                format!("剩 {} 小时", left_secs / 3600)
            } else {
                format!("剩 {} 分钟", (left_secs / 60).max(1))
            };
            rows.push(crate::BubblePoolRow {
                domain: domain.into(),
                style: style.into(),
                text: entry.text.as_str().into(),
                remaining: remaining.into(),
            });
        }
    }
    rows
}

fn domain_label(key: &str) -> &'static str {
    if let Some((_, label)) = CORE_L2_DOMAINS.iter().find(|(id, _)| *id == key) {
        return label;
    }
    match key {
        "time_rituals" => "日常问候",
        "focus_streak" => "专注提醒",
        "fullscreen_return" => "退出全屏",
        "petting" => "摸头互动",
        "clipboard" => "剪贴板",
        "high_load" => "系统负载",
        "notify" => "消息通知",
        _ => "其他事件",
    }
}

fn style_label(key: &str) -> &'static str {
    match key {
        "quiet" => "安静",
        "balanced" => "温和",
        "playful" => "活泼",
        _ => "通用",
    }
}

/// 返回本地 L2 缓存池当前未过期条数摘要，供设置页展示。
pub fn pool_summary(count: usize) -> String {
    format!("当前人格可用文案 {count} 条")
}

/// 测试当前配置的模型渠道是否连通顺畅（应在后台线程调用）。
pub fn test_connection(config: &BubbleAi) -> Result<String, String> {
    let (base_url, model, api_key) = validate_credentials(config)?;
    let started = Instant::now();
    let reply = post_chat_completions(
        &base_url,
        &api_key,
        &model,
        "你是连通性测试助手，只回复“OK”两个字母，不要解释。",
        "ping",
        16,
        TEST_TIMEOUT_MS,
    )?;
    let ms = started.elapsed().as_millis();
    let preview: String = reply.trim().replace('\n', " ").chars().take(24).collect();
    Ok(format!("渠道通畅 · {model} · {ms} ms（回复：{preview}）"))
}

/// 手动触发一次真实的 L2 批量补货并写入本地缓存池（应在后台线程调用）。
pub fn manual_refill(config: &BubbleAi, style: RobotCompanionStyle) -> Result<String, String> {
    let selected = config.for_task(lumi_core::config::AiTask::Refill)?;
    let (base_url, model, api_key) = validate_credentials(&selected)?;
    let style_desc = style_prompt_desc(style);
    let now_local = chrono::Local::now();
    let period = period_label((now_local.hour() * 60 + now_local.minute()) as u16);
    let domain_list = CORE_L2_DOMAINS
        .iter()
        .map(|(k, desc)| format!("- \"{k}\": {desc}"))
        .collect::<Vec<_>>()
        .join("\n");
    let base_system = "你是 Windows 桌面灵动岛小助手 Lumi（微光）的文案生成器。只输出合法 JSON 对象，不要输出任何额外解释或 Markdown。每条文案 4~18 个汉字，硬上限 22 字；口吻自然克制有陪伴感，禁用“主人”“您好”“作为AI”等模板腔；遵循人设的 Emoji 偏好，最多一个。不要在可跨时段复用的台词中提及具体时段。";
    let system_prompt = bubble_prompt(&config.personas, base_system);
    let fingerprint = config.pool_identity("");
    let user_prompt = format!(
        "当前性格：{style_desc}；当前时段：{period}。\n请为以下每个事件 key 生成 3 条各不相同的短气泡文案，返回 JSON 对象（key 为事件名，value 为字符串数组）：\n{domain_list}"
    );

    let est_in = lumi_core::chat_context::estimate_cost(&system_prompt)
        + lumi_core::chat_context::estimate_cost(&user_prompt);
    let reservation =
        lumi_core::ai_usage::global().reserve(lumi_core::ai_usage::UsageKind::L2, est_in, 1400)?;
    let reply = post_messages(
        &base_url,
        &api_key,
        &model,
        &[
            Message::System(&system_prompt),
            Message::User(&user_prompt),
        ],
        1400,
        REFILL_TIMEOUT_MS,
    )?;
    reservation.commit(reply.input, reply.output);
    let content = reply.text;

    let parsed = parse_json_object(&content)
        .ok_or_else(|| "模型返回内容不是合法 JSON 对象，无法解析补货文案".to_owned())?;

    let path = PathBuf::from(POOL_CACHE_PATH);
    let mut disk = load_pool_disk(&path).unwrap_or_default();
    let now = now_epoch_secs();
    let expires_at = now + POOL_TTL_SECS;
    for entries in disk.buckets.values_mut() {
        entries.retain(|e| e.expires_at > now);
    }

    let mut added = 0usize;
    let mut sample: Option<String> = None;
    for (domain, _) in CORE_L2_DOMAINS {
        let Some(arr) = parsed.get(*domain).and_then(Value::as_array) else {
            continue;
        };
        let key = bucket_key(domain, style, &fingerprint);
        let bucket = disk.buckets.entry(key).or_default();
        for item in arr {
            let Some(raw) = item.as_str() else { continue };
            let Some(clean) = sanitize_bubble_copy(raw) else {
                continue;
            };
            if !bucket.iter().any(|e| e.text == clean) {
                if sample.is_none() {
                    sample = Some(clean.clone());
                }
                bucket.push(PoolEntry {
                    text: clean,
                    expires_at,
                });
                added += 1;
            }
        }
        if bucket.len() > 24 {
            let excess = bucket.len() - 24;
            bucket.drain(0..excess);
        }
    }

    if added == 0 {
        return Err(
            "模型已响应，但未提取到通过 22 字质检的新文案，请检查模型或人格设置".into(),
        );
    }
    disk.last_refill_epoch = now;
    save_pool_disk(&path, &disk)?;

    let sample_text = sample.unwrap_or_default();
    Ok(format!(
        "补货成功 · 新增 {added} 条（示例：「{sample_text}」）"
    ))
}

pub(crate) fn validate_credentials(config: &BubbleAi) -> Result<(String, String, String), String> {
    let base_url = config.resolved_base_url().trim().to_owned();
    if base_url.is_empty() {
        return Err("请先填写自定义 Base URL".into());
    }
    let model = config.resolved_model().trim().to_owned();
    if model.is_empty() {
        return Err("请先选择推荐模型或填写自定义模型名称".into());
    }
    let api_key = config
        .resolved_api_key()
        .ok_or_else(|| "请先填写 API Key（或配置 Windows 凭据 bubble_ai_api_key）".to_owned())?;
    Ok((base_url, model, api_key))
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

fn save_pool_disk(path: &PathBuf, disk: &BubblePoolDisk) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败：{e}"))?;
    }
    let json = serde_json::to_string_pretty(disk).map_err(|e| format!("序列化缓存失败：{e}"))?;
    std::fs::write(path, json).map_err(|e| format!("写入缓存文件失败：{e}"))
}

pub(crate) fn parse_json_object(raw: &str) -> Option<Value> {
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
