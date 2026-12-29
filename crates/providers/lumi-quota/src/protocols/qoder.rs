use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::reset;
use crate::{
    api_providers::request_status,
    provider::{number, snapshot},
};

const LOGIN_ERROR: &str = "Qoder 登录已失效，请重新复制浏览器 Cookie";
const ACCENT: [u8; 3] = [139, 92, 246];
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

fn origin_for_region(endpoint: Option<&str>) -> Result<&'static str, String> {
    match endpoint.map(str::trim).unwrap_or("").to_ascii_lowercase().as_str() {
        "" | "global" | "qoder.com" => Ok("https://qoder.com"),
        "cn" | "qoder.com.cn" => Ok("https://qoder.com.cn"),
        _ => Err("Qoder 地区仅支持 global（qoder.com）或 cn（qoder.com.cn）".into()),
    }
}

fn cookie_header(raw: &str) -> Result<&str, String> {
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
        return Err("请粘贴有效的 Qoder Cookie 请求头".into());
    }
    Ok(raw)
}

fn field<'a>(obj: &'a Value, camel: &str, snake: &str) -> &'a Value {
    let v = &obj[camel];
    if v.is_null() { &obj[snake] } else { v }
}

fn parse_summary(summary: &Value) -> Result<(f64, f64), String> {
    if !summary.is_object() {
        return Err("Qoder 额度明细格式无效".into());
    }
    let used = number(field(summary, "usedValue", "used_value"))
        .ok_or("Qoder 响应缺少 usedValue")?;
    let total = number(field(summary, "limitValue", "limit_value"))
        .ok_or("Qoder 响应缺少 limitValue")?;
    Ok((used, total))
}

fn decode_member(source: &QuotaSource, value: &Value) -> Result<(Vec<QuotaSnapshot>, f64), String> {
    let total_quota = field(value, "totalQuota", "total_quota");
    let base_summary = field(total_quota, "quotaSummary", "quota_summary");
    let (mut used, mut total) = parse_summary(base_summary)?;

    let shared_quota = field(value, "sharedQuota", "shared_quota");
    if shared_quota.is_object() {
        let shared_summary = field(shared_quota, "quotaSummary", "quota_summary");
        if shared_summary.is_object() {
            let (su, st) = parse_summary(shared_summary)?;
            used += su;
            total += st;
        }
    }
    let reset_at = super::timestamp(reset(field(value, "nextResetAt", "next_reset_at")));
    let items = if total > 0.0 {
        vec![snapshot(
            source,
            "大模型积分",
            used,
            total,
            "积分",
            reset_at,
            Some(ACCENT),
        )]
    } else {
        Vec::new()
    };
    Ok((items, total))
}

fn decode_org_presentation(source: &QuotaSource, value: &Value) -> Option<QuotaSnapshot> {
    if value["displayMode"].as_str() != Some("qoder") {
        return None;
    }
    let usage = &value["qoderUsage"];
    let user_type = usage["userType"].as_str()?;
    if !matches!(user_type, "teams" | "enterprise") {
        return None;
    }
    let org = &usage["orgResourcePackage"];
    if org["available"].as_bool() == Some(false) {
        return None;
    }
    let total = number(&org["cap"]).filter(|t| *t > 0.0)?;
    let used = match number(&org["remaining"]) {
        Some(rem) => (total - rem).max(0.0),
        None if usage["isQuotaExceeded"].as_bool() == Some(true) => total,
        None => number(&org["used"])?,
    };
    let reset_at = super::timestamp(
        reset(&usage["refreshAt"]).or_else(|| reset(&usage["expiresAt"])),
    );
    Some(snapshot(
        source,
        "团队共享积分",
        used,
        total,
        "积分",
        reset_at,
        Some(ACCENT),
    ))
}

fn is_login_redirect(location: Option<&str>) -> bool {
    let Some(loc) = location else {
        return false;
    };
    let lower = loc.to_ascii_lowercase();
    lower.contains("/login") || lower.contains("/signin")
}

pub(crate) fn query(
    source: &QuotaSource,
    raw_cookie: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let origin = origin_for_region(source.endpoint.as_deref())?;
    let cookie = cookie_header(raw_cookie)?;
    let referer = format!("{origin}/account/usage");
    let headers = [
        ("Cookie", cookie),
        ("Accept", "application/json, text/plain, */*"),
        ("User-Agent", USER_AGENT),
        ("Origin", origin),
        ("Referer", &referer),
        ("X-Requested-With", "XMLHttpRequest"),
        ("Bx-V", "2.5.35"),
    ];
    let url = Url::parse(&format!("{origin}/api/v2/me/usages/big_model_credits"))
        .expect("valid Qoder URL");
    let resp = request_status(&url, None, &headers, cancelled)?;
    match resp.status {
        200..=299 => {}
        300..=399 if is_login_redirect(resp.location.as_deref()) => {
            return Err(LOGIN_ERROR.into());
        }
        401 | 403 => return Err(LOGIN_ERROR.into()),
        429 => return Err("Qoder 请求频率受限，请稍后重试".into()),
        500..=599 => return Err("Qoder 服务暂不可用".into()),
        _ => return Err("Qoder 额度请求失败".into()),
    }
    let root: Value = serde_json::from_slice(&resp.body).map_err(|_| "Qoder 返回的 JSON 无效")?;
    let (mut items, plan_total) = decode_member(source, &root)?;
    if plan_total > 0.0 && !items.is_empty() {
        return Ok(items);
    }

    // 个人总额为 0 时，尝试读取企业/团队共享积分作为补充。
    let pres_url = Url::parse(&format!("{origin}/sash/api/v2/me/usage")).expect("valid Qoder URL");
    if let Ok(pres_resp) = request_status(&pres_url, None, &headers, cancelled)
        && (200..=299).contains(&pres_resp.status)
        && let Ok(pres) = serde_json::from_slice::<Value>(&pres_resp.body)
    {
        if pres["displayMode"].as_str() == Some("enterprise") {
            let shared_url = Url::parse(&format!(
                "{origin}/api/v1/me/organization-shared-usages/big_model_credits"
            ))
            .expect("valid Qoder URL");
            if let Ok(shared_resp) = request_status(&shared_url, None, &headers, cancelled)
                && (200..=299).contains(&shared_resp.status)
                && let Ok(shared_json) = serde_json::from_slice::<Value>(&shared_resp.body)
                && let Some(summary) = shared_json.pointer("/shared_quota/quota_summary")
                && let Ok((used, total)) = parse_summary(summary)
                && total > 0.0
            {
                let mut reset_at = None;
                let plan_url =
                    Url::parse(&format!("{origin}/api/v1/me/userplan")).expect("valid Qoder URL");
                if let Ok(plan_resp) = request_status(&plan_url, None, &headers, cancelled)
                    && (200..=299).contains(&plan_resp.status)
                    && let Ok(plan_json) = serde_json::from_slice::<Value>(&plan_resp.body)
                {
                    reset_at = super::timestamp(
                        reset(&plan_json["next_refresh_date"])
                            .or_else(|| reset(&plan_json["end_date"])),
                    );
                }
                items.push(snapshot(
                    source,
                    "企业共享积分",
                    used,
                    total,
                    "积分",
                    reset_at,
                    Some(ACCENT),
                ));
                return Ok(items);
            }
        } else if let Some(org_snap) = decode_org_presentation(source, &pres) {
            items.push(org_snap);
            return Ok(items);
        }
    }

    Err("Qoder 当前账号暂无可显示的大模型积分".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "qoder".into(),
            account_label: "Qoder".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn decodes_camel_and_snake_case_with_shared_quota() {
        let camel = json!({
            "totalQuota": {"quotaSummary": {"usedValue": 100, "limitValue": 500}},
            "sharedQuota": {"quotaSummary": {"usedValue": 20, "limitValue": 100}},
            "nextResetAt": "2027-02-01T00:00:00Z"
        });
        let (items, total) = decode_member(&source(), &camel).unwrap();
        assert_eq!(total, 600.0);
        assert_eq!((items[0].used, items[0].limit), (120.0, 600.0));

        let snake = json!({
            "total_quota": {"quota_summary": {"used_value": 50, "limit_value": 200}},
            "next_reset_at": 1_800_000_000i64
        });
        let (items, total) = decode_member(&source(), &snake).unwrap();
        assert_eq!(total, 200.0);
        assert_eq!((items[0].used, items[0].limit), (50.0, 200.0));
    }

    #[test]
    fn decodes_org_presentation_and_detects_login_redirect() {
        let org = json!({
            "displayMode": "qoder",
            "qoderUsage": {
                "userType": "teams",
                "usageType": "credits",
                "orgResourcePackage": {"available": true, "used": 40, "cap": 100, "remaining": 60}
            }
        });
        let snap = decode_org_presentation(&source(), &org).unwrap();
        assert_eq!((snap.used, snap.limit), (40.0, 100.0));
        assert!(is_login_redirect(Some("https://qoder.com/login?next=/usage")));
        assert!(!is_login_redirect(Some("https://qoder.com/account/usage")));
    }
}
