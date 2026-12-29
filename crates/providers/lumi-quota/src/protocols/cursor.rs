use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::{Window, reset};
use crate::{
    api_providers::request_status,
    provider::{number, snapshot},
};

const ENDPOINT: &str = "https://cursor.com/api/usage-summary";
const LOGIN_ERROR: &str = "Cursor 登录已失效，请重新复制浏览器 Cookie";
const ACCENT: [u8; 3] = [31, 41, 55];
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/143.0.0.0 Safari/537.36";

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
        return Err("请粘贴有效的 Cursor Cookie 请求头".into());
    }
    Ok(raw)
}

fn cents_pair(value: &Value) -> Option<(f64, f64)> {
    let used = number(&value["used"])?;
    let limit = number(&value["limit"])?;
    Some((used / 100.0, limit / 100.0))
}

fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    let reset_ts = reset(&value["billingCycleEnd"]);
    let reset_str = super::timestamp(reset_ts);
    let plan = &value["individualUsage"]["plan"];
    let overall = &value["individualUsage"]["overall"];
    let pooled = &value["teamUsage"]["pooled"];

    let mut items = Vec::new();
    let auto_pct = number(&plan["autoPercentUsed"]).map(|v| v.clamp(0.0, 100.0));
    let api_pct = number(&plan["apiPercentUsed"]).map(|v| v.clamp(0.0, 100.0));
    let total_pct = number(&plan["totalPercentUsed"]).map(|v| v.clamp(0.0, 100.0));

    if let Some(pct) = total_pct.or_else(|| match (auto_pct, api_pct) {
        (Some(a), Some(b)) => Some((a + b) / 2.0),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }) {
        items.push(
            Window {
                label: "套餐额度".into(),
                seconds: None,
                remaining: (100.0 - pct).clamp(0.0, 100.0),
                reset: reset_ts,
            }
            .into_snapshot(source, ACCENT),
        );
        if let (Some(a), Some(b)) = (auto_pct, api_pct) {
            items.push(
                Window {
                    label: "Auto".into(),
                    seconds: None,
                    remaining: (100.0 - a).clamp(0.0, 100.0),
                    reset: reset_ts,
                }
                .into_snapshot(source, ACCENT),
            );
            items.push(
                Window {
                    label: "API".into(),
                    seconds: None,
                    remaining: (100.0 - b).clamp(0.0, 100.0),
                    reset: reset_ts,
                }
                .into_snapshot(source, ACCENT),
            );
        }
    } else if let Some((used, limit)) = cents_pair(plan)
        .filter(|(_, l)| *l > 0.0)
        .or_else(|| cents_pair(overall).filter(|(_, l)| *l > 0.0))
        .or_else(|| cents_pair(pooled).filter(|(_, l)| *l > 0.0))
    {
        items.push(snapshot(
            source,
            "套餐额度",
            used,
            limit,
            "USD",
            reset_str.clone(),
            Some(ACCENT),
        ));
    }

    let on_demand = &value["individualUsage"]["onDemand"];
    if on_demand["enabled"].as_bool() == Some(true) {
        let used = number(&on_demand["used"]).unwrap_or(0.0) / 100.0;
        let limit = number(&on_demand["limit"]).map(|l| l / 100.0).unwrap_or(0.0);
        if used > 0.0 || limit > 0.0 {
            items.push(snapshot(
                source,
                "按量支出",
                used,
                limit,
                "USD",
                reset_str,
                Some(ACCENT),
            ));
        }
    }

    if items.is_empty() {
        return Err("Cursor 未返回可显示的套餐或按量额度".into());
    }
    Ok(items)
}

pub(crate) fn query(
    source: &QuotaSource,
    raw_cookie: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let cookie = cookie_header(raw_cookie)?;
    let url = Url::parse(ENDPOINT).expect("valid Cursor URL");
    let resp = request_status(
        &url,
        None,
        &[
            ("Cookie", cookie),
            ("Origin", "https://cursor.com"),
            ("Referer", "https://cursor.com/dashboard"),
            ("User-Agent", USER_AGENT),
        ],
        cancelled,
    )?;
    match resp.status {
        200 => {
            if resp.body.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'<') {
                return Err(LOGIN_ERROR.into());
            }
            let value: Value =
                serde_json::from_slice(&resp.body).map_err(|_| "Cursor 返回的 JSON 无效")?;
            decode(source, &value)
        }
        300..=399 | 401 | 403 => Err(LOGIN_ERROR.into()),
        429 => Err("Cursor 请求频率受限，请稍后重试".into()),
        500..=599 => Err("Cursor 服务暂不可用".into()),
        _ => Err("Cursor 额度请求失败".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "cursor".into(),
            account_label: "Cursor".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn decodes_percent_plan_and_on_demand_usage() {
        let payload = json!({
            "billingCycleEnd": "2027-02-01T00:00:00Z",
            "individualUsage": {
                "plan": {"totalPercentUsed": 45.0, "autoPercentUsed": 30.0, "apiPercentUsed": 60.0},
                "onDemand": {"enabled": true, "used": 250, "limit": 1000}
            }
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!((items[0].used, items[0].limit), (45.0, 100.0));
        assert_eq!((items[3].used, items[3].limit, items[3].unit.as_str()), (2.5, 10.0, "USD"));
    }

    #[test]
    fn falls_back_to_overall_or_pooled_cents_limits() {
        let payload = json!({
            "individualUsage": {"overall": {"used": 7384, "limit": 10000}}
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].used, items[0].limit, items[0].unit.as_str()), (73.84, 100.0, "USD"));
    }
}
