use super::Window;
use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;

pub(crate) const ENDPOINT: &str =
    "https://www.doubao.com/alice/commerce/sale/subscription/quota/summary/";
const LOGIN_ERROR: &str = "豆包登录已失效，请重新连接浏览器账号";
const PARSE_ERROR: &str = "豆包额度接口已变化，暂时无法读取";
pub(crate) const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/147.0.0.0 Safari/537.36";

fn integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str()?.parse().ok())
}

/// 额度字段兼容数字和带千位分隔符的展示字符串。
fn amount(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.replace(',', "").trim().parse().ok())
        .filter(|number| number.is_finite() && *number >= 0.0)
}

fn used_percent(limit: &Value) -> Option<f64> {
    if limit["usage_exhausted"].as_bool() == Some(true) {
        return Some(100.0);
    }
    if amount(&limit["total_amount"]) == Some(0.0) {
        return None;
    }
    amount(&limit["used_percent"])
        .or_else(|| {
            let used = amount(&limit["used_amount"])?;
            let total = amount(&limit["total_amount"])?;
            (total > 0.0).then_some(used / total * 100.0)
        })
        .filter(|used| used.is_finite())
}

fn window(limit: &Value) -> Option<Window> {
    let seconds = match integer(&limit["window_type"])? {
        1 => Some(18000),
        2 => Some(604800),
        3 => None,
        _ => return None,
    };
    let used = used_percent(limit)?;
    let reset = seconds
        .and_then(|_| integer(&limit["end_time"]))
        .filter(|time| *time > 0)
        .map(|time| {
            if time >= 100_000_000_000 {
                time / 1000
            } else {
                time
            }
        });
    let label = match seconds {
        Some(18000) => "5 小时",
        Some(604800) => "本周",
        _ => "其他额度",
    };
    Some(Window {
        label: label.into(),
        seconds,
        remaining: (100.0 - used).clamp(0.0, 100.0),
        reset,
    })
}

fn parse(value: &Value) -> Result<Vec<Window>, String> {
    if let Some(code) = value.get("code") {
        let code = integer(code).ok_or(PARSE_ERROR)?;
        if code == 710012001 {
            return Err(LOGIN_ERROR.into());
        }
        if code != 0 {
            return Err(format!("豆包额度服务返回错误（{code}）"));
        }
    }
    let data = value
        .get("data")
        .filter(|data| data.is_object())
        .ok_or(LOGIN_ERROR)?;
    let mut windows = Vec::new();
    let mut extra = Vec::new();
    for section in ["window_limit_section", "incentive_quota_section"] {
        let groups = data
            .pointer(&format!("/{section}/window_limit_groups"))
            .and_then(Value::as_array);
        for group in groups.into_iter().flatten() {
            for limit in group["window_limits"].as_array().into_iter().flatten() {
                let Some(mut window) = window(limit) else {
                    continue;
                };
                if section == "incentive_quota_section" {
                    window.label = if window.seconds.is_some() {
                        format!("活动 · {}", window.label)
                    } else {
                        "活动额度".into()
                    };
                }
                if let Some(name) = group["feature_group_name"]
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty())
                {
                    window.label = format!("{name} · {}", window.label);
                }
                if section == "incentive_quota_section" || integer(&limit["window_type"]) == Some(3)
                {
                    extra.push(window);
                } else {
                    windows.push(window);
                }
            }
        }
    }
    // 同周期存在多个权益池时，圆环保留限制最紧的一项，其余仍进入完整明细。
    windows.sort_by(|a, b| {
        a.seconds
            .cmp(&b.seconds)
            .then_with(|| a.remaining.total_cmp(&b.remaining))
    });
    let mut primary: Vec<Window> = Vec::new();
    for window in windows {
        if primary.iter().any(|old| old.seconds == window.seconds) {
            extra.push(window);
        } else {
            primary.push(window);
        }
    }
    if primary.is_empty() {
        if extra.is_empty() {
            return Err("豆包账号暂未提供可读取的订阅额度".into());
        }
        primary = std::mem::take(&mut extra);
    }
    primary.extend(extra);
    Ok(primary)
}

pub(crate) fn cookie(raw: &str) -> Result<&str, String> {
    let raw = raw.trim();
    let raw = raw
        .split_once(':')
        .filter(|(name, _)| name.eq_ignore_ascii_case("cookie"))
        .map(|(_, value)| value)
        .unwrap_or(raw)
        .trim();
    if raw.is_empty()
        || raw.len() > 32768
        || !raw.is_ascii()
        || raw.bytes().any(|byte| byte < 32 || byte == 127)
    {
        return Err("请粘贴有效的 Cookie 请求头".into());
    }
    let sessions: Vec<_> = raw
        .split(';')
        .filter_map(|part| part.trim().split_once('='))
        .filter(|(name, _)| *name == "sessionid")
        .map(|(_, value)| value)
        .collect();
    if sessions.len() != 1
        || sessions[0].len() != 32
        || !sessions[0].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err("Cookie 中没有唯一有效的豆包 sessionid，请重新复制".into());
    }
    Ok(raw)
}

pub(crate) fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    Ok(parse(value)?
        .into_iter()
        .map(|window| window.into_snapshot(source, [93, 137, 242]))
        .collect())
}
