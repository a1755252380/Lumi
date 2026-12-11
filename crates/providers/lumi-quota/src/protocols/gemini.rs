use super::Window;
use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::{Value, json};

const ENDPOINT: &str =
    "https://gemini.google.com/_/BardChatUi/graphql/schemas/GEMINI_WEB_GRAPHQL/executeQuery";
const SIGNATURE: &str = "2/oee4e7iJB+YlSRDtGuxpv36rfWVddgii370z2JvCuVM=";
const LOGIN_ERROR: &str = "Gemini 登录已失效，请重新连接浏览器账号";
const PERMISSION_ERROR: &str = "当前账号无权读取 Gemini 额度，请核对账号或重新连接";
const PARSE_ERROR: &str = "Gemini 额度接口已变化，暂时无法读取";

fn parse(value: &Value) -> Result<Vec<Window>, String> {
    let entry = value
        .as_array()
        .ok_or(PARSE_ERROR)?
        .iter()
        .find(|v| v.pointer("/data/viewer").is_some())
        .ok_or(PARSE_ERROR)?;
    let viewer = &entry["data"]["viewer"];
    if viewer.is_null() {
        return Err(LOGIN_ERROR.into());
    }
    let usage = &viewer["rpcs"]["getUsageInfo"];
    if usage.is_null() {
        let message = entry["errors"].as_array().and_then(|errors| {
            errors
                .iter()
                .filter(|error| error["path"] == json!(["viewer", "rpcs", "getUsageInfo"]))
                .find_map(|error| {
                    match error
                        .pointer("/extensions/status/code")
                        .and_then(Value::as_i64)
                    {
                        Some(7) => Some(PERMISSION_ERROR),
                        Some(16) => Some(LOGIN_ERROR),
                        _ => None,
                    }
                })
        });
        return Err(message.unwrap_or(PARSE_ERROR).into());
    }
    let pools = usage["pools"].as_array().ok_or(PARSE_ERROR)?;
    let windows = [
        ("GXU_FIVE_HOURLY", 18000, "5 小时"),
        ("GXU_WEEKLY", 604800, "本周"),
    ]
    .into_iter()
    .filter_map(|(kind, seconds, label)| {
        let pool = pools.iter().find(|p| p["poolType"] == kind)?;
        let used = pool["percentageUsed"]
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0)?;
        Some(Window {
            label: label.into(),
            seconds: Some(seconds),
            remaining: (100.0 - used * 100.0).clamp(0.0, 100.0),
            reset: super::reset(&pool["gxu"]["windowRefreshesAt"]),
        })
    })
    .collect::<Vec<_>>();
    if windows.is_empty() {
        return Err("此 Google 账号暂未提供 Gemini 订阅额度".into());
    }
    Ok(windows)
}
fn decode(raw: &str) -> Result<Vec<Window>, String> {
    let raw = raw.trim_start();
    let raw = raw.strip_prefix(")]}'").unwrap_or(raw).trim_start();
    if raw.starts_with('<') {
        return Err(LOGIN_ERROR.into());
    }
    parse(&serde_json::from_str::<Value>(raw).map_err(|_| PARSE_ERROR)?)
}
fn email(raw: &str) -> Result<String, String> {
    let value = raw.trim().to_ascii_lowercase();
    if value.len() > 254
        || !value.is_ascii()
        || value.chars().any(char::is_whitespace)
        || value.split('@').count() != 2
        || !value.split('@').all(|s| !s.is_empty())
    {
        return Err("请填写这个 Google 账号的完整邮箱".into());
    }
    Ok(value)
}
pub(crate) fn request_url(account: &str) -> Result<url::Url, String> {
    let account = if !account.is_empty() && account.bytes().all(|b| b.is_ascii_digit()) {
        account.to_owned()
    } else {
        email(account)?
    };
    let mut url = url::Url::parse(ENDPOINT).expect("Gemini quota URL");
    let variables=json!({"g1Request":{"entrypoints":["GEMINI_USAGE_SETTINGS_UPGRADE_BANNER"]},"workspaceRequest":{"recommendationsForSurfaceRequests":[]}}).to_string();
    url.query_pairs_mut()
        .append_pair("query_signature", SIGNATURE)
        .append_pair("variables", &variables)
        .append_pair("authuser", &account);
    Ok(url)
}

pub(crate) fn decode_response(
    source: &QuotaSource,
    raw: &[u8],
) -> Result<Vec<QuotaSnapshot>, String> {
    Ok(decode(std::str::from_utf8(raw).map_err(|_| PARSE_ERROR)?)?
        .into_iter()
        .map(|window| window.into_snapshot(source, [66, 133, 244]))
        .collect())
}

pub(crate) fn cookie(raw: &str) -> Result<&str, String> {
    let raw = raw.trim();
    let raw = raw
        .strip_prefix("Cookie:")
        .or_else(|| raw.strip_prefix("cookie:"))
        .unwrap_or(raw)
        .trim();
    if raw.is_empty()
        || raw.len() > 32768
        || !raw.is_ascii()
        || raw.bytes().any(|b| b < 32 || b == 127)
    {
        return Err("请粘贴有效的 Cookie 请求头".into());
    }
    if !raw.split(';').any(|part| {
        part.trim().split_once('=').is_some_and(|(name, value)| {
            matches!(name, "SID" | "__Secure-1PSID" | "__Secure-3PSID") && !value.is_empty()
        })
    }) {
        return Err("Cookie 中没有 Google 登录会话，请重新复制".into());
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_usage_preserves_the_reported_subscription_windows() {
        let response = json!([{"data":{"viewer":{"rpcs":{"getUsageInfo":{"pools":[
            {"poolType":"GXU_WEEKLY","percentageUsed":0.25,"gxu":{"windowRefreshesAt":"2027-02-01T00:00:00Z"}}
        ]}}}}}]);
        let body = format!(")]}}'\n{response}");
        let windows = decode(&body).unwrap();
        assert_eq!(windows.len(), 1);
        assert_eq!(windows[0].remaining, 75.0);
        assert_eq!(windows[0].seconds, Some(604_800));
        assert!(windows[0].reset.is_some());
        assert!(
            request_url("person@example.org")
                .unwrap()
                .query_pairs()
                .any(|(name, value)| name == "authuser" && value == "person@example.org")
        );
    }
}
