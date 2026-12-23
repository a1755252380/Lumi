//! 通用模型请求，仅可在工作线程调用。
mod access;
mod diagnostic;
pub use access::{PluginAccess, PluginSession};
mod service;
mod stream;
mod structured;
pub use service::{AiOptions, AiService, validate_credentials};
pub use structured::parse_json_object;

use diagnostic::Failure;
use serde_json::{Value, json};
use std::{ffi::c_void, ptr::null_mut};
use windows::{
    Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE, WINHTTP_QUERY_FLAG_NUMBER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetTimeouts,
    },
    core::{HSTRING, PCWSTR, w},
};

fn network_error(e: windows::core::Error) -> Failure {
    diagnostic::network(e.code().0 as u32 & 0xffff)
}

const MAX_HTTP_BODY: usize = 256 * 1024;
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
    if host_port.contains(['@', '?', '#', '\\'])
        || trimmed.chars().any(char::is_whitespace)
        || trimmed.chars().any(char::is_control)
        || base_path.contains(['?', '#'])
    {
        return Err("接口地址无效，请使用不含凭据、查询参数或片段的 Base URL".into());
    }
    let default_port = if https { 443 } else { 80 };
    let (host, port) = match host_port.rsplit_once(':') {
        Some((h, p)) if !host_port.ends_with(']') => {
            let port = p
                .parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or("接口地址端口无效")?;
            (h.to_owned(), port)
        }
        _ => (host_port.to_owned(), default_port),
    };
    if host.is_empty()
        || (host.contains([':', '[', ']'])
            && !host
                .strip_prefix('[')
                .and_then(|h| h.strip_suffix(']'))
                .is_some_and(|h| h.parse::<std::net::Ipv6Addr>().is_ok()))
    {
        return Err("Base URL 主机名无效".into());
    }
    let normalized = base_path
        .strip_suffix("/chat/completions")
        .unwrap_or(base_path);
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

/// 发起受响应大小和超时限制的请求。调用方只传入渠道地址和任务路径。
pub fn winhttp_request(
    base_url: &str,
    suffix: &str,
    api_key: &str,
    body_bytes: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<String, String> {
    request_once(base_url, suffix, api_key, body_bytes, timeout_ms).map_err(|e| e.message)
}

fn request_once(
    base_url: &str,
    suffix: &str,
    api_key: &str,
    body_bytes: Option<&[u8]>,
    timeout_ms: i32,
) -> Result<String, Failure> {
    let result = transport(base_url, suffix, api_key, body_bytes, timeout_ms, None);
    #[cfg(not(test))]
    if let Err(err) = &result {
        diagnostic::log(err, body_bytes.is_some());
    }
    result
}

fn transport(
    base_url: &str,
    suffix: &str,
    api_key: &str,
    body_bytes: Option<&[u8]>,
    timeout_ms: i32,
    mut streaming: Option<(&mut stream::Stream, &mut stream::Emit<'_>)>,
) -> Result<String, Failure> {
    let (https, host, port, path) = parse_endpoint_for(base_url, suffix)?;
    if api_key.chars().any(char::is_control) {
        return Err("API Key 包含非法控制字符".into());
    }
    let method = if body_bytes.is_some() { "POST" } else { "GET" };
    let headers = HSTRING::from(format!(
        "Content-Type: application/json\r\nAuthorization: Bearer {api_key}\r\n"
    ));
    let method_h = HSTRING::from(method);

    // SAFETY: 字符串和请求体存活至同步请求结束，句柄按请求、连接、会话逆序释放。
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
        WinHttpSetTimeouts(session, timeout_ms, timeout_ms, timeout_ms, timeout_ms)
            .map_err(network_error)?;

        let host_h = HSTRING::from(host.as_str());
        let connect = WinHttpConnect(session, &host_h, port, 0);
        if connect.is_null() {
            return Err("无法建立目标主机连接".into());
        }
        let _connect_guard = WinHttpGuard(connect);

        let path_h = HSTRING::from(path);
        let flags = if https {
            WINHTTP_FLAG_SECURE
        } else {
            Default::default()
        };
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
            .map_err(network_error)?;

        WinHttpReceiveResponse(request, null_mut()).map_err(network_error)?;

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
        .map_err(network_error)?;

        let success = (200..300).contains(&status);
        if success && let Some((state, _)) = &mut streaming {
            state.accepted = true;
        }
        let mut response_bytes = Vec::new();
        let mut chunk = [0u8; 4096];
        loop {
            let mut read = 0u32;
            // 同步读取会等待指定长度或 EOF。SSE 只取已到达的字节，避免首段滞留到生成结束。
            let mut available = chunk.len() as u32;
            if success && streaming.is_some() {
                windows::Win32::Networking::WinHttp::WinHttpQueryDataAvailable(
                    request,
                    &mut available,
                )
                .map_err(network_error)?;
                if available == 0 {
                    break;
                }
            }
            let result = WinHttpReadData(
                request,
                chunk.as_mut_ptr().cast(),
                available.min(chunk.len() as u32),
                &mut read,
            );
            if let Err(e) = result {
                if (200..300).contains(&status) {
                    return Err(network_error(e));
                }
                break;
            }
            if read == 0 {
                break;
            }
            let take = (read as usize).min(MAX_HTTP_BODY.saturating_sub(response_bytes.len()));
            response_bytes.extend_from_slice(&chunk[..take]);
            if success && let Some((state, emit)) = &mut streaming {
                if state.feed(&response_bytes, &host, *emit)? {
                    break;
                }
                if response_bytes.len() >= MAX_HTTP_BODY {
                    return Err("模型流超过响应大小限制".into());
                }
            }
            if response_bytes.len() >= MAX_HTTP_BODY {
                break;
            }
        }

        if success
            && let Some((state, _)) = streaming
            && let Some(reply) = state.response()?
        {
            return Ok(reply);
        }
        let body_text = String::from_utf8_lossy(&response_bytes).into_owned();
        // 部分兼容中转即使返回错误对象也使用 HTTP 200。未知结果禁止重发。
        let embedded = success
            && body_text.contains(r#""error""#)
            && serde_json::from_str::<Value>(&body_text).is_ok_and(|v| {
                !v["error"].is_null() && v["choices"].is_null() && v["data"].is_null()
            });
        if !success || embedded {
            let mut buf = [0u16; 128];
            let mut len = size_of_val(&buf) as u32;
            let header = WinHttpQueryHeaders(
                request,
                windows::Win32::Networking::WinHttp::WINHTTP_QUERY_RETRY_AFTER,
                PCWSTR::null(),
                Some(buf.as_mut_ptr().cast()),
                &mut len,
                null_mut(),
            )
            .ok()
            .map(|_| {
                String::from_utf16_lossy(&buf[..len as usize / 2])
                    .trim_end_matches(char::from(0))
                    .trim()
                    .to_owned()
            });
            let retry = header.as_deref().and_then(|s| s.parse().ok());
            let mut failure = diagnostic::http(&host, status, &body_text, retry);
            // 日期形式或不可解析的等待时间不能退回默认的短重试。
            if header.is_some() && retry.is_none() {
                failure.prevent_retry();
            }
            return Err(failure);
        }
        Ok(body_text)
    }
}

/// 单轮非流式请求，模型与凭据始终由用户渠道设置提供。
pub fn post_chat_completions(
    base_url: &str,
    api_key: &str,
    model: &str,
    system_prompt: &str,
    user_prompt: &str,
    max_tokens: u32,
    timeout_ms: i32,
) -> Result<String, String> {
    post_messages(
        base_url,
        api_key,
        model,
        &[Message::System(system_prompt), Message::User(user_prompt)],
        max_tokens,
        timeout_ms,
    )
    .map(|reply| reply.text)
}

/// 仅允许宿主构造角色，历史文本始终按原角色序列化。
#[derive(serde::Serialize)]
#[serde(tag = "role", content = "content", rename_all = "lowercase")]
pub enum Message<'a> {
    System(&'a str),
    User(&'a str),
    Assistant(&'a str),
}

/// 渠道可能只报告部分用量，缺失不代表免费。
#[derive(Debug)]
pub struct ChatReply {
    pub text: String,
    pub input: Option<u64>,
    pub output: Option<u64>,
}

/// 与单轮请求共用传输和响应解析，只能在工作线程调用。
pub fn post_messages(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Message<'_>],
    max_tokens: u32,
    timeout_ms: i32,
) -> Result<ChatReply, String> {
    post_messages_with_temperature(
        base_url, api_key, model, messages, max_tokens, timeout_ms, 0.85,
    )
}

/// 支持按模型家族微调温度的对话请求，自动清洗推理模型残留的 `<think>` 标签。
pub fn post_messages_with_temperature(
    base_url: &str,
    api_key: &str,
    model: &str,
    messages: &[Message<'_>],
    max_tokens: u32,
    timeout_ms: i32,
    temperature: f32,
) -> Result<ChatReply, String> {
    let payload = message_payload(model, messages, max_tokens, temperature);
    parse_reply(&post_payload(base_url, api_key, &payload, timeout_ms).map_err(|e| e.message)?)
}

fn message_payload(
    model: &str,
    messages: &[Message<'_>],
    max_tokens: u32,
    temperature: f32,
) -> Value {
    json!({
        "model": model,
        "temperature": temperature,
        "max_tokens": max_tokens,
        "messages": messages
    })
}

fn post_payload(
    base_url: &str,
    api_key: &str,
    payload: &Value,
    timeout_ms: i32,
) -> Result<String, Failure> {
    let body_bytes = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    request_once(
        base_url,
        "/chat/completions",
        api_key,
        Some(&body_bytes),
        timeout_ms,
    )
}

/// 剥离推理模型混入正文的 `<think>...</think>` 或 `<thought>...</thought>` 思考过程。
pub fn strip_thinking_tags(raw: &str) -> String {
    let mut text = raw.to_string();
    for (open, close) in [("<think>", "</think>"), ("<thought>", "</thought>")] {
        while let Some(start) = text.find(open) {
            if let Some(rel_end) = text[start + open.len()..].find(close) {
                let end = start + open.len() + rel_end + close.len();
                text.replace_range(start..end, "");
            } else {
                // 未闭合的思考标签：若后面没有正文则保留原样，避免清空有效回复。
                break;
            }
        }
    }
    let cleaned = text.trim();
    if cleaned.is_empty() {
        raw.trim().to_string()
    } else {
        cleaned.to_string()
    }
}

fn parse_reply(body_text: &str) -> Result<ChatReply, String> {
    let parsed: Value =
        serde_json::from_str(body_text).map_err(|e| format!("解析响应 JSON 失败：{e}"))?;
    reply_from_value(&parsed)
}

fn reply_from_value(parsed: &Value) -> Result<ChatReply, String> {
    let raw_text = parsed
        .get("choices")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(|c| c.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(Value::as_str)
        .ok_or("响应缺少 choices[0].message.content 字段")?;
    let text = strip_thinking_tags(raw_text);
    Ok(ChatReply {
        text,
        input: parsed["usage"]["prompt_tokens"].as_u64(),
        output: parsed["usage"]["completion_tokens"].as_u64(),
    })
}

#[test]
fn chat_response_usage() {
    let mut v = json!({"choices":[{"message":{"content":"好呀"}}],"usage":{"prompt_tokens":31,"completion_tokens":7}});
    let r = parse_reply(&v.to_string()).unwrap();
    assert_eq!((r.input, r.output), (Some(31), Some(7)));
    v["usage"] = Value::Null;
    let r = parse_reply(&v.to_string()).unwrap();
    assert_eq!((r.input, r.output), (None, None));
    for bad in ["invalid", "{}", r#"{"choices":[]}"#] {
        assert!(parse_reply(bad).is_err());
    }
    let think_json = json!({
        "choices":[{"message":{"content":"<think>先想一下怎么安慰她</think>\n早点睡呀，别熬夜了"}}]
    });
    let r = parse_reply(&think_json.to_string()).unwrap();
    assert_eq!(r.text, "早点睡呀，别熬夜了");
}
