use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use chrono::Timelike;
use lumi_core::ai::{AiOptions, AiService};
use lumi_core::config::{AppConfig, BUBBLE_AI_PRESETS, BubbleAi, RobotCompanionStyle};
use lumi_island::sanitize_bubble_copy;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use lumi_core::persona::pool_key as bucket_key;
const POOL_TTL_SECS: u64 = 7 * 24 * 3600;

fn pool_cache_path() -> PathBuf {
    AppConfig::cache_dir().join("bubble-pool.json")
}
const TEST_TIMEOUT_MS: i32 = 15_000;
// 推理/思考模型的内部思考 token 会计入 max_tokens，过小（如 16）会直接触发 finish_reason=length 截断；
// 非推理模型仍只回复“OK”，不会增加实际 token 消耗。
const TEST_MAX_TOKENS: u32 = 512;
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

fn provider_short_name(id: &str) -> &'static str {
    match id {
        "gemini" => "G",
        "zhipu" => "智",
        "siliconflow" => "硅",
        "groq" => "Gq",
        "openrouter" => "OR",
        "deepseek" => "DS",
        "qwen" => "通",
        "doubao" => "豆",
        "moonshot" => "K",
        "openai" => "OA",
        "claude" | "anthropic" => "C",
        _ => "自",
    }
}

/// 生成「已配置模型」网格卡片展示数据（仅包含已保存 API Key 的渠道）。
pub fn configured_model_rows(
    config: &BubbleAi,
    latencies: &HashMap<String, String>,
) -> Vec<crate::ConfiguredModelRow> {
    let active_id = config.provider.trim();
    BUBBLE_AI_PRESETS
        .iter()
        .filter(|preset| config.has_configured_key(preset.id))
        .map(|preset| {
            let profile = config.profile_for(preset.id);
            let model_name = if profile.model.trim().is_empty() {
                preset.default_model
            } else {
                profile.model.trim()
            };
            let base_url = if profile.base_url.trim().is_empty() {
                preset.base_url
            } else {
                profile.base_url.trim()
            };
            let provider_name = preset
                .label
                .split('（')
                .next()
                .unwrap_or(preset.label)
                .trim();
            crate::ConfiguredModelRow {
                provider_id: preset.id.into(),
                short_name: provider_short_name(preset.id).into(),
                provider_name: provider_name.into(),
                model_name: model_name.into(),
                base_url: base_url.into(),
                is_default: preset.id.eq_ignore_ascii_case(active_id),
                latency_text: latencies
                    .get(preset.id)
                    .map(String::as_str)
                    .unwrap_or_default()
                    .into(),
            }
        })
        .collect()
}

/// 生成渠道网格展示数据（标注当前选中状态及各渠道是否已独立配置 API Key）。
pub fn provider_rows(config: &BubbleAi) -> Vec<crate::BubbleProviderItem> {
    let active_id = config.preset().id;
    BUBBLE_AI_PRESETS
        .iter()
        .map(|preset| crate::BubbleProviderItem {
            id: preset.id.into(),
            // 将计费条件独立成行，窄窗中避免末尾仅剩一两个字。
            label: preset.label.trim_end_matches('）').replacen('（', "\n", 1)
                .replace("OpenAI 兼容中转", "OpenAI\n兼容中转").into(),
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
    AiService::fetch_models(config, TEST_TIMEOUT_MS)
}

/// 只读取当前人格 匹配的未过期文案，供设置中心抽屉快速查看与预览。
pub fn load_pool_rows(ai: &BubbleAi, style: RobotCompanionStyle) -> Vec<crate::BubblePoolRow> {
    let suffix = bucket_key("", style, &ai.pool_identity(""));
    let path = pool_cache_path();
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
pub(super) fn test_connection(config: &BubbleAi, ready: impl FnOnce()) -> Result<String, String> {
    let service = AiService::from_selected(config).map_err(|e| format!("配置检查失败\n{e}"))?;
    let model = config.resolved_model();
    ready();
    let started = Instant::now();
    service
        .generate(
            lumi_core::ai_usage::UsageKind::ConnectionTest,
            "你是连通性测试助手，只回复“OK”两个字母，不要解释。",
            "ping",
            TEST_MAX_TOKENS,
            TEST_TIMEOUT_MS,
        )
        .map_err(|e| {
            if e.contains('\n') {
                e
            } else {
                format!("测试未完成\n{e}")
            }
        })?;
    let ms = started.elapsed().as_millis();
    Ok(format!("接口已响应 · 推理成功\n{model} · {ms} ms"))
}

/// 手动触发一次真实的 L2 批量补货并写入本地缓存池（应在后台线程调用）。
pub fn manual_refill(config: &BubbleAi, style: RobotCompanionStyle) -> Result<String, String> {
    let service = AiService::for_task(config, lumi_core::config::AiTask::Refill)?;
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

    let options = AiOptions::new(lumi_core::ai_usage::UsageKind::L2, 1400, REFILL_TIMEOUT_MS);
    let parsed = service.generate_json(&system_prompt, &user_prompt, options)?;

    let path = pool_cache_path();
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
        return Err("模型已响应，但未提取到通过 22 字质检的新文案，请检查模型或人格设置".into());
    }
    disk.last_refill_epoch = now;
    save_pool_disk(&path, &disk)?;

    let sample_text = sample.unwrap_or_default();
    Ok(format!(
        "补货成功 · 新增 {added} 条（示例：「{sample_text}」）"
    ))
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

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::config::BubbleAiProviderProfile;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    #[test]
    fn connection_test_leaves_headroom_for_reasoning_models() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut size = None;
            for line in reader.by_ref().lines() {
                let line = line.unwrap();
                if line.is_empty() {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    size = Some(value.trim().parse::<usize>().unwrap());
                }
            }
            let mut body = vec![0; size.unwrap()];
            reader.read_exact(&mut body).unwrap();
            let req: Value = serde_json::from_slice(&body).unwrap();
            let max_tokens = req["max_tokens"].as_u64().unwrap_or(0);
            // 模拟默认开启思考过程的模型：max_tokens 过小（如 16）会全部消耗在推理上并截断。
            let reply = if max_tokens < 64 {
                r#"{"choices":[{"finish_reason":"length","message":{"reasoning_content":"ping -> OK","content":""}}],"usage":{"prompt_tokens":12,"completion_tokens":16}}"#
            } else {
                r#"{"choices":[{"finish_reason":"stop","message":{"reasoning_content":"ping -> OK","content":"OK"}}],"usage":{"prompt_tokens":12,"completion_tokens":24}}"#
            };
            write!(
                socket,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                reply.len(),
                reply
            )
            .unwrap();
            max_tokens
        });

        let mut config = BubbleAi {
            provider: "custom".into(),
            ..Default::default()
        };
        config.profiles.insert(
            "custom".into(),
            BubbleAiProviderProfile {
                api_key: "test-key".into(),
                base_url: format!("http://{addr}"),
                model: "reasoning-model".into(),
                ..Default::default()
            },
        );

        let mut ready = false;
        let result = test_connection(&config, || ready = true);
        assert!(ready);
        let sent_max_tokens = server.join().unwrap();
        assert!(
            sent_max_tokens >= 256,
            "expected max_tokens >= 256 for connection test, got {sent_max_tokens}"
        );
        let ok = result.expect("connection test should succeed on reasoning model");
        assert!(ok.contains("接口已响应 · 推理成功"));
        assert!(ok.contains("reasoning-model"));
        assert!(!ok.contains("OK"));
    }

    #[test]
    fn configured_model_rows_filters_and_marks_default() {
        let mut config = BubbleAi {
            provider: "deepseek".into(),
            ..Default::default()
        };
        config.profiles.insert(
            "deepseek".into(),
            BubbleAiProviderProfile {
                api_key: "sk-ds".into(),
                model: "deepseek-chat".into(),
                ..Default::default()
            },
        );
        config.profiles.insert(
            "zhipu".into(),
            BubbleAiProviderProfile {
                api_key: "sk-zp".into(),
                ..Default::default()
            },
        );
        let mut latencies = HashMap::new();
        latencies.insert("deepseek".to_owned(), "142 ms".to_owned());

        let rows = configured_model_rows(&config, &latencies);
        assert_eq!(rows.len(), 2);
        let ds = rows.iter().find(|r| r.provider_id == "deepseek").unwrap();
        assert!(ds.is_default);
        assert_eq!(ds.short_name, "DS");
        assert_eq!(ds.model_name, "deepseek-chat");
        assert_eq!(ds.latency_text, "142 ms");
        let zp = rows.iter().find(|r| r.provider_id == "zhipu").unwrap();
        assert!(!zp.is_default);
        assert_eq!(zp.short_name, "智");
        assert_eq!(zp.model_name, "glm-4-flash");
        assert!(zp.latency_text.is_empty());
    }
}
