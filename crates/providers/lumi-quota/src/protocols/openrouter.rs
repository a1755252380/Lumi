use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use crate::{
    api_providers::{get_json, valid_token},
    provider::{number, snapshot},
};

use super::balance;

pub(crate) const BASE: &str = "https://openrouter.ai/api/v1/";

pub(crate) fn query(
    source: &QuotaSource,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    if !valid_token(key) {
        return Err("OpenRouter API Key 格式无效".into());
    }
    let base = Url::parse(BASE).expect("valid OpenRouter API base");
    let bearer = format!("Bearer {key}");
    let headers = [("Authorization", bearer.as_str())];
    let mut items = Vec::new();
    let mut partial_errors = Vec::new();
    let mut first_error = None;
    for (path, label, decode) in [
        (
            "key",
            "密钥额度",
            key_quota as fn(&QuotaSource, &Value) -> Option<QuotaSnapshot>,
        ),
        ("credits", "账户余额", credits),
    ] {
        if cancelled() {
            return Ok(Vec::new());
        }
        let url = base.join(path).expect("valid OpenRouter API route");
        match get_json(&url, &headers, cancelled) {
            Ok(response) => items.extend(decode(source, &response["data"])),
            Err(error) => {
                first_error.get_or_insert_with(|| error.to_owned());
                partial_errors.push(format!("OpenRouter {label}查询失败：{error}"));
            }
        }
    }
    if items.is_empty() {
        return Err(first_error.unwrap_or_else(|| "OpenRouter 未返回可用额度或余额".into()));
    }
    for msg in partial_errors {
        items.push(crate::provider::error(source, &msg));
    }
    Ok(items)
}

fn key_quota(source: &QuotaSource, data: &Value) -> Option<QuotaSnapshot> {
    let limit = number(&data["limit"]);
    let remaining = number(&data["limit_remaining"]);
    let period = match data["limit_reset"].as_str() {
        Some("daily") => Some(("每日密钥额度", 86_400)),
        Some("weekly") => Some(("每周密钥额度", 604_800)),
        Some("monthly") => Some(("每月密钥额度", 2_592_000)),
        _ => None,
    };
    let label = period.map_or("密钥额度", |(label, _)| label);
    let used = match limit {
        Some(limit) if limit > 0.0 => limit - remaining?.min(limit),
        Some(_) => {
            return Some(balance(
                source,
                label,
                remaining.unwrap_or(0.0),
                "USD",
                None,
                [101, 116, 139],
            ));
        }
        None if !data.is_object() || !data.get("limit").is_some_and(Value::is_null) => return None,
        None => {
            let used = number(&data["usage"])?;
            return Some(snapshot(
                source,
                "密钥累计用量",
                used,
                0.0,
                "USD",
                None,
                None,
            ));
        }
    };
    let mut item = snapshot(source, label, used, limit?, "USD", None, None);
    item.window_seconds = period.map(|(_, seconds)| seconds);
    Some(item)
}

fn credits(source: &QuotaSource, data: &Value) -> Option<QuotaSnapshot> {
    let remaining = (number(&data["total_credits"])? - number(&data["total_usage"])?).max(0.0);
    Some(balance(
        source,
        "账户余额",
        remaining,
        "USD",
        None,
        [101, 116, 139],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "openrouter".into(),
            account_label: "OpenRouter".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn preserves_key_quota_and_account_balance_as_distinct_amounts() {
        let source = source();
        let key = key_quota(
            &source,
            &json!({"limit": 20, "limit_remaining": 7, "usage": 100, "limit_reset": "weekly"}),
        )
        .unwrap();
        assert_eq!(
            (key.used, key.limit, key.window_seconds),
            (13.0, 20.0, Some(604_800))
        );
        let account = credits(&source, &json!({"total_credits": 100, "total_usage": 90})).unwrap();
        assert_eq!((account.used, account.limit), (10.0, 0.0));
    }

    #[test]
    fn unlimited_key_can_report_usage_without_a_cap() {
        let source = source();
        let key = key_quota(&source, &json!({"limit": null, "usage": 12})).unwrap();
        assert_eq!((key.used, key.limit), (12.0, 0.0));
        assert!(key_quota(&source, &json!({"limit": 20, "usage": 12})).is_none());
    }

    #[test]
    fn credits_clamp_negative_and_mark_zero_exhausted() {
        let source = source();
        let negative = credits(&source, &json!({"total_credits": 10, "total_usage": 15})).unwrap();
        assert_eq!(negative.used, 0.0);
        assert_eq!(negative.status, lumi_core::event::QuotaStatus::Exhausted);
        let zero = credits(&source, &json!({"total_credits": 10, "total_usage": 10})).unwrap();
        assert_eq!(zero.used, 0.0);
        assert_eq!(zero.status, lumi_core::event::QuotaStatus::Exhausted);
    }
}
