use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::{Window, balance, cadence, reset};
use crate::{
    api_providers::{get_json, request_json, valid_token},
    provider::number,
};

pub(crate) fn codex(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    let windows = |rate: &Value, prefix: Option<&str>| {
        ["primary_window", "secondary_window"]
            .into_iter()
            .filter_map(|key| {
                let row = &rate[key];
                let used = number(&row["used_percent"]).filter(|n| *n <= 100.0)?;
                let seconds = row["limit_window_seconds"].as_i64();
                let label = cadence(seconds);
                Some(
                    Window {
                        label: prefix.map_or(label.clone(), |prefix| format!("{prefix} · {label}")),
                        seconds,
                        remaining: 100.0 - used,
                        reset: reset(&row["reset_at"]),
                    }
                    .into_snapshot(source, [16, 163, 127]),
                )
            })
            .collect::<Vec<_>>()
    };
    let mut items = windows(&value["rate_limit"], None);
    for extra in value["additional_rate_limits"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
    {
        let label = extra["limit_name"]
            .as_str()
            .or_else(|| extra["limit_id"].as_str())
            .unwrap_or("额外额度");
        items.extend(windows(&extra["rate_limit"], Some(label)));
    }
    items
}

pub(crate) fn grok(
    source: &QuotaSource,
    key: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let url = Url::parse("https://api2.cursor.sh/aiserver.v1.DashboardService/GetSandUsageStatus")
        .expect("Grok Bot quota URL");
    let guid = unsafe { windows::Win32::System::Com::CoCreateGuid() }
        .map_err(|_| "无法创建额度请求标识")?;
    let bytes = guid.to_u128();
    let id = format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        bytes >> 96,
        (bytes >> 80) & 0xffff,
        (bytes >> 64) & 0xffff,
        (bytes >> 48) & 0xffff,
        bytes & 0xffff_ffff_ffff
    );
    let millis = crate::local_readers::now()
        .ok_or("系统时间无效")?
        .timestamp_millis();
    let checksum = checksum(&id, millis);
    let value = request_json(
        &url,
        Some(b"{}"),
        &[
            ("Authorization", &format!("Bearer {key}")),
            ("Content-Type", "application/json"),
            ("Connect-Protocol-Version", "1"),
            ("x-cursor-client-type", "sand"),
            ("x-cursor-client-version", "0.1.0"),
            ("x-cursor-checksum", &checksum),
            ("x-request-id", &id),
            ("x-sand-box-namespace", "prod"),
            ("x-ghost-mode", "true"),
        ],
        cancelled,
    )?;
    if value["usesPooledEnterpriseAllowance"] == true || value["hasNonZeroIncludedLimit"] == false {
        return Err("此账号没有可显示的个人套餐额度".into());
    }
    let used = number(&value["usagePercent"])
        .filter(|n| *n <= 100.0)
        .ok_or("服务未返回有效的额度百分比")?;
    let label = if value["isUnified"] == true {
        "共享周额度"
    } else {
        "本周"
    };
    Ok(vec![
        Window {
            label: label.into(),
            seconds: None,
            remaining: 100.0 - used,
            reset: reset(&value["nextResetTimestampUtc"]),
        }
        .into_snapshot(source, [86, 118, 216]),
    ])
}

fn checksum(id: &str, millis: i64) -> String {
    let stamp = (millis / 1_000_000) as u32;
    let [a, b, c, d] = stamp.to_be_bytes();
    let mut bytes = [c, d, a, b, c, d];
    let mut previous = 165;
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = (*byte ^ previous).wrapping_add(i as u8);
        previous = *byte;
    }
    // The protocol encodes exactly six bytes as eight base64url characters.
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut checksum = String::with_capacity(8 + id.len());
    for chunk in bytes.as_chunks::<3>().0 {
        for index in [
            chunk[0] >> 2,
            (chunk[0] & 3) << 4 | chunk[1] >> 4,
            (chunk[1] & 15) << 2 | chunk[2] >> 6,
            chunk[2] & 63,
        ] {
            checksum.push(ALPHABET[index as usize] as char);
        }
    }
    checksum.push_str(id);
    checksum
}

pub(crate) fn workbuddy(
    source: &QuotaSource,
    url: &Url,
    credential: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let host = url.host_str().ok_or("WorkBuddy 登录来源无效")?;
    if !matches!(host, "www.codebuddy.cn" | "www.workbuddy.cn")
        || url.port_or_known_default() != Some(443)
    {
        return Err("WorkBuddy 登录来源无效".into());
    }
    let mut origin = url.clone();
    origin.set_query(None);
    let session: Value = serde_json::from_str(credential).map_err(|_| "WorkBuddy 凭据格式无效")?;
    let uid = session["uid"]
        .as_str()
        .filter(|uid| valid_token(uid))
        .ok_or("缺少 WorkBuddy 用户 ID")?;
    let mut headers = vec![
        ("X-Client-Platform", "web"),
        ("Content-Type", "application/json"),
    ];
    let auth;
    if let Some(token) = session["access_token"]
        .as_str()
        .filter(|token| valid_token(token))
    {
        auth = format!("Bearer {token}");
        headers.extend([
            ("Authorization", auth.as_str()),
            ("X-User-Id", uid),
            ("X-Domain", session["domain"].as_str().unwrap_or_default()),
        ]);
    } else {
        let cookie = session["cookie"]
            .as_str()
            .filter(|cookie| !cookie.is_empty())
            .ok_or("缺少 WorkBuddy 登录凭据")?;
        headers.push(("Cookie", cookie));
        if let Some(user_agent) = session["user_agent"].as_str() {
            headers.push(("User-Agent", user_agent));
        }
        origin.set_path("/console/account");
        let profile = get_json(&origin, &headers, cancelled)?;
        if profile.pointer("/data/uid").and_then(Value::as_str) != Some(uid)
            || profile.pointer("/data/isCurrentOneIdEnterprise") == Some(&Value::Bool(true))
        {
            return Err("WorkBuddy 登录与已配置的个人账号不一致".into());
        }
    }
    origin.set_path("/billing/meter/get-user-resource-summary");
    let value = request_json(&origin, Some(b"{}"), &headers, cancelled)?;
    if value["code"].as_i64() != Some(0) {
        return Err("WorkBuddy 积分接口暂未返回结果".into());
    }
    let rows = value
        .pointer("/data/Packages")
        .and_then(Value::as_array)
        .ok_or("积分接口缺少资源包数据")?;
    let available = rows
        .iter()
        .try_fold(0.0, |total, row| {
            number(&row["CycleRemainCapacity"])
                .map(|amount| total + amount)
                .filter(|sum| sum.is_finite())
        })
        .ok_or("积分余额字段无效")?;
    let mut items = vec![balance(
        source,
        "积分余额",
        available,
        "积分",
        None,
        [62, 159, 223],
    )];
    for row in value["data"]["CreditGroups"]
        .as_array()
        .into_iter()
        .flatten()
        .take(16)
    {
        let label = match row["Kind"].as_str() {
            Some("plan_base") => "套餐",
            Some("plan_bonus") => "加赠",
            Some("addon") => "加量包",
            Some("benefit") => "赠送",
            _ => continue,
        };
        if let Some(amount) = number(&row["CycleRemainCapacity"]).filter(|n| *n > 0.0) {
            let expires = reset(&row["CycleEndTime"]).or_else(|| reset(&row["ExpireTime"]));
            items.push(balance(source, label, amount, "积分", expires, [62, 159, 223]));
        }
    }
    Ok(items)
}

pub(crate) fn codex_query(
    source: &QuotaSource,
    url: &Url,
    credential: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let credential = credential.trim();
    let session;
    let (token, account_id) = if credential.trim_start().starts_with('{') {
        session = serde_json::from_str::<Value>(credential).map_err(|_| "Codex 凭据格式无效")?;
        (
            session["access_token"]
                .as_str()
                .ok_or("缺少 Codex 登录凭据")?,
            session["account_id"].as_str(),
        )
    } else {
        (credential, None)
    };
    if token.starts_with("sk-") {
        return Err("Codex 订阅不支持 API Key，请选择「Codex CLI」".into());
    }
    if !valid_token(token) {
        return Err("Codex 凭据格式无效".into());
    }
    let auth = format!("Bearer {token}");
    let mut headers = vec![
        ("Authorization", auth.as_str()),
        ("User-Agent", "codex-cli/Lumi"),
    ];
    if let Some(id) = account_id {
        headers.push(("ChatGPT-Account-Id", id));
    }
    let response = get_json(url, &headers, cancelled)?;
    if !response["rate_limit"].is_object() {
        return Err("Codex 服务没有返回额度信息".into());
    }
    Ok(codex(source, &response))
}

pub(crate) fn kimi_windows(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    [
        ("limit_5h", "5 小时", Some(18_000)),
        ("limit_7d", "本周", Some(604_800)),
        ("limit_month_total", "本月总额度", None),
        ("limit_month_code", "本月编程", None),
    ]
    .into_iter()
    .filter_map(|(key, label, seconds)| {
        let row = &value["usages"][key];
        let used = number(&row["used_ratio"]).filter(|n| *n <= 1.0)?;
        Some(
            Window {
                label: label.into(),
                seconds,
                remaining: (1.0 - used) * 100.0,
                reset: reset(&row["reset_time"]),
            }
            .into_snapshot(source, [71, 165, 210]),
        )
    })
    .collect()
}
