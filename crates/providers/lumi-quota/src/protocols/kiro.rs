use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

use crate::{
    api_providers::request_json,
    local_readers::{json as read_json, now},
    provider::{number, snapshot},
};

struct Amount {
    remaining: f64,
    limit: f64,
}

impl Amount {
    fn new(remaining: f64, limit: f64) -> Self {
        Self {
            remaining: remaining.clamp(0.0, limit),
            limit,
        }
    }
}

struct Pool {
    amount: Amount,
    reset: Option<i64>,
}

fn points(source: &QuotaSource, label: &str, amount: &Amount, reset: Option<i64>) -> QuotaSnapshot {
    snapshot(
        source,
        label,
        amount.limit - amount.remaining,
        amount.limit,
        "积分",
        super::timestamp(reset),
        Some([137, 94, 228]),
    )
}

pub(crate) fn path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?)
            .join(".aws/sso/cache/kiro-auth-token.json"),
    )
}

struct Login {
    access_token: String,
    profile_arn: Option<String>,
    region: String,
}
fn endpoint(region: &str) -> Result<&'static str, String> {
    match region {
        "us-east-1" => Ok("https://codewhisperer.us-east-1.amazonaws.com/"),
        "eu-central-1" => Ok("https://q.eu-central-1.amazonaws.com/"),
        _ => Err("暂不支持此 Kiro 区域，请使用美国东部或欧洲中部区域的登录".into()),
    }
}
fn login(root: &Value) -> Result<Login, String> {
    for field in ["profileArn", "region"] {
        if root
            .get(field)
            .is_some_and(|v| !v.is_null() && !v.is_string())
        {
            return Err("Kiro 登录区域或 profileArn 字段无效".into());
        }
    }
    let token = root["accessToken"]
        .as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 65536
                && s.is_ascii()
                && !s.bytes().any(|b| b <= 32 || b == 127)
        })
        .ok_or("未找到有效的 Kiro 登录凭据，请先在 Kiro 中登录")?
        .to_owned();
    let profile_arn = root["profileArn"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned);
    let arn_region = if let Some(arn) = profile_arn.as_deref() {
        let parts = arn.splitn(6, ':').collect::<Vec<_>>();
        if parts.len() != 6
            || parts[0] != "arn"
            || parts[1] != "aws"
            || !matches!(parts[2], "codewhisperer" | "qdeveloper")
            || parts[3].is_empty()
        {
            return Err("Kiro 登录中的 profileArn 无效".into());
        }
        Some(parts[3])
    } else {
        None
    };
    let explicit = root["region"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    if explicit.zip(arn_region).is_some_and(|(a, b)| a != b) {
        return Err("Kiro 登录区域与 profileArn 不一致，请在 Kiro 中重新登录".into());
    }
    let region = arn_region.or(explicit).unwrap_or("us-east-1").to_owned();
    endpoint(&region)?;
    if root.get("expiresAt").is_some_and(|v| {
        !v.is_null()
            && v.as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .is_none()
    }) {
        return Err("Kiro 登录过期时间无效，请在 Kiro 中重新登录".into());
    }
    Ok(Login {
        access_token: token,
        profile_arn,
        region,
    })
}
fn body(profile_arn: Option<&str>) -> Value {
    match profile_arn.filter(|arn| !arn.trim().is_empty()) {
        Some(arn) => json!({"profileArn":arn}),
        None => json!({}),
    }
}
fn timestamp(v: &Value) -> Option<i64> {
    if let Some(t) = v
        .as_str()
        .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
    {
        return Some(t.timestamp()).filter(|t| *t > 0 && *t <= 4_102_444_800);
    }
    let t = number(v)?;
    let t = if t >= 1_000_000_000_000.0 {
        t / 1000.0
    } else {
        t
    };
    (t > 0.0 && t <= 4_102_444_800.0).then_some(t as i64)
}
fn amount_field(v: &Value, precise: &str, integer: &str) -> Result<f64, String> {
    let raw = v
        .get(precise)
        .filter(|v| !v.is_null())
        .unwrap_or(&v[integer]);
    number(raw)
        .filter(|n| *n >= 0.0)
        .ok_or_else(|| "Kiro 额度字段无效，暂时无法显示".into())
}
fn pool(v: &Value, reset: Option<i64>) -> Result<Pool, String> {
    let limit = amount_field(v, "usageLimitWithPrecision", "usageLimit")?;
    let used = amount_field(v, "currentUsageWithPrecision", "currentUsage")?;
    Ok(Pool {
        amount: Amount::new(limit - used, limit),
        reset,
    })
}
fn active_pool(v: &Value, status: &str, expiry: &str, now: i64) -> Result<Option<Pool>, String> {
    if v.is_null() {
        return Ok(None);
    }
    let status = v[status]
        .as_str()
        .ok_or("Kiro 积分池状态缺失，暂时无法显示完整点数")?;
    if status.eq_ignore_ascii_case("EXPIRED") || status.eq_ignore_ascii_case("INACTIVE") {
        return Ok(None);
    }
    if !status.eq_ignore_ascii_case("ACTIVE") {
        return Err("Kiro 积分池状态未知，暂时无法显示完整点数".into());
    }
    let expires = if v[expiry].is_null() {
        None
    } else {
        Some(timestamp(&v[expiry]).ok_or("Kiro 额度到期时间无效")?)
    };
    if expires.is_some_and(|t| t <= now) {
        return Ok(None);
    }
    pool(v, None).map(Some)
}
fn parse(source: &QuotaSource, v: &Value, now: i64) -> Result<Vec<QuotaSnapshot>, String> {
    if !v["userInfo"]["userId"]
        .as_str()
        .is_some_and(|user| !user.trim().is_empty())
    {
        return Err("Kiro 未返回可核验的用户标识".into());
    }
    let rows = v["usageBreakdownList"]
        .as_array()
        .ok_or("Kiro 未返回用量明细")?;
    let credit = rows
        .iter()
        .find(|e| e["resourceType"] == "CREDIT")
        .ok_or("Kiro 未返回套餐额度")?;
    let limit = amount_field(credit, "usageLimitWithPrecision", "usageLimit")?;
    let used = amount_field(credit, "currentUsageWithPrecision", "currentUsage")?;
    let overage = if credit["currentOveragesWithPrecision"].is_null()
        && credit["currentOverages"].is_null()
    {
        0.0
    } else {
        amount_field(credit, "currentOveragesWithPrecision", "currentOverages")?
    };
    let reset = timestamp(&credit["nextDateReset"]).or_else(|| timestamp(&v["nextDateReset"]));
    let mut pools = vec![Pool {
        amount: Amount::new((limit - (used - overage).max(0.0)).max(0.0), limit),
        reset,
    }];
    if let Some(p) = active_pool(
        &credit["freeTrialInfo"],
        "freeTrialStatus",
        "freeTrialExpiry",
        now,
    )? {
        pools.push(p);
    }
    let bonuses = match &credit["bonuses"] {
        Value::Null => &[][..],
        Value::Array(items) => items.as_slice(),
        item @ Value::Object(_) => std::slice::from_ref(item),
        _ => return Err("Kiro 赠送额度格式异常，暂时无法显示完整点数".into()),
    };
    for bonus in bonuses {
        if !bonus.is_object() {
            return Err("Kiro 赠送额度明细无效，暂时无法显示完整点数".into());
        }
        if let Some(p) = active_pool(bonus, "status", "expiresAt", now)? {
            pools.push(p);
        }
    }
    let total = Amount::new(
        pools.iter().map(|p| p.amount.remaining).sum(),
        pools.iter().map(|p| p.amount.limit).sum(),
    );
    if !total.limit.is_finite() || !total.remaining.is_finite() {
        return Err("Kiro 额度总量无效".into());
    }
    let label = if pools.len() > 1 {
        "可用点数"
    } else {
        "月度额度"
    };
    let reset_at = if pools.len() > 1 {
        None
    } else {
        pools[0].reset
    };
    let mut items = vec![points(source, label, &total, reset_at)];
    if v["overageConfiguration"]["overageStatus"]
        .as_str()
        .is_some_and(|s| s.eq_ignore_ascii_case("ENABLED"))
    {
        if !credit["overageCapWithPrecision"].is_null() || !credit["overageCap"].is_null() {
            let cap = amount_field(credit, "overageCapWithPrecision", "overageCap")?;
            if cap > 0.0 {
                let left = (cap - overage).max(0.0);
                items.push(points(
                    source,
                    "超额上限余量",
                    &Amount::new(left, cap),
                    reset,
                ));
            }
        }
    }
    Ok(items)
}

pub(crate) fn query(
    source: &QuotaSource,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let path = source
        .endpoint
        .as_deref()
        .map(|path| Path::new(path).to_owned())
        .or_else(path)
        .ok_or("未找到 Kiro 登录缓存")?;
    let mut value = read_json(&path).ok_or("无法读取 Kiro 登录缓存")?;
    let login = login(&value)?;
    value["accessToken"] = Value::Null;
    let url = url::Url::parse(endpoint(&login.region)?).expect("Kiro quota URL");
    let payload = body(login.profile_arn.as_deref()).to_string();
    let value = request_json(
        &url,
        Some(payload.as_bytes()),
        &[
            ("Content-Type", "application/x-amz-json-1.0"),
            ("X-Amz-Target", "AmazonCodeWhispererService.GetUsageLimits"),
            ("Authorization", &format!("Bearer {}", login.access_token)),
        ],
        cancelled,
    )?;
    Ok(parse(
        source,
        &value,
        now().ok_or("系统时间无效")?.timestamp(),
    )?)
}
