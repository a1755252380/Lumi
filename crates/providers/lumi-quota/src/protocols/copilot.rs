use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::{Window, balance};
use crate::{
    api_providers::{request_status, valid_token},
    provider::{number, snapshot},
};

const DEFAULT_API_HOST: &str = "api.github.com";
const ACCENT: [u8; 3] = [36, 41, 47];

fn usage_url(enterprise_host: Option<&str>) -> Result<Url, String> {
    let raw = enterprise_host.map(str::trim).unwrap_or("");
    let api_host = if raw.is_empty() {
        DEFAULT_API_HOST.to_owned()
    } else {
        let stripped = raw
            .strip_prefix("https://")
            .unwrap_or(raw)
            .trim_end_matches('/');
        if stripped.is_empty()
            || stripped.contains('/')
            || stripped.contains('?')
            || stripped.contains('#')
            || stripped.contains('@')
            || stripped.chars().any(char::is_whitespace)
            || !stripped
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
        {
            return Err("GitHub Copilot 企业域名格式无效".into());
        }
        if stripped.to_ascii_lowercase().starts_with("api.") {
            stripped.to_owned()
        } else {
            format!("api.{stripped}")
        }
    };
    Url::parse(&format!("https://{api_host}/copilot_internal/user"))
        .map_err(|_| "GitHub Copilot 接口地址无效".into())
}

fn parse_reset_date(value: &Value) -> Option<i64> {
    let raw = value.as_str()?.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(dt) = chrono::DateTime::parse_from_rfc3339(raw) {
        return Some(dt.timestamp());
    }
    if let Ok(date) = chrono::NaiveDate::parse_from_str(raw, "%Y-%m-%d") {
        return date
            .and_hms_opt(0, 0, 0)
            .map(|dt| dt.and_utc().timestamp());
    }
    None
}

struct QuotaBucket {
    entitlement: Option<f64>,
    remaining: Option<f64>,
    credits_used: Option<f64>,
    percent_remaining: Option<f64>,
    unlimited: bool,
    has_overage: bool,
}

impl QuotaBucket {
    fn from_value(v: &Value) -> Option<Self> {
        if !v.is_object() {
            return None;
        }
        let entitlement = number(&v["entitlement"]);
        let remaining = number(&v["remaining"]);
        let credits_used = number(&v["credits_used"]);
        let unlimited = v["unlimited"].as_bool().unwrap_or(false);
        let has_overage = number(&v["overage_count"]).is_some_and(|n| n > 0.0);
        let percent_remaining = if unlimited {
            Some(100.0)
        } else if let Some(p) = number(&v["percent_remaining"]) {
            Some(p)
        } else if let (Some(e), Some(r)) = (entitlement, remaining)
            && e > 0.0
        {
            Some((r / e) * 100.0)
        } else {
            None
        };
        Some(Self {
            entitlement,
            remaining,
            credits_used,
            percent_remaining,
            unlimited,
            has_overage,
        })
    }

    fn is_placeholder(&self) -> bool {
        if self.unlimited {
            return false;
        }
        if self.entitlement.is_none()
            && self.remaining.is_none()
            && self.percent_remaining.is_none()
        {
            return true;
        }
        self.entitlement == Some(0.0) && self.remaining == Some(0.0)
    }

    fn has_contradictory_zero_usage(&self) -> bool {
        self.has_overage
            && self.credits_used == Some(0.0)
            && self.percent_remaining == Some(100.0)
            && self.entitlement.is_some_and(|e| e > 0.0)
            && self.remaining == self.entitlement
    }

    fn worth_keeping(&self) -> bool {
        !self.is_placeholder() || self.credits_used.is_some()
    }
}

fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    if value["access_type_sku"].as_str() == Some("subscription_ended") {
        return Err("GitHub Copilot 订阅已结束".into());
    }
    let snapshots = value["quota_snapshots"]
        .as_object()
        .ok_or("GitHub Copilot 响应缺少 quota_snapshots")?;
    let reset_ts = parse_reset_date(&value["quota_reset_date"]);
    let token_based_billing = value["token_based_billing"].as_bool().unwrap_or(false);

    let mut premium = snapshots
        .get("premium_interactions")
        .and_then(QuotaBucket::from_value)
        .filter(QuotaBucket::worth_keeping);
    let mut chat = snapshots
        .get("chat")
        .and_then(QuotaBucket::from_value)
        .filter(QuotaBucket::worth_keeping);

    if premium.is_none() || chat.is_none() {
        let mut fallback_premium = None;
        let mut fallback_chat = None;
        let mut first_usable = None;
        for (k, v) in snapshots {
            let Some(bucket) = QuotaBucket::from_value(v).filter(QuotaBucket::worth_keeping)
            else {
                continue;
            };
            let lower = k.to_ascii_lowercase();
            if first_usable.is_none() {
                first_usable = QuotaBucket::from_value(v);
            }
            if fallback_chat.is_none() && lower.contains("chat") {
                fallback_chat = Some(bucket);
            } else if fallback_premium.is_none()
                && (lower.contains("premium")
                    || lower.contains("completion")
                    || lower.contains("code"))
            {
                fallback_premium = Some(bucket);
            }
        }
        if premium.is_none() {
            premium = fallback_premium;
        }
        if chat.is_none() {
            chat = fallback_chat;
        }
        if premium.is_none() && chat.is_none() {
            chat = first_usable;
        }
    }

    let premium_unavailable = token_based_billing
        && premium
            .as_ref()
            .is_some_and(QuotaBucket::has_contradictory_zero_usage);
    let has_unlimited = premium.as_ref().is_some_and(|b| b.unlimited)
        || chat.as_ref().is_some_and(|b| b.unlimited);
    let credits_used = if premium_unavailable {
        None
    } else {
        premium
            .as_ref()
            .and_then(|b| b.credits_used)
            .or_else(|| chat.as_ref().and_then(|b| b.credits_used))
    };

    let mut items = Vec::new();
    let push_window = |items: &mut Vec<QuotaSnapshot>, label: &str, bucket: &QuotaBucket| {
        if bucket.unlimited || bucket.is_placeholder() {
            return;
        }
        if let Some(remaining) = bucket.percent_remaining {
            items.push(
                Window {
                    label: label.into(),
                    seconds: None,
                    remaining,
                    reset: reset_ts,
                }
                .into_snapshot(source, ACCENT),
            );
        }
    };
    if !premium_unavailable
        && let Some(bucket) = &premium
    {
        push_window(&mut items, "高级请求", bucket);
    }
    if let Some(bucket) = &chat {
        push_window(&mut items, "对话", bucket);
    }
    if let Some(used) = credits_used
        && (token_based_billing || has_unlimited || used > 0.0)
    {
        items.push(balance(source, "已用积分", used, "积分", reset_ts, ACCENT));
    }
    if items.is_empty() {
        if premium_unavailable {
            return Err("GitHub Copilot 按量计费当前无法确认剩余额度".into());
        }
        if has_unlimited {
            return Ok(vec![snapshot(
                source,
                "套餐状态",
                0.0,
                0.0,
                "无限额度",
                super::timestamp(reset_ts),
                Some(ACCENT),
            )]);
        }
        return Err("GitHub Copilot 未返回可显示的额度窗口".into());
    }
    Ok(items)
}

pub(crate) fn query(
    source: &QuotaSource,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    if !valid_token(key) {
        return Err("GitHub Copilot Token 格式无效".into());
    }
    let url = usage_url(source.endpoint.as_deref())?;
    let auth = format!("token {key}");
    let resp = request_status(
        &url,
        None,
        &[
            ("Authorization", &auth),
            ("Accept", "application/json"),
            ("Editor-Version", "vscode/1.96.2"),
            ("Editor-Plugin-Version", "copilot-chat/0.26.7"),
            ("User-Agent", "GitHubCopilotChat/0.26.7"),
            ("X-Github-Api-Version", "2025-04-01"),
        ],
        cancelled,
    )?;
    match resp.status {
        200 => {
            let value: Value = serde_json::from_slice(&resp.body)
                .map_err(|_| "GitHub Copilot 返回的 JSON 无效")?;
            decode(source, &value)
        }
        401 | 403 => Err("GitHub Copilot 授权无效或已撤回，请更新 Token".into()),
        404 => Err("GitHub Copilot 内部额度接口不可用".into()),
        429 => Err("GitHub Copilot 请求频率受限，请稍后重试".into()),
        500..=599 => Err("GitHub Copilot 服务暂不可用".into()),
        _ => Err("GitHub Copilot 额度请求失败".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "copilot".into(),
            account_label: "Copilot".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn enterprise_host_is_normalized_and_validated() {
        assert_eq!(
            usage_url(None).unwrap().as_str(),
            "https://api.github.com/copilot_internal/user"
        );
        assert_eq!(
            usage_url(Some("ghe.example.com")).unwrap().as_str(),
            "https://api.ghe.example.com/copilot_internal/user"
        );
        assert!(usage_url(Some("bad host/path")).is_err());
    }

    #[test]
    fn decodes_finite_windows_and_date_only_reset() {
        let payload = json!({
            "copilot_plan": "pro",
            "quota_reset_date": "2027-02-01",
            "quota_snapshots": {
                "premium_interactions": {"entitlement": 300, "remaining": 225, "percent_remaining": 75.0, "credits_used": 12.5},
                "chat": {"entitlement": 100, "remaining": 60, "percent_remaining": 60.0}
            }
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!((items[0].used, items[0].limit), (25.0, 100.0));
        assert_eq!(items[0].reset_at.as_deref(), Some("2027-02-01T00:00:00Z"));
        assert_eq!((items[1].used, items[1].limit), (40.0, 100.0));
        assert_eq!((items[2].used, items[2].unit.as_str()), (12.5, "积分"));
    }

    #[test]
    fn filters_placeholders_and_detects_subscription_ended() {
        let ended = json!({
            "access_type_sku": "subscription_ended",
            "quota_snapshots": {}
        });
        assert!(decode(&source(), &ended).unwrap_err().contains("已结束"));

        let unlimited = json!({
            "copilot_plan": "business",
            "quota_snapshots": {
                "chat": {"unlimited": true},
                "premium_interactions": {"entitlement": 0, "remaining": 0, "percent_remaining": 100}
            }
        });
        let items = decode(&source(), &unlimited).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].unit, "无限额度");
    }

    #[test]
    fn contradictory_token_billing_zero_usage_is_rejected() {
        let payload = json!({
            "token_based_billing": true,
            "quota_snapshots": {
                "premium_interactions": {
                    "entitlement": 300,
                    "remaining": 300,
                    "percent_remaining": 100,
                    "credits_used": 0,
                    "overage_count": 3
                }
            }
        });
        assert!(decode(&source(), &payload).is_err());
    }
}
