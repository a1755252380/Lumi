use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::balance;
use crate::{
    api_providers::request_status,
    provider::{number, snapshot},
};

const TOKEN_URL: &str = "https://api.trae.cn/cloudide/api/v3/common/GetUserToken";
const USAGE_URL: &str = "https://api.trae.cn/trae/api/v2/pay/user_current_entitlement_list";
const LOGIN_ERROR: &str = "Trae CN 登录已失效，请重新复制浏览器 Cookie";
const ACCENT: [u8; 3] = [16, 185, 129];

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
        return Err("请粘贴有效的 Trae CN Cookie 请求头".into());
    }
    Ok(raw)
}

fn check_session_payload(value: &Value) -> Result<(), String> {
    if value["code"].as_i64() == Some(1001)
        || value.pointer("/ResponseMetadata/Error/Code").and_then(Value::as_str)
            == Some("Unauthorized")
    {
        return Err(LOGIN_ERROR.into());
    }
    Ok(())
}

fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    check_session_payload(value)?;
    if value["is_credits_billing"].as_bool() != Some(true) {
        return Err("Trae CN 额度响应格式已变化".into());
    }
    let summary = &value["usage_summary"];
    let total = number(&summary["total_amount"]).ok_or("Trae CN 响应缺少总额度")?;
    let used = number(&summary["consumed_amount"]).ok_or("Trae CN 响应缺少已用额度")?;
    let item = if total > 0.0 {
        snapshot(source, "积分", used, total, "积分", None, Some(ACCENT))
    } else {
        balance(
            source,
            "积分余额",
            (total - used).max(0.0),
            "积分",
            None,
            ACCENT,
        )
    };
    Ok(vec![item])
}

pub(crate) fn query(
    source: &QuotaSource,
    raw_cookie: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let cookie = cookie_header(raw_cookie)?;
    let base_headers = [
        ("Cookie", cookie),
        ("Origin", "https://www.trae.cn"),
        ("Referer", "https://www.trae.cn/"),
        ("Content-Type", "application/json"),
    ];
    let token_url = Url::parse(TOKEN_URL).expect("valid Trae token URL");
    let token_resp = request_status(&token_url, Some(b"{}"), &base_headers, cancelled)?;
    let token_json: Value = match token_resp.status {
        200 => serde_json::from_slice(&token_resp.body)
            .map_err(|_| "Trae CN 登录响应格式无效")?,
        300..=399 | 401 | 403 => return Err(LOGIN_ERROR.into()),
        429 => return Err("Trae CN 请求频率受限，请稍后重试".into()),
        500..=599 => return Err("Trae CN 服务暂不可用".into()),
        _ => return Err("Trae CN 获取登录令牌失败".into()),
    };
    check_session_payload(&token_json)?;
    let token = token_json
        .pointer("/Result/Token")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .ok_or("Trae CN 未返回有效的会话令牌")?;

    let auth = format!("Cloud-IDE-JWT {token}");
    let usage_headers = [
        ("Cookie", cookie),
        ("Origin", "https://www.trae.cn"),
        ("Referer", "https://www.trae.cn/"),
        ("Content-Type", "application/json"),
        ("Authorization", &auth),
    ];
    let usage_url = Url::parse(USAGE_URL).expect("valid Trae usage URL");
    let usage_resp = request_status(
        &usage_url,
        Some(br#"{"require_usage":true,"full_data":true}"#),
        &usage_headers,
        cancelled,
    )?;
    match usage_resp.status {
        200 => {
            let value: Value = serde_json::from_slice(&usage_resp.body)
                .map_err(|_| "Trae CN 额度响应格式无效")?;
            decode(source, &value)
        }
        300..=399 | 401 | 403 => Err(LOGIN_ERROR.into()),
        429 => Err("Trae CN 请求频率受限，请稍后重试".into()),
        500..=599 => Err("Trae CN 服务暂不可用".into()),
        _ => Err("Trae CN 额度请求失败".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "trae_cn".into(),
            account_label: "Trae CN".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn decodes_credits_summary_and_rejects_auth_errors() {
        let payload = json!({
            "is_credits_billing": true,
            "usage_summary": {"total_amount": 600.0, "consumed_amount": 150.5}
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].used, items[0].limit, items[0].unit.as_str()), (150.5, 600.0, "积分"));

        assert_eq!(decode(&source(), &json!({"code": 1001})).unwrap_err(), LOGIN_ERROR);
        assert_eq!(
            check_session_payload(&json!({"ResponseMetadata": {"Error": {"Code": "Unauthorized"}}})).unwrap_err(),
            LOGIN_ERROR
        );
    }
}
