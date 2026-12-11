use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::{balance, timestamp};
use crate::{
    api_providers::get_json,
    provider::{error, snapshot},
};

const ACCENT: [u8; 3] = [75, 175, 133];

struct Amount {
    label: String,
    unit: String,
    remaining: Option<f64>,
    limit: Option<f64>,
    used: Option<f64>,
    unlimited: bool,
    expires: Option<i64>,
}

fn amount(
    label: &str,
    unit: &str,
    remaining: Option<f64>,
    limit: Option<f64>,
    used: Option<f64>,
    unlimited: bool,
) -> Amount {
    Amount {
        label: label.into(),
        unit: unit.into(),
        remaining,
        limit,
        used,
        unlimited,
        expires: None,
    }
}

fn with_expiry(mut amounts: Vec<Amount>, expires: Option<i64>) -> Vec<Amount> {
    for amount in &mut amounts {
        amount.expires = amount.expires.or(expires);
    }
    amounts
}

fn validate_unit(unit: &str) -> Result<(), String> {
    if unit.trim().is_empty() || unit.chars().count() > 12 || unit.chars().any(char::is_control) {
        return Err("站点返回了无效额度单位".into());
    }
    Ok(())
}

impl Amount {
    fn into_snapshot(self, source: &QuotaSource) -> QuotaSnapshot {
        match (self.limit, self.used, self.remaining, self.unlimited) {
            (Some(limit), Some(used), _, _) if limit > 0.0 => snapshot(
                source,
                &self.label,
                used,
                limit,
                &self.unit,
                timestamp(self.expires),
                Some(ACCENT),
            ),
            (_, _, Some(remaining), _) => balance(
                source,
                &self.label,
                remaining,
                &self.unit,
                self.expires,
                ACCENT,
            ),
            (_, used, _, true) => snapshot(
                source,
                &format!("{} · 不限额", self.label),
                used.unwrap_or_default(),
                0.0,
                &self.unit,
                timestamp(self.expires),
                Some(ACCENT),
            ),
            (_, Some(used), _, _) => snapshot(
                source,
                &self.label,
                used,
                0.0,
                &self.unit,
                timestamp(self.expires),
                Some(ACCENT),
            ),
            _ => error(source, "站点未返回可用额度"),
        }
    }
}

fn numeric(v: &Value) -> Option<f64> {
    v.as_f64().filter(|n| n.is_finite())
}
fn required(v: &Value, key: &str) -> Result<f64, String> {
    numeric(&v[key]).ok_or_else(|| "站点返回的额度字段缺失或无效".into())
}
fn nonnegative(v: &Value, key: &str) -> Result<f64, String> {
    required(v, key).and_then(|n| {
        if n >= 0.0 {
            Ok(n)
        } else {
            Err("站点返回的额度字段无效".into())
        }
    })
}
fn expiry(v: &Value) -> Option<i64> {
    v.as_i64().filter(|n| *n > 0).or_else(|| {
        v.as_str()
            .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            .map(|d| d.timestamp())
            .filter(|n| *n > 0)
    })
}
fn parse_new_api(v: &Value) -> Result<Vec<Amount>, String> {
    if (v["code"] != true && v["object"] != "token_usage")
        || v["code"] == false
        || v["success"] == false
        || !v["error"].is_null()
    {
        return Err("站点未返回有效的令牌额度".into());
    }
    let d = if v["object"] == "token_usage" {
        v
    } else {
        &v["data"]
    };
    if d["object"] != "token_usage" {
        return Err("该站点版本不支持 New API 令牌额度接口".into());
    }
    if !d["unit"].is_null() && d["unit"] != "quota" {
        return Err("站点额度单位与 New API 令牌协议不一致".into());
    }
    let unlimited = d["unlimited_quota"]
        .as_bool()
        .ok_or("站点未返回令牌限额状态")?;
    let used = nonnegative(d, "total_used")?;
    let (remaining, limit) = if unlimited {
        (None, None)
    } else {
        (
            Some(required(d, "total_available")?),
            Some(nonnegative(d, "total_granted")?),
        )
    };
    let mut amounts = vec![amount(
        "令牌额度",
        "站点配额",
        remaining,
        limit,
        Some(used),
        unlimited,
    )];
    if d["user_quota"].is_object() {
        let u = &d["user_quota"];
        if !u["unit"].is_null() && u["unit"] != "quota" {
            return Err("站点账户额度单位与令牌额度不一致".into());
        }
        amounts.push(amount(
            "账户额度",
            "站点配额",
            Some(required(u, "total_available")?),
            None,
            Some(nonnegative(u, "total_used")?),
            false,
        ));
    }
    Ok(with_expiry(amounts, expiry(&d["expires_at"])))
}

fn parse_new_api_user(v: &Value, status: &Value) -> Result<Vec<Amount>, String> {
    if v["success"] != true || !v["error"].is_null() {
        return Err("无法读取账户余额，请核对用户 Token、用户 ID 和查询权限".into());
    }
    let d = &v["data"];
    let remaining = required(d, "quota")?;
    let used = nonnegative(d, "used_quota")?;
    // 账户配额按站点公开配置换算；未提供有效配置时保留原始单位。
    let conversion = (|| {
        if status["success"] != true {
            return None;
        }
        let s = &status["data"];
        let per = numeric(&s["quota_per_unit"]).filter(|n| *n > 0.0)?;
        let display = s["quota_display_type"].as_str().or_else(|| {
            s["display_in_currency"]
                .as_bool()
                .map(|b| if b { "USD" } else { "TOKENS" })
        })?;
        let (rate, unit) = match display {
            "USD" => (1.0, "USD"),
            "CNY" => (numeric(&s["usd_exchange_rate"])?, "CNY"),
            "CUSTOM" => (
                numeric(&s["custom_currency_exchange_rate"])?,
                s["custom_currency_symbol"].as_str().filter(|s| {
                    !s.is_empty() && s.chars().count() <= 12 && !s.chars().any(char::is_control)
                })?,
            ),
            _ => return None,
        };
        let factor = rate / per;
        (rate > 0.0
            && factor.is_finite()
            && factor > 0.0
            && (remaining * factor).is_finite()
            && (used * factor).is_finite())
        .then_some((factor, unit))
    })();
    let (factor, unit) = conversion.unwrap_or((1.0, "站点配额"));
    Ok(vec![amount(
        if conversion.is_some() {
            "账户余额"
        } else {
            "账户额度"
        },
        unit,
        Some(remaining * factor),
        None,
        Some(used * factor),
        false,
    )])
}

fn parse_one_api(subscription: &Value, usage: &Value) -> Result<Vec<Amount>, String> {
    if !subscription["error"].is_null()
        || !usage["error"].is_null()
        || subscription["object"] != "billing_subscription"
        || usage["object"] != "list"
    {
        return Err("该站点未返回有效的 One API 计费额度".into());
    }
    let limit = nonnegative(subscription, "hard_limit_usd")?;
    // This endpoint multiplies usage by 100 even when DisplayInCurrencyEnabled is false.
    let used = nonnegative(usage, "total_usage")? / 100.0;
    // Official One API uses this sentinel for unlimited, but cannot distinguish it
    // from a real numeric limit. Never present a fabricated balance or percentage.
    let ambiguous = limit == 100_000_000.0;
    let remaining = if ambiguous { None } else { Some(limit - used) };
    Ok(with_expiry(
        vec![amount(
            "计费额度",
            "站点单位",
            remaining,
            if ambiguous { None } else { Some(limit) },
            Some(used),
            false,
        )],
        expiry(&subscription["access_until"]),
    ))
}

fn parse_sub2api(v: &Value) -> Result<Vec<Amount>, String> {
    if v["isValid"] == false
        || (!v["isValid"].is_null() && !v["isValid"].is_boolean())
        || v["success"] == false
        || !v["error"].is_null()
    {
        return Err("站点未返回有效的 Sub2API 额度".into());
    }
    if v["mode"].is_null() {
        let unit = v["unit"]
            .as_str()
            .or(v["quota"]["unit"].as_str())
            .unwrap_or("USD");
        validate_unit(unit)?;
        let limit = numeric(&v["quota"]["limit"]).filter(|n| *n > 0.0);
        let used = numeric(&v["quota"]["used"]).filter(|n| *n >= 0.0);
        let remaining = numeric(&v["remaining"])
            .filter(|n| *n >= 0.0)
            .or_else(|| limit.zip(used).map(|(limit, used)| limit - used));
        if remaining.is_none() && limit.zip(used).is_none() {
            return Err("站点未返回 Sub2API 额度字段".into());
        }
        return Ok(vec![amount(
            "API Key 额度",
            unit,
            remaining,
            limit,
            used,
            false,
        )]);
    }
    if !v["unit"].is_null() && v["unit"] != "USD" {
        return Err("站点返回了未知的额度单位".into());
    }
    let mut amounts = vec![];
    match v["mode"].as_str() {
        Some("quota_limited") => {
            if !v["quota"].is_null() {
                let q = &v["quota"];
                if q["unit"] != "USD" {
                    return Err("站点返回了未知的额度单位".into());
                }
                let limit = nonnegative(q, "limit")?;
                let used = nonnegative(q, "used")?;
                let remaining = required(q, "remaining")?;
                amounts.push(amount(
                    "API Key 总额度",
                    "USD",
                    Some(remaining),
                    Some(limit),
                    Some(used),
                    false,
                ));
            }
            if let Some(rows) = v["rate_limits"].as_array() {
                if rows.len() > 3 {
                    return Err("站点返回了重复或过多的限额周期".into());
                }
                let mut seen = std::collections::HashSet::new();
                for row in rows {
                    if !row["unit"].is_null() && row["unit"] != "USD" {
                        return Err("站点返回了未知的额度单位".into());
                    }
                    let (label, seconds) = match row["window"].as_str() {
                        Some("5h") => ("5 小时", 18000),
                        Some("1d") => ("每日", 86400),
                        Some("7d") => ("每周", 604800),
                        _ => return Err("站点返回了未知的限额周期".into()),
                    };
                    if !seen.insert(seconds) {
                        return Err("站点返回了重复的限额周期".into());
                    }
                    let limit = nonnegative(row, "limit")?;
                    let used = nonnegative(row, "used")?;
                    let remaining = required(row, "remaining")?;
                    // Official rate_limits fields are USD spending limits, not request counts.
                    amounts.extend(with_expiry(
                        vec![amount(
                            label,
                            "USD",
                            Some(remaining),
                            Some(limit),
                            Some(used),
                            false,
                        )],
                        expiry(&row["reset_at"]),
                    ));
                }
            }
        }
        Some("unrestricted") => {
            if v["unit"] != "USD" {
                return Err("站点返回了未知的额度单位".into());
            }
            if v["subscription"].is_object() {
                let sub = &v["subscription"];
                for (prefix, label) in [("daily", "每日"), ("weekly", "每周"), ("monthly", "每月")]
                {
                    let field = format!("{prefix}_limit_usd");
                    // Null / absent is not an exhausted window, and does not prove unlimited.
                    if sub[&field].is_null() {
                        continue;
                    }
                    let limit = nonnegative(sub, &field)?;
                    if limit == 0.0 {
                        continue;
                    }
                    let used = nonnegative(sub, &format!("{prefix}_usage_usd"))?;
                    let remaining = (limit - used).max(0.0);
                    amounts.push(amount(
                        label,
                        "USD",
                        Some(remaining),
                        Some(limit),
                        Some(used),
                        false,
                    ));
                }
                if amounts.is_empty() {
                    // -1 is an explicit unlimited signal only for this subscription mode.
                    if numeric(&v["remaining"]) == Some(-1.0) {
                        amounts.push(amount("订阅额度", "USD", None, None, None, true));
                    } else {
                        return Err("站点未返回可用的订阅限额明细".into());
                    }
                }
            } else if !v["balance"].is_null() {
                amounts.push(amount(
                    "账户余额",
                    "USD",
                    Some(required(v, "balance")?),
                    None,
                    None,
                    false,
                ));
            } else {
                return Err("站点未返回订阅限额或钱包余额，请检查站点版本与权限".into());
            }
        }
        _ => return Err("该站点版本不支持当前 Sub2API 额度协议".into()),
    }
    if amounts.is_empty() {
        return Err("站点未返回可用的额度明细".into());
    }
    if v["mode"] == "quota_limited" {
        if let Some(remaining) = numeric(&v["remaining"]).filter(|n| *n >= 0.0) {
            amounts.insert(
                0,
                amount(
                    "API Key 剩余额度",
                    "USD",
                    Some(remaining),
                    None,
                    None,
                    false,
                ),
            );
        }
    }
    let expires = expiry(&v["expires_at"]).or_else(|| expiry(&v["subscription"]["expires_at"]));
    Ok(with_expiry(amounts, expires))
}

fn parse_general(v: &Value) -> Result<Vec<Amount>, String> {
    if v["is_active"] == false
        || v["success"] == false
        || v["isValid"] == false
        || !v["error"].is_null()
    {
        return Err("站点未返回可用余额，请核对账号与权限".into());
    }
    let remaining = required(v, "balance")?;
    let unit = v["unit"].as_str().unwrap_or("USD");
    validate_unit(unit)?;
    Ok(vec![amount(
        "账户余额",
        unit,
        Some(remaining),
        None,
        None,
        false,
    )])
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    NewApi,
    NewApiUser,
    OneApi,
    Sub2Api,
    General,
}

pub(crate) fn query(
    source: &QuotaSource,
    kind: Kind,
    url: &Url,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let at = |suffix: &str| {
        let mut next = url.clone();
        let base = url.path().trim_end_matches('/');
        let base = if suffix.starts_with("/v1/") {
            base.strip_suffix("/v1").unwrap_or(base)
        } else {
            base
        };
        next.set_path(&format!("{base}{suffix}"));
        next
    };
    let bearer = |url: &Url| {
        get_json(
            url,
            &[("Authorization", &format!("Bearer {key}"))],
            cancelled,
        )
    };
    let amounts = match kind {
        Kind::NewApi => parse_new_api(&bearer(&at("/api/usage/token/"))?),
        Kind::NewApiUser => {
            let data: Value = serde_json::from_str(key).map_err(|_| "用户 Token 凭据格式无效")?;
            let token = data["access_token"]
                .as_str()
                .ok_or("缺少用户 Access Token")?;
            if !crate::api_providers::valid_token(token) {
                return Err("用户 Access Token 格式无效".into());
            }
            let id = data["user_id"]
                .as_u64()
                .or_else(|| data["user_id"].as_str()?.parse().ok())
                .filter(|id| *id > 0)
                .ok_or("缺少有效的数字用户 ID")?;
            let value = get_json(
                &at("/api/user/self"),
                &[
                    ("Authorization", &format!("Bearer {token}")),
                    ("New-Api-User", &id.to_string()),
                ],
                cancelled,
            )?;
            let actual = value["data"]["id"]
                .as_u64()
                .or_else(|| value["data"]["id"].as_str()?.parse().ok());
            if actual.is_some_and(|actual| actual != id) {
                return Err("站点返回的用户 ID 与配置不一致".into());
            }
            let status = get_json(&at("/api/status"), &[], cancelled).unwrap_or(Value::Null);
            parse_new_api_user(&value, &status)
        }
        Kind::OneApi => {
            let subscription = bearer(&at("/v1/dashboard/billing/subscription"))?;
            let usage = bearer(&at("/v1/dashboard/billing/usage"))?;
            parse_one_api(&subscription, &usage)
        }
        Kind::Sub2Api => parse_sub2api(&bearer(&at("/v1/usage"))?),
        Kind::General => parse_general(&bearer(&at("/user/balance"))?),
    }?;
    Ok(amounts
        .into_iter()
        .map(|amount| amount.into_snapshot(source))
        .collect())
}
