use std::{
    collections::HashMap,
    ffi::c_void,
    path::PathBuf,
    ptr::null_mut,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use chrono::Timelike;
use lumi_core::config::{BUBBLE_AI_PRESETS, BubbleAi, RobotCompanionStyle};
use lumi_island::sanitize_bubble_copy;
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
const TEST_TIMEOUT_MS: i32 = 10_000;
const REFILL_TIMEOUT_MS: i32 = 15_000;
const MAX_HTTP_BODY: usize = 256 * 1024;

const CORE_L2_DOMAINS: &[(&str, &str)] = &[
    ("time_rituals", "日常问候/饭点/下班/深夜提醒"),
    ("focus_streak", "连续专注提醒喝水或远眺"),
    ("fullscreen_return", "刚退出全屏游戏或视频回来"),
    ("petting", "被摸头或轻戳互动"),
    ("clipboard", "复制文本或高频复制"),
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
            label: preset.label.into(),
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
    let api_key = config
        .resolved_api_key()
        .ok_or_else(|| "请先填写该渠道的 API Key（或配置 Windows 凭据 bubble_ai_api_key）".to_owned())?;
    let (https, host, port, path) = parse_endpoint_for(&base_url, "/models")?;
    let body_text = winhttp_request(https, &host, port, "GET", &path, &api_key, None, TEST_TIMEOUT_MS)?;
    let parsed: Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析模型列表 JSON 失败：{e}"))?;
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

/// 读取本地 L2 缓存池中全部未过期文案，供设置中心抽屉快速查看与预览。
pub fn load_pool_rows() -> Vec<crate::BubblePoolRow> {
    let path = PathBuf::from(POOL_CACHE_PATH);
    let Some(disk) = load_pool_disk(&path) else {
        return Vec::new();
    };
    let now = now_epoch_secs();
    let mut keys: Vec<&String> = disk.buckets.keys().collect();
    keys.sort();
    let mut rows = Vec::new();
    for key in keys {
        let Some(entries) = disk.buckets.get(key) else { continue };
        let (domain_raw, style_raw) = key.split_once(':').unwrap_or((key.as_str(), ""));
        let domain = domain_label(domain_raw);
        let style = style_label(style_raw);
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
pub fn pool_summary(style: RobotCompanionStyle) -> String {
    let path = PathBuf::from(POOL_CACHE_PATH);
    let Some(disk) = load_pool_disk(&path) else {
        return "本地 L2 缓存池：0 条（尚未补货）".to_owned();
    };
    let now = now_epoch_secs();
    let style_suffix = format!(":{}", style_key(style));
    let mut style_count = 0usize;
    let mut total_count = 0usize;
    for (key, entries) in &disk.buckets {
        let valid = entries.iter().filter(|e| e.expires_at > now).count();
        total_count += valid;
        if key.ends_with(&style_suffix) {
            style_count += valid;
        }
    }
    if total_count == 0 {
        "本地 L2 缓存池：0 条（待补货）".to_owned()
    } else {
        format!("本地 L2 缓存池：当前性格 {style_count} 条（总缓存 {total_count} 条）")
    }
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
    let (base_url, model, api_key) = validate_credentials(config)?;
    let style_desc = style_prompt_desc(style);
    let now_local = chrono::Local::now();
    let period = period_label((now_local.hour() * 60 + now_local.minute()) as u16);
    let domain_list = CORE_L2_DOMAINS
        .iter()
        .map(|(k, desc)| format!("- \"{k}\": {desc}"))
        .collect::<Vec<_>>()
        .join("\n");
    let base_system = "你是 Windows 桌面灵动岛小助手 Lumi（微光）的文案生成器。只输出合法 JSON 对象，不要输出任何额外解释或 Markdown。每条文案 4~18 个汉字，硬上限 22 字；口吻自然克制有陪伴感，禁用“主人”“您好”“作为AI”等模板腔；约 25% 的句子可点缀 1 个常见基础 Emoji，其余保持纯文字。";
    let system_prompt = match load_custom_skill_md(config) {
        Some(skill) => format!(
            "{base_system}\n\n以下为用户导入的定制 Skill 规范（在不违反 JSON 格式与 22 字上限的前提下优先遵循）：\n{skill}"
        ),
        None => base_system.to_owned(),
    };
    let user_prompt = format!(
        "当前性格：{style_desc}；当前时段：{period}。\n请为以下每个事件 key 生成 3 条各不相同的短气泡文案，返回 JSON 对象（key 为事件名，value 为字符串数组）：\n{domain_list}"
    );

    let content = post_chat_completions(
        &base_url,
        &api_key,
        &model,
        &system_prompt,
        &user_prompt,
        640,
        REFILL_TIMEOUT_MS,
    )?;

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
        let key = bucket_key(domain, style);
        let bucket = disk.buckets.entry(key).or_default();
        for item in arr {
            let Some(raw) = item.as_str() else { continue };
            let Some(clean) = sanitize_bubble_copy(raw) else { continue };
            if !bucket.iter().any(|e| e.text == clean) {
                if sample.is_none() {
                    sample = Some(clean.clone());
                }
                bucket.push(PoolEntry { text: clean, expires_at });
                added += 1;
            }
        }
        if bucket.len() > 24 {
            let excess = bucket.len() - 24;
            bucket.drain(0..excess);
        }
    }

    if added == 0 {
        return Err("模型已响应，但未提取到通过 22 字质检的新文案，请检查模型或 Skill 提示词".into());
    }
    disk.last_refill_epoch = now;
    save_pool_disk(&path, &disk)?;

    let sample_text = sample.unwrap_or_default();
    Ok(format!("补货成功 · 新增 {added} 条（示例：「{sample_text}」）"))
}

fn validate_credentials(config: &BubbleAi) -> Result<(String, String, String), String> {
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

fn bucket_key(domain: &str, style: RobotCompanionStyle) -> String {
    format!("{domain}:{}", style_key(style))
}

fn style_key(style: RobotCompanionStyle) -> &'static str {
    match style {
        RobotCompanionStyle::Quiet => "quiet",
        RobotCompanionStyle::Balanced => "balanced",
        RobotCompanionStyle::Playful => "playful",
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

fn save_pool_disk(path: &PathBuf, disk: &BubblePoolDisk) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建缓存目录失败：{e}"))?;
    }
    let json = serde_json::to_string_pretty(disk).map_err(|e| format!("序列化缓存失败：{e}"))?;
    std::fs::write(path, json).map_err(|e| format!("写入缓存文件失败：{e}"))
}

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
    Some(trimmed.chars().take(MAX_SKILL_MD_CHARS).collect())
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

fn parse_endpoint_for(base_url: &str, suffix: &str) -> Result<(bool, String, u16, String), String> {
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
    let normalized = base_path.strip_suffix("/chat/completions").unwrap_or(base_path);
    let path = if normalized.ends_with(suffix) {
        normalized.to_owned()
    } else {
        format!("{normalized}{suffix}")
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

fn winhttp_request(
    https: bool,
    host: &str,
    port: u16,
    method: &str,
    path: &str,
    api_key: &str,
    body_bytes: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<String, String> {
    let headers = HSTRING::from(format!(
        "Content-Type: application/json\r\nAuthorization: Bearer {api_key}\r\n"
    ));
    let method_h = HSTRING::from(method);

    unsafe {
        let session = WinHttpOpen(
            w!("Lumi-BubbleAI/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if session.is_null() {
            return Err("初始化 WinHTTP 失败".into());
        }
        let _session_guard = WinHttpGuard(session);
        let _ = WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms);

        let host_h = HSTRING::from(host);
        let connect = WinHttpConnect(session, &host_h, port, 0);
        if connect.is_null() {
            return Err("无法建立目标主机连接".into());
        }
        let _connect_guard = WinHttpGuard(connect);

        let path_h = HSTRING::from(path);
        let flags = if https { WINHTTP_FLAG_SECURE } else { Default::default() };
        let request = WinHttpOpenRequest(
            connect,
            &method_h,
            &path_h,
            PCWSTR::null(),
            PCWSTR::null(),
            null_mut(),
            flags,
        );
        if request.is_null() {
            return Err("创建 HTTP 请求失败".into());
        }
        let _req_guard = WinHttpGuard(request);

        let (ptr, len) = match body_bytes {
            Some(bytes) => (Some(bytes.as_ptr().cast()), bytes.len() as u32),
            None => (None, 0),
        };
        WinHttpSendRequest(request, Some(headers.as_wide()), ptr, len, len, 0)
            .map_err(|e| format!("发送请求失败（请检查网络或代理）：{e}"))?;

        WinHttpReceiveResponse(request, null_mut())
            .map_err(|e| format!("等待响应超时或中断：{e}"))?;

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
        .map_err(|e| format!("读取响应头失败：{e}"))?;

        let mut response_bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            if WinHttpReadData(request, chunk.as_mut_ptr().cast(), chunk.len() as u32, &mut read).is_err()
                || read == 0
            {
                break;
            }
            let take = (read as usize).min(MAX_HTTP_BODY.saturating_sub(response_bytes.len()));
            response_bytes.extend_from_slice(&chunk[..take]);
            if response_bytes.len() >= MAX_HTTP_BODY {
                break;
            }
        }

        let body_text = String::from_utf8_lossy(&response_bytes).into_owned();
        if !(200..300).contains(&status) {
            let detail = serde_json::from_str::<Value>(&body_text)
                .ok()
                .and_then(|v| {
                    v.get("error")
                        .and_then(|e| e.get("message").and_then(Value::as_str).or_else(|| e.as_str()))
                        .or_else(|| v.get("message").and_then(Value::as_str))
                        .map(|s| s.chars().take(80).collect::<String>())
                })
                .unwrap_or_else(|| body_text.trim().chars().take(80).collect());
            return Err(if detail.is_empty() {
                format!("接口返回 HTTP {status}")
            } else {
                format!("HTTP {status}：{detail}")
            });
        }
        Ok(body_text)
    }
}

fn post_chat_completions(
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
    timeout_ms: i32,
) -> Result<String, String> {
    let (https, host, port, path) = parse_endpoint_for(base_url, "/chat/completions")?;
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
    let body_text = winhttp_request(https, &host, port, "POST", &path, api_key, Some(&body_bytes), timeout_ms)?;
    let parsed: Value = serde_json::from_str(&body_text)
        .map_err(|e| format!("解析响应 JSON 失败：{e}"))?;
    parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| "响应缺少 choices[0].message.content 字段".into())
}
