use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use crate::{
    api_providers::{request_status, valid_token},
    provider::snapshot,
};

const CN_ENDPOINT: &str = "https://token-plan-cn.xiaomimimo.com/v1/platform/token_plan";
const SGP_ENDPOINT: &str = "https://token-plan-sgp.xiaomimimo.com/v1/platform/token_plan";
const ACCENT: [u8; 3] = [255, 105, 0];

fn endpoint_for_region(region: Option<&str>) -> Result<&'static str, String> {
    match region.map(str::trim).unwrap_or("") {
        "" | "cn" => Ok(CN_ENDPOINT),
        "sgp" => Ok(SGP_ENDPOINT),
        _ => Err("小米 MiMo 地区仅支持 cn 或 sgp".into()),
    }
}

fn parse_utc_timestamp(value: &Value) -> Result<Option<i64>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let raw = value
        .as_str()
        .ok_or("小米 MiMo 周期时间格式无效")?;
    let naive = chrono::NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S")
        .map_err(|_| "小米 MiMo 周期时间格式无效")?;
    let formatted = naive.format("%Y-%m-%d %H:%M:%S").to_string();
    if formatted != raw {
        return Err("小米 MiMo 周期时间格式无效".into());
    }
    Ok(Some(naive.and_utc().timestamp()))
}

fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    if value["object"].as_str() != Some("token_plan") {
        return Err("小米 MiMo 返回了无法识别的响应格式".into());
    }
    let quota = value["quota"]
        .as_object()
        .ok_or("小米 MiMo 响应缺少 quota 字段")?;
    let count = |key: &str| -> Result<u64, String> {
        quota
            .get(key)
            .and_then(Value::as_u64)
            .ok_or_else(|| "小米 MiMo 额度数值无效".into())
    };
    let total = count("total_credits")?;
    let used = count("used_credits")?;
    let remaining = count("remaining_credits")?;
    if remaining != total.saturating_sub(used) {
        return Err("小米 MiMo 额度明细校验不一致".into());
    }
    if total == 0 {
        return Err("小米 MiMo 当前套餐没有可用额度".into());
    }
    let period = value["period"]
        .as_object()
        .ok_or("小米 MiMo 响应缺少 period 字段")?;
    let start = parse_utc_timestamp(period.get("start_at").unwrap_or(&Value::Null))?;
    let end = parse_utc_timestamp(period.get("end_at").unwrap_or(&Value::Null))?;
    if let (Some(s), Some(e)) = (start, end)
        && e <= s
    {
        return Err("小米 MiMo 周期起止时间无效".into());
    }
    let seconds = start.zip(end).map(|(s, e)| e - s);
    let reset_at = super::timestamp(end);
    let label = match value["plan_code"].as_str().map(str::trim) {
        Some(code) if !code.is_empty() && code.len() <= 32 => format!("Token Plan · {code}"),
        _ => "Token Plan".into(),
    };
    let mut item = snapshot(
        source,
        &label,
        used as f64,
        total as f64,
        "积分",
        reset_at,
        Some(ACCENT),
    );
    item.window_seconds = seconds;
    Ok(vec![item])
}

pub(crate) fn query(
    source: &QuotaSource,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    if !valid_token(key) {
        return Err("小米 MiMo API Key 格式无效".into());
    }
    // 严格按用户所选地区发送密钥，禁止自动跨区域重试。
    let url = Url::parse(endpoint_for_region(source.endpoint.as_deref())?)
        .expect("valid MiMo URL");
    let bearer = format!("Bearer {key}");
    let resp = request_status(&url, None, &[("Authorization", &bearer)], cancelled)?;
    match resp.status {
        200 => {
            let value: Value = serde_json::from_slice(&resp.body)
                .map_err(|_| "小米 MiMo 返回的 JSON 无效")?;
            decode(source, &value)
        }
        401 => Err("小米 MiMo 密钥无效或已过期，请检查设置".into()),
        403 => Err("小米 MiMo 密钥无权查询额度，请检查所选地区与权限".into()),
        429 => Err("小米 MiMo 请求频率受限，请稍后重试".into()),
        500..=599 => Err("小米 MiMo 服务暂不可用".into()),
        _ => Err("小米 MiMo 额度请求失败".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "mimo".into(),
            account_label: "MiMo".into(),
            endpoint: Some("cn".into()),
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn region_routing_rejects_unknown_region() {
        assert_eq!(endpoint_for_region(None).unwrap(), CN_ENDPOINT);
        assert_eq!(endpoint_for_region(Some("cn")).unwrap(), CN_ENDPOINT);
        assert_eq!(endpoint_for_region(Some("sgp")).unwrap(), SGP_ENDPOINT);
        assert!(endpoint_for_region(Some("us")).is_err());
    }

    #[test]
    fn decodes_valid_token_plan_and_period_duration() {
        let payload = json!({
            "object": "token_plan",
            "plan_code": "pro",
            "quota": {"total_credits": 1000, "used_credits": 250, "remaining_credits": 750},
            "period": {"start_at": "2026-12-01 00:00:00", "end_at": "2026-12-08 00:00:00"}
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].used, items[0].limit), (250.0, 1000.0));
        assert_eq!(items[0].window_seconds, Some(604_800));
        assert_eq!(items[0].reset_at.as_deref(), Some("2026-12-08T00:00:00Z"));
    }

    #[test]
    fn handles_overage_and_rejects_zero_or_mismatched_counts() {
        let overage = json!({
            "object": "token_plan",
            "quota": {"total_credits": 100, "used_credits": 120, "remaining_credits": 0},
            "period": {"start_at": null, "end_at": null}
        });
        let items = decode(&source(), &overage).unwrap();
        assert_eq!((items[0].used, items[0].limit), (120.0, 100.0));
        assert_eq!(items[0].status, lumi_core::event::QuotaStatus::Exhausted);

        let zero = json!({
            "object": "token_plan",
            "quota": {"total_credits": 0, "used_credits": 0, "remaining_credits": 0},
            "period": {}
        });
        assert!(decode(&source(), &zero).is_err());

        let mismatch = json!({
            "object": "token_plan",
            "quota": {"total_credits": 100, "used_credits": 20, "remaining_credits": 50},
            "period": {}
        });
        assert!(decode(&source(), &mismatch).is_err());
    }
}
