use std::{
    ffi::c_void,
    ptr::null_mut,
    time::{Duration, Instant},
};

use lumi_core::{
    config::QuotaSource,
    event::{QuotaBalanceDetails, QuotaSnapshot, QuotaStatus},
    secrets,
};
use serde_json::Value;
use url::Url;
use windows::{
    Win32::Networking::WinHttp::{
        WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_COOKIES, WINHTTP_FLAG_SECURE,
        WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_OPTION_REDIRECT_POLICY,
        WINHTTP_OPTION_REDIRECT_POLICY_NEVER, WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_RETRY_AFTER,
        WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen,
        WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
        WinHttpSendRequest, WinHttpSetOption, WinHttpSetTimeouts,
    },
    core::{HSTRING, PCWSTR, w},
};

use crate::protocols::{
    antigravity, codex_cli, doubao, gemini, google_quota, kiro, openrouter,
    plans::{self, PlanProvider},
    relay, subscriptions,
};
use crate::provider::{QuotaProvider, error, number, reset, snapshot};

const CODEX_USAGE_URL: &str = "https://chatgpt.com/backend-api/wham/usage";
const MAX_BODY: usize = 1024 * 1024;

std::thread_local! {
    static LAST_RETRY_AFTER: std::cell::Cell<Option<u64>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn take_retry_after() -> Option<u64> {
    LAST_RETRY_AFTER.with(|cell| cell.replace(None))
}

#[derive(Clone, Copy)]
enum Kind {
    DeepSeek,
    Glm,
    Plan(PlanProvider),
    Relay(relay::Kind),
    Codex,
    OpenRouter,
    Grok,
    Gemini,
    Google(google_quota::Kind),
    Doubao,
    WorkBuddy,
    KimiBalance,
    KimiCoding,
    Compatible,
}

pub(crate) struct Api;

impl QuotaProvider for Api {
    fn read(&self, source: &QuotaSource, cancelled: &dyn Fn() -> bool) -> Vec<QuotaSnapshot> {
        if cancelled() {
            return Vec::new();
        }
        match query(source, cancelled) {
            Ok(items) if !items.is_empty() => items,
            Ok(_) => vec![error(source, "响应中没有可用额度")],
            Err(message) if !cancelled() => vec![error(source, &message)],
            Err(_) => Vec::new(),
        }
    }
}

fn query(source: &QuotaSource, cancelled: &dyn Fn() -> bool) -> Result<Vec<QuotaSnapshot>, String> {
    use relay::Kind as Relay;
    let name = source.provider.trim().to_ascii_lowercase();
    let endpoint = source.endpoint.as_deref();
    let (kind, default) = match name.as_str() {
        "kiro" => return kiro::query(source, cancelled),
        "antigravity_cli" => return antigravity::query(source, cancelled),
        "codex_cli" => return codex_cli::query(source, cancelled),
        "openrouter" => (Kind::OpenRouter, openrouter::BASE),
        "deepseek" => (Kind::DeepSeek, "https://api.deepseek.com/user/balance"),
        "glm" | "glm_coding" | "zai" | "zhipu" if !matches!(endpoint, Some("cn" | "global")) => {
            (Kind::Glm, PlanProvider::GlmGlobal.endpoint())
        }
        "glm" | "glm_cn" | "glm_coding" | "zai" | "zhipu" if endpoint != Some("global") => (
            Kind::Plan(PlanProvider::GlmChina),
            PlanProvider::GlmChina.endpoint(),
        ),
        "glm" | "glm_global" | "glm_coding" | "zai" | "zhipu" => (
            Kind::Plan(PlanProvider::GlmGlobal),
            PlanProvider::GlmGlobal.endpoint(),
        ),
        "opencode_go" | "opencode-go" | "opencode go" => (
            Kind::Plan(PlanProvider::OpenCodeGo),
            PlanProvider::OpenCodeGo.endpoint(),
        ),
        "minimax_global" | "minimax" if name == "minimax_global" || endpoint == Some("global") => (
            Kind::Plan(PlanProvider::MiniMaxGlobal),
            PlanProvider::MiniMaxGlobal.endpoint(),
        ),
        "minimax" | "minimax_cn" => (
            Kind::Plan(PlanProvider::MiniMaxChina),
            PlanProvider::MiniMaxChina.endpoint(),
        ),
        "kimi" | "moonshot" => (
            Kind::KimiBalance,
            "https://api.moonshot.cn/v1/users/me/balance",
        ),
        "kimi_coding" => (Kind::KimiCoding, "https://api.kimi.com/coding/v1/usages"),
        "openai" | "openai_compatible" | "new_api" | "new-api" | "relay_custom" => {
            (Kind::Compatible, "")
        }
        "newapi" => (Kind::Relay(Relay::NewApi), ""),
        "new_api_user" => (Kind::Relay(Relay::NewApiUser), ""),
        "oneapi" | "one_api" | "one-api" => (Kind::Relay(Relay::OneApi), ""),
        "sub2api" | "sub2_api" | "sub2-api" => (Kind::Relay(Relay::Sub2Api), ""),
        "relay_general" => (Kind::Relay(Relay::General), ""),
        "codex_subscription" => (Kind::Codex, CODEX_USAGE_URL),
        "grok" | "grokbot" | "grok_bot" | "grok bot" => (Kind::Grok, ""),
        "gemini_web" => (Kind::Gemini, ""),
        "antigravity_oauth" => (Kind::Google(google_quota::Kind::Antigravity), ""),
        "gemini_code_assist" => (Kind::Google(google_quota::Kind::Gemini), ""),
        "doubao" | "豆包" => (Kind::Doubao, doubao::ENDPOINT),
        "workbuddy" => (Kind::WorkBuddy, "https://www.codebuddy.cn"),
        _ => return Err("不支持的额度来源".into()),
    };
    let credential = source.credential.as_deref().ok_or("未配置凭据名称")?;
    let mut bytes = secrets::read(credential)
        .map_err(|_| "无法读取 Windows 凭据")?
        .ok_or("Windows 凭据不存在")?;
    let result = (|| {
        let key = std::str::from_utf8(&bytes).map_err(|_| "凭据格式无效")?;
        match kind {
            Kind::Gemini => {
                let url = gemini::request_url(endpoint.unwrap_or("0"))?;
                let cookie = gemini::cookie(key)?;
                let raw = request(
                    &url,
                    None,
                    &[
                        ("Cookie", cookie),
                        ("Referer", "https://gemini.google.com/usage"),
                    ],
                    cancelled,
                )?;
                gemini::decode_response(source, &raw)
            }
            Kind::Doubao => {
                let url = checked_url(default)?;
                let response = request_json(
                    &url,
                    Some(br#"{"product_line":"membership"}"#),
                    &[
                        ("Cookie", doubao::cookie(key)?),
                        ("Origin", "https://www.doubao.com"),
                        ("Referer", "https://www.doubao.com/member/quota-management"),
                        ("Content-Type", "application/json"),
                        ("User-Agent", doubao::USER_AGENT),
                    ],
                    cancelled,
                )?;
                doubao::decode(source, &response)
            }
            Kind::Google(kind) => google_quota::query(source, kind, key, cancelled),
            Kind::OpenRouter => openrouter::query(source, key, cancelled),
            Kind::Grok => {
                if !valid_token(key) {
                    return Err("凭据格式无效".into());
                }
                subscriptions::grok(source, key, cancelled)
            }
            _ => {
                let selected =
                    if matches!(kind, Kind::Plan(_)) && matches!(endpoint, Some("cn" | "global")) {
                        default
                    } else if matches!(kind, Kind::Codex) {
                        default
                    } else {
                        endpoint.unwrap_or(default)
                    };
                query_endpoint(source, kind, checked_url(selected)?, key, cancelled)
            }
        }
    })();
    bytes.fill(0);
    if cancelled() {
        return Ok(Vec::new());
    }
    result
}

fn query_endpoint(
    source: &QuotaSource,
    kind: Kind,
    mut url: Url,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    if matches!(kind, Kind::WorkBuddy) {
        return subscriptions::workbuddy(source, &url, key, cancelled);
    }
    if matches!(kind, Kind::Relay(relay::Kind::NewApiUser)) {
        return relay::query(source, relay::Kind::NewApiUser, &url, key, cancelled);
    }
    if matches!(kind, Kind::Codex) {
        return subscriptions::codex_query(source, &url, key, cancelled);
    }
    if !valid_token(key) {
        return Err("凭据格式无效".into());
    }
    if let Kind::Relay(kind) = kind {
        return relay::query(source, kind, &url, key, cancelled);
    }
    let bearer = format!("Bearer {key}");
    let auth = match kind {
        Kind::Plan(PlanProvider::GlmChina | PlanProvider::GlmGlobal) => key,
        _ => &bearer,
    };
    let headers = [("Authorization", auth)];
    if matches!(kind, Kind::Compatible) && matches!(url.path().trim_end_matches('/'), "" | "/v1") {
        url.set_path("/v1/dashboard/billing/subscription");
        let subscription = get_json(&url, &headers, cancelled)?;
        let limit = number(&subscription["hard_limit_usd"]).ok_or("中转站未提供额度上限")?;
        url.set_path("/v1/dashboard/billing/usage");
        let usage = get_json(&url, &headers, cancelled)?;
        let used = number(&usage["total_usage"]).ok_or("中转站未提供用量")? / 100.0;
        return Ok(vec![snapshot(
            source,
            "",
            used,
            limit,
            "USD",
            None,
            Some([75, 175, 133]),
        )]);
    }
    let response = get_json(&url, &headers, cancelled)?;
    match kind {
        Kind::Plan(kind) => plans::decode(source, kind, &response),
        _ => Ok(parse(source, kind, &response)),
    }
}

pub(crate) fn valid_token(value: &str) -> bool {
    !value.is_empty() && value.len() <= 65_536 && value.bytes().all(|byte| byte.is_ascii_graphic())
}

fn checked_url(endpoint: &str) -> Result<Url, &'static str> {
    let url = Url::parse(endpoint).map_err(|_| "请配置 HTTPS 额度地址")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.query_pairs().any(|(key, _)| {
            matches!(
                key.to_ascii_lowercase().as_str(),
                "key" | "api_key" | "token" | "access_token" | "authorization"
            )
        })
    {
        return Err("额度地址须为不含凭据的 HTTPS 地址");
    }
    Ok(url)
}

fn parse(source: &QuotaSource, kind: Kind, value: &Value) -> Vec<QuotaSnapshot> {
    match kind {
        Kind::DeepSeek => {
            let Some(rows) = value["balance_infos"].as_array() else {
                return Vec::new();
            };
            rows.iter()
                .take(12)
                .filter_map(|row| {
                    let amount = row["total_balance"]
                        .as_f64()
                        .or_else(|| row["total_balance"].as_str()?.parse().ok())
                        .filter(|amount| amount.is_finite())?;
                    let unit = row["currency"].as_str().unwrap_or("余额");
                    let details = QuotaBalanceDetails {
                        granted: number(&row["granted_balance"]),
                        topped_up: number(&row["topped_up_balance"]),
                    };
                    let mut row =
                        snapshot(source, "", amount, 0.0, unit, None, Some([84, 122, 227]));
                    if details.granted.is_some() || details.topped_up.is_some() {
                        row.balance_details = Some(details);
                    }
                    if amount <= 0.0 || value["is_available"].as_bool() == Some(false) {
                        row.status = QuotaStatus::Exhausted;
                    }
                    Some(row)
                })
                .collect()
        }
        Kind::Glm => {
            let Some(rows) = value.pointer("/data/limits").and_then(Value::as_array) else {
                return Vec::new();
            };
            rows.iter()
                .take(12)
                .filter_map(|row| {
                    let label = match row["type"].as_str() {
                        Some("TOKENS_LIMIT") => "用量",
                        Some("TIME_LIMIT") => "调用",
                        _ => "额度",
                    };
                    let used = number(&row["percentage"])?;
                    Some(snapshot(
                        source,
                        label,
                        used,
                        100.0,
                        "%",
                        reset(&row["nextResetTime"]),
                        Some([100, 117, 225]),
                    ))
                })
                .collect()
        }
        Kind::KimiBalance => {
            let data = value.get("data").unwrap_or(value);
            number(&data["available_balance"])
                .map(|balance| {
                    let unit = data["currency"].as_str().unwrap_or("CNY");
                    let mut row = snapshot(
                        source,
                        "余额",
                        balance,
                        0.0,
                        unit,
                        None,
                        Some([71, 165, 210]),
                    );
                    if balance == 0.0 {
                        row.status = QuotaStatus::Exhausted;
                    }
                    row
                })
                .into_iter()
                .collect()
        }
        Kind::KimiCoding => {
            let data = value.get("data").unwrap_or(value);
            let windows = subscriptions::kimi_windows(source, data);
            if !windows.is_empty() {
                return windows;
            }
            let weekly = data.get("usage").into_iter().map(|row| ("用量", row));
            let limits = data["limits"]
                .as_array()
                .into_iter()
                .flatten()
                .take(12)
                .map(|row| ("时段", row.get("detail").unwrap_or(row)));
            weekly
                .chain(limits)
                .filter_map(|(label, row)| {
                    let limit = number(&row["limit"])?;
                    let used = number(&row["used"]).or_else(|| {
                        number(&row["remaining"]).map(|left| (limit - left).max(0.0))
                    })?;
                    let reset_at = reset(&row["resetTime"]).or_else(|| reset(&row["reset_at"]));
                    Some(snapshot(
                        source,
                        label,
                        used,
                        limit,
                        "次",
                        reset_at,
                        Some([71, 165, 210]),
                    ))
                })
                .collect()
        }
        Kind::Compatible => {
            let data = value.get("data").unwrap_or(value);
            let used = number(&data["used"]).or_else(|| number(&data["total_used"]));
            let limit = number(&data["limit"]).or_else(|| number(&data["total_granted"]));
            let unit = data["unit"]
                .as_str()
                .or_else(|| data["currency"].as_str())
                .unwrap_or("USD");
            let reset_at = reset(&data["reset_at"]);
            if let (Some(used), Some(limit)) = (used, limit) {
                return vec![snapshot(
                    source,
                    "",
                    used,
                    limit,
                    unit,
                    reset_at,
                    Some([75, 175, 133]),
                )];
            }
            if let (Some(remaining), Some(used)) =
                (number(&data["quota"]), number(&data["used_quota"]))
            {
                return vec![snapshot(
                    source,
                    "",
                    used,
                    used + remaining,
                    "额度点",
                    reset_at,
                    Some([75, 175, 133]),
                )];
            }
            number(&data["balance"])
                .or_else(|| number(&data["total_available"]))
                .map(|balance| {
                    snapshot(
                        source,
                        "余额",
                        balance,
                        0.0,
                        unit,
                        reset_at,
                        Some([75, 175, 133]),
                    )
                })
                .into_iter()
                .collect()
        }
        _ => Vec::new(),
    }
}

struct Handle(*mut c_void);

impl Handle {
    fn take(ptr: *mut c_void) -> Result<Self, &'static str> {
        if ptr.is_null() {
            Err("连接额度接口失败")
        } else {
            Ok(Self(ptr))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

pub(crate) fn get_json(
    url: &Url,
    headers: &[(&str, &str)],
    cancelled: &dyn Fn() -> bool,
) -> Result<Value, &'static str> {
    request_json(url, None, headers, cancelled)
}

pub(crate) fn request_json(
    url: &Url,
    payload: Option<&[u8]>,
    headers: &[(&str, &str)],
    cancelled: &dyn Fn() -> bool,
) -> Result<Value, &'static str> {
    serde_json::from_slice(&request(url, payload, headers, cancelled)?)
        .map_err(|_| "额度接口返回的 JSON 无效")
}

// 只对固定的 Codex 订阅接口提供登录指引，其他平台依赖原有错误文本。
fn auth_error(url: &Url, status: u32) -> &'static str {
    match (url.as_str(), status) {
        (CODEX_USAGE_URL, 401) => "401 凭据无效，请更新令牌或改用「Codex CLI」",
        (CODEX_USAGE_URL, 403) => "403 访问被拒，请检查账号权限和网络",
        _ => "额度接口拒绝凭据",
    }
}

#[test]
fn codex_auth_errors_distinguish_login_from_access_denial() {
    let url = Url::parse(CODEX_USAGE_URL).unwrap();
    assert!(auth_error(&url, 401).contains("Codex CLI"));
    assert!(auth_error(&url, 403).contains("权限"));
    let other = Url::parse("https://example.org/").unwrap();
    assert_eq!(auth_error(&other, 401), "额度接口拒绝凭据");
}

fn request(
    url: &Url,
    payload: Option<&[u8]>,
    headers: &[(&str, &str)],
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u8>, &'static str> {
    const HTTP_ERROR: &str = "额度接口请求失败";
    if cancelled() {
        return Err(HTTP_ERROR);
    }
    let host = HSTRING::from(url.host_str().ok_or(HTTP_ERROR)?);
    let mut resource = url.path().to_owned();
    if let Some(query) = url.query() {
        resource.push('?');
        resource.push_str(query);
    }
    let resource = HSTRING::from(resource);
    let session = Handle::take(unsafe {
        WinHttpOpen(
            w!("Lumi"),
            if lumi_core::proxy::follow_system() {
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
            } else {
                windows::Win32::Networking::WinHttp::WINHTTP_ACCESS_TYPE_NO_PROXY
            },
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        )
    })?;
    unsafe { WinHttpSetTimeouts(session.0, 2_000, 2_000, 2_000, 2_000) }.map_err(|_| HTTP_ERROR)?;
    let connection = Handle::take(unsafe {
        WinHttpConnect(
            session.0,
            PCWSTR(host.as_ptr()),
            url.port_or_known_default().unwrap_or(443),
            0,
        )
    })?;
    let request = Handle::take(unsafe {
        WinHttpOpenRequest(
            connection.0,
            if payload.is_some() {
                w!("POST")
            } else {
                w!("GET")
            },
            PCWSTR(resource.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        )
    })?;
    let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes();
    unsafe {
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_REDIRECT_POLICY,
            Some(&never),
        )
        .map_err(|_| HTTP_ERROR)?;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&WINHTTP_DISABLE_COOKIES.to_ne_bytes()),
        )
        .map_err(|_| HTTP_ERROR)?;
    }
    let mut encoded: Vec<u16> = "Accept: application/json\r\n".encode_utf16().collect();
    for &(name, value) in headers {
        if value.len() > 65_536 || !value.bytes().all(|byte| (32..127).contains(&byte)) {
            encoded.fill(0);
            return Err("额度请求头格式无效");
        }
        encoded.extend(
            name.encode_utf16()
                .chain(": ".encode_utf16())
                .chain(value.encode_utf16())
                .chain("\r\n".encode_utf16()),
        );
    }
    let payload_len = payload.map_or(0, |body| body.len()) as u32;
    let sent = unsafe {
        WinHttpSendRequest(
            request.0,
            Some(&encoded),
            payload.map(|body| body.as_ptr().cast()),
            payload_len,
            payload_len,
            0,
        )
    };
    encoded.fill(0);
    sent.map_err(|_| HTTP_ERROR)?;
    unsafe { WinHttpReceiveResponse(request.0, null_mut()) }.map_err(|_| HTTP_ERROR)?;
    let mut status = 0u32;
    let mut len = std::mem::size_of::<u32>() as u32;
    let mut index = 0;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            &mut index,
        )
    }
    .map_err(|_| HTTP_ERROR)?;
    match status {
        200..=299 => {}
        401 | 403 => return Err(auth_error(url, status)),
        429 => {
            let mut retry_after = 0u32;
            let mut retry_len = std::mem::size_of::<u32>() as u32;
            let mut retry_idx = 0;
            let ok = unsafe {
                WinHttpQueryHeaders(
                    request.0,
                    WINHTTP_QUERY_RETRY_AFTER | WINHTTP_QUERY_FLAG_NUMBER,
                    PCWSTR::null(),
                    Some((&mut retry_after as *mut u32).cast()),
                    &mut retry_len,
                    &mut retry_idx,
                )
            }
            .is_ok();
            if ok && retry_after > 0 {
                LAST_RETRY_AFTER.with(|cell| cell.set(Some(u64::from(retry_after).clamp(30, 3600))));
            }
            return Err("额度接口请求频率受限");
        }
        500..=599 => return Err("额度服务暂不可用"),
        _ => return Err(HTTP_ERROR),
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut body = Vec::new();
    let mut buffer = [0u8; 4096];
    while !cancelled() && Instant::now() < deadline {
        let mut len = 0;
        unsafe {
            WinHttpReadData(
                request.0,
                buffer.as_mut_ptr().cast(),
                buffer.len() as u32,
                &mut len,
            )
        }
        .map_err(|_| HTTP_ERROR)?;
        if len == 0 {
            return Ok(body);
        }
        if body.len() + len as usize > MAX_BODY {
            return Err("额度接口响应过大");
        }
        body.extend_from_slice(&buffer[..len as usize]);
    }
    Err(HTTP_ERROR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn deepseek_preserves_available_balance_breakdown_per_currency() {
        let source = QuotaSource {
            provider: "deepseek".into(),
            account_label: "DeepSeek".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let items = parse(&source, Kind::DeepSeek, &json!({
            "balance_infos": [
                {"currency": "CNY", "total_balance": "0.35", "granted_balance": "0.00", "topped_up_balance": "0.35"},
                {"currency": "USD", "total_balance": "1.0", "topped_up_balance": "1.0"}
            ]
        }));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].balance_details, Some(QuotaBalanceDetails { granted: Some(0.0), topped_up: Some(0.35) }));
        assert_eq!(items[1].balance_details, Some(QuotaBalanceDetails { granted: None, topped_up: Some(1.0) }));
    }

    #[test]
    fn normalizes_provider_payloads_without_inventing_limits() {
        let source = QuotaSource {
            provider: "test".into(),
            account_label: "Primary".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let cases = [
            (
                Kind::DeepSeek,
                json!({"is_available":true,"balance_infos":[{"currency":"CNY","total_balance":"14.25"}]}),
                14.25,
                0.0,
            ),
            (
                Kind::Glm,
                json!({"data":{"limits":[{"type":"TOKENS_LIMIT","percentage":82,"nextResetTime":1790000000000u64}]}}),
                82.0,
                100.0,
            ),
            (
                Kind::KimiBalance,
                json!({"data":{"available_balance":35.2}}),
                35.2,
                0.0,
            ),
            (
                Kind::KimiCoding,
                json!({"usage":{"limit":"100","remaining":"80","resetTime":"2026-12-07T23:00:00Z"}}),
                20.0,
                100.0,
            ),
            (
                Kind::Compatible,
                json!({"data":{"quota":600,"used_quota":400}}),
                400.0,
                1000.0,
            ),
            (
                Kind::Compatible,
                json!({"total_granted":"25","total_used":4.5}),
                4.5,
                25.0,
            ),
        ];
        for (kind, data, used, limit) in cases {
            let values = parse(&source, kind, &data);
            assert_eq!(values.len(), 1);
            assert_eq!((values[0].used, values[0].limit), (used, limit));
            assert!(parse(&source, kind, &json!({"error":"invalid"})).is_empty());
        }
    }
}
