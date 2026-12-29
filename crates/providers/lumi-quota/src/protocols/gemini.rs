use super::Window;
use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::{Value, json};

const ENDPOINT_BASE: &str = "https://gemini.google.com";
const QUERY_SUFFIX: &str = "/_/BardChatUi/graphql/schemas/GEMINI_WEB_GRAPHQL/executeQuery";
const SIGNATURE: &str = "2/5lDNmBrHIZkSoin7wYb4bP/STTnKMgWgTsrorauoKeg=";
pub(crate) const LOGIN_ERROR: &str = "Gemini 登录已失效，请重新连接浏览器账号";
pub(crate) const PERMISSION_ERROR: &str = "当前账号无权读取 Gemini 额度，请核对账号或重新连接";
const PARSE_ERROR: &str = "Gemini 额度接口已变化，暂时无法读取";

/// 定位响应节点中的 getUsageInfo，优先识别新版嵌套容器，其次兼容旧版路径。
fn located_usage(viewer: &Value) -> Option<(bool, &Value)> {
    let fields = viewer.as_object()?;
    if let Some(limits) = fields.get("if_can_see_usage_limits").and_then(Value::as_object)
        && let Some(rpcs) = limits.get("rpcs").and_then(Value::as_object)
        && let Some(value) = rpcs.get("getUsageInfo")
    {
        return Some((true, value));
    }
    if let Some(rpcs) = fields.get("rpcs").and_then(Value::as_object)
        && let Some(value) = rpcs.get("getUsageInfo")
    {
        return Some((false, value));
    }
    None
}

/// 当默认账号无权限或登录失效时，新版接口可能返回 null 的 if_can_see_usage_limits 容器及错误码 7/16。
fn denied_null_container_error(entry: &Value) -> Option<&'static str> {
    let viewer = entry.pointer("/data/viewer")?.as_object()?;
    if !matches!(viewer.get("if_can_see_usage_limits"), Some(Value::Null)) {
        return None;
    }
    let errors = entry["errors"].as_array()?;
    let denied: Vec<&Value> = errors
        .iter()
        .filter(|error| {
            error["path"].as_array().is_some_and(|path| {
                path.len() >= 2
                    && path[0] == "viewer"
                    && path[1] == "if_can_see_usage_limits"
            })
        })
        .collect();
    if denied.is_empty() {
        return None;
    }
    let mut has_login = false;
    for error in denied {
        match error
            .pointer("/extensions/status/code")
            .and_then(Value::as_i64)
        {
            Some(7) => {}
            Some(16) => has_login = true,
            _ => return None,
        }
    }
    Some(if has_login { LOGIN_ERROR } else { PERMISSION_ERROR })
}

fn parse(value: &Value) -> Result<Vec<Window>, String> {
    let viewer_entries: Vec<&Value> = value
        .as_array()
        .ok_or(PARSE_ERROR)?
        .iter()
        .filter(|v| v.pointer("/data/viewer").is_some())
        .collect();
    if viewer_entries.is_empty() {
        return Err(PARSE_ERROR.into());
    }
    // 后续 @defer 分片可能才携带额度字段，先找含 getUsageInfo 的分片，再找明确拒绝的分片。
    let entry = viewer_entries
        .iter()
        .copied()
        .find(|e| located_usage(&e["data"]["viewer"]).is_some())
        .or_else(|| {
            viewer_entries
                .iter()
                .copied()
                .find(|e| denied_null_container_error(e).is_some())
        })
        .unwrap_or(viewer_entries[0]);
    let viewer = &entry["data"]["viewer"];
    if viewer.is_null() {
        return Err(LOGIN_ERROR.into());
    }
    let Some((is_nested, usage)) = located_usage(viewer) else {
        if let Some(msg) = denied_null_container_error(entry) {
            return Err(msg.into());
        }
        return Err(PARSE_ERROR.into());
    };
    if usage.is_null() {
        let expected_path = if is_nested {
            json!(["viewer", "if_can_see_usage_limits", "rpcs", "getUsageInfo"])
        } else {
            json!(["viewer", "rpcs", "getUsageInfo"])
        };
        let matching: Vec<&Value> = entry["errors"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|error| error["path"] == expected_path)
            .collect();
        if !matching.is_empty() {
            let mut has_login = false;
            let mut all_known = true;
            for error in matching {
                match error
                    .pointer("/extensions/status/code")
                    .and_then(Value::as_i64)
                {
                    Some(7) => {}
                    Some(16) => has_login = true,
                    _ => {
                        all_known = false;
                        break;
                    }
                }
            }
            if all_known {
                return Err(if has_login {
                    LOGIN_ERROR
                } else {
                    PERMISSION_ERROR
                }
                .into());
            }
        }
        return Err(PARSE_ERROR.into());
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
    let trimmed = account.trim();
    let variables = json!({
        "g1Request": {"entrypoints": ["GEMINI_USAGE_SETTINGS_UPGRADE_BANNER"]},
        "workspaceRequest": {"recommendationsForSurfaceRequests": []},
        "includeUsageLimits": true
    })
    .to_string();
    let (base, authuser) = if trimmed.is_empty() || trimmed == "0" {
        (format!("{ENDPOINT_BASE}{QUERY_SUFFIX}"), None)
    } else if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        (format!("{ENDPOINT_BASE}/u/{trimmed}{QUERY_SUFFIX}"), None)
    } else {
        (format!("{ENDPOINT_BASE}{QUERY_SUFFIX}"), Some(email(trimmed)?))
    };
    let mut url = url::Url::parse(&base).expect("Gemini quota URL");
    {
        let mut pairs = url.query_pairs_mut();
        pairs
            .append_pair("query_signature", SIGNATURE)
            .append_pair("variables", &variables);
        if let Some(addr) = authuser {
            pairs.append_pair("authuser", &addr);
        }
    }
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

    #[test]
    fn request_url_uses_u_prefix_and_include_usage_limits() {
        let default_url = request_url("0").unwrap();
        assert!(!default_url.path().contains("/u/"));
        assert!(!default_url.query_pairs().any(|(k, _)| k == "authuser"));
        let vars: Value = serde_json::from_str(
            &default_url
                .query_pairs()
                .find(|(k, _)| k == "variables")
                .unwrap()
                .1,
        )
        .unwrap();
        assert_eq!(vars["includeUsageLimits"], json!(true));

        let second = request_url("2").unwrap();
        assert!(second.path().starts_with("/u/2/"));
        assert!(!second.query_pairs().any(|(k, _)| k == "authuser"));
    }

    #[test]
    fn nested_defer_chunk_is_preferred_over_earlier_viewer_entry() {
        let response = json!([
            {"data":{"viewer":{}}},
            {"data":{"viewer":{"if_can_see_usage_limits":{"rpcs":{"getUsageInfo":{"pools":[
                {"poolType":"GXU_FIVE_HOURLY","percentageUsed":0.0},
                {"poolType":"GXU_WEEKLY","percentageUsed":1.2,"gxu":{"windowRefreshesAt":"2027-02-01T00:00:00Z"}}
            ]}}}}}}
        ]);
        let windows = decode(&format!(")]}}'\n{response}")).unwrap();
        assert_eq!(windows.len(), 2);
        assert_eq!(windows[0].remaining, 100.0);
        assert_eq!(windows[0].seconds, Some(18_000));
        assert_eq!(windows[1].remaining, 0.0);
        assert_eq!(windows[1].seconds, Some(604_800));
    }

    #[test]
    fn null_containers_and_usage_errors_map_codes_7_and_16() {
        let denied_container = json!([{
            "data":{"viewer":{"if_can_see_usage_limits":null}},
            "errors":[{"path":["viewer","if_can_see_usage_limits"],"extensions":{"status":{"code":7}}}]
        }]);
        assert_eq!(decode(&denied_container.to_string()).unwrap_err(), PERMISSION_ERROR);

        let expired_container = json!([{
            "data":{"viewer":{"if_can_see_usage_limits":null}},
            "errors":[{"path":["viewer","if_can_see_usage_limits"],"extensions":{"status":{"code":16}}}]
        }]);
        assert_eq!(decode(&expired_container.to_string()).unwrap_err(), LOGIN_ERROR);

        let denied_nested = json!([{
            "data":{"viewer":{"if_can_see_usage_limits":{"rpcs":{"getUsageInfo":null}}}},
            "errors":[{"path":["viewer","if_can_see_usage_limits","rpcs","getUsageInfo"],"extensions":{"status":{"code":7}}}]
        }]);
        assert_eq!(decode(&denied_nested.to_string()).unwrap_err(), PERMISSION_ERROR);

        let expired_legacy = json!([{
            "data":{"viewer":{"rpcs":{"getUsageInfo":null}}},
            "errors":[{"path":["viewer","rpcs","getUsageInfo"],"extensions":{"status":{"code":16}}}]
        }]);
        assert_eq!(decode(&expired_legacy.to_string()).unwrap_err(), LOGIN_ERROR);
    }

    #[test]
    fn empty_pools_and_html_responses_return_distinct_errors() {
        let empty = json!([{"data":{"viewer":{"if_can_see_usage_limits":{"rpcs":{"getUsageInfo":{"pools":[]}}}}}}]);
        assert!(decode(&empty.to_string()).unwrap_err().contains("暂未提供"));
        assert_eq!(decode("<html><body>Sign in</body></html>").unwrap_err(), LOGIN_ERROR);
    }
}
