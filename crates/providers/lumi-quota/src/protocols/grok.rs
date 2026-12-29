use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;
use url::Url;

use super::{Window, balance, reset};
use crate::{
    api_providers::{request_status, valid_token},
    provider::number,
};

const CLI_PROXY_ENDPOINT: &str = "https://cli-chat-proxy.grok.com/v1/billing?format=credits";
const GRPC_WEB_ENDPOINT: &str =
    "https://grok.com/grok_api_v2.GrokBuildBilling/GetGrokCreditsConfig";
const ACCENT: [u8; 3] = [30, 30, 30];

fn is_cookie_credential(raw: &str) -> bool {
    let trimmed = raw.trim();
    trimmed.to_ascii_lowercase().starts_with("cookie:")
        || trimmed.contains("sso=")
        || trimmed.contains(';')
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
        return Err("请粘贴有效的 Grok Cookie 请求头".into());
    }
    Ok(raw)
}

fn decode_cli_proxy(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    let config = value["config"]
        .as_object()
        .ok_or("Grok 响应缺少 config 字段")?;
    let current_end = config
        .get("currentPeriod")
        .and_then(|p| p.get("end"))
        .and_then(reset);
    let billing_end = config.get("billingPeriodEnd").and_then(reset);
    let reset_ts = current_end.or(billing_end);
    let start_ts = if current_end.is_some() {
        config
            .get("currentPeriod")
            .and_then(|p| p.get("start"))
            .and_then(reset)
    } else {
        config.get("billingPeriodStart").and_then(reset)
    };
    let window_seconds = start_ts.zip(reset_ts).and_then(|(s, e)| (e > s).then_some(e - s));

    let percent = config
        .get("creditUsagePercent")
        .and_then(number)
        .or_else(|| {
            let cap = config
                .get("onDemandCap")
                .and_then(|c| c.get("val"))
                .and_then(number)
                .filter(|c| *c > 0.0)?;
            let used = config
                .get("onDemandUsed")
                .and_then(|u| u.get("val"))
                .and_then(number)?;
            Some(used / cap * 100.0)
        });

    let mut items = Vec::new();
    if let Some(used_pct) = percent {
        items.push(
            Window {
                label: "订阅额度".into(),
                seconds: window_seconds,
                remaining: (100.0 - used_pct).clamp(0.0, 100.0),
                reset: reset_ts,
            }
            .into_snapshot(source, ACCENT),
        );
    }
    if let Some(products) = config.get("productUsage").and_then(Value::as_array) {
        for p in products.iter().take(8) {
            if let (Some(name), Some(used_pct)) = (
                p["product"].as_str().map(str::trim).filter(|s| !s.is_empty()),
                number(&p["usagePercent"]),
            ) {
                items.push(
                    Window {
                        label: name.to_owned(),
                        seconds: window_seconds,
                        remaining: (100.0 - used_pct).clamp(0.0, 100.0),
                        reset: reset_ts,
                    }
                    .into_snapshot(source, ACCENT),
                );
            }
        }
    }
    if let Some(prepaid) = config.get("prepaidBalance").and_then(Value::as_object) {
        let cents = if !prepaid.contains_key("val") {
            prepaid.is_empty().then_some(0_i64)
        } else {
            prepaid["val"]
                .as_i64()
                .or_else(|| prepaid["val"].as_str()?.parse::<i64>().ok())
        };
        if let Some(c) = cents.filter(|c| *c >= 0) {
            items.push(balance(
                source,
                "预付余额",
                c as f64 / 100.0,
                "USD",
                None,
                ACCENT,
            ));
        }
    }
    if items.is_empty() {
        return Err("Grok 未返回可显示的额度或余额".into());
    }
    Ok(items)
}

fn read_varint(bytes: &[u8], idx: &mut usize) -> Option<u64> {
    let mut val = 0_u64;
    let mut shift = 0_u64;
    while *idx < bytes.len() && shift < 64 {
        let b = bytes[*idx];
        *idx += 1;
        if shift == 63 && b > 1 {
            return None;
        }
        val |= u64::from(b & 0x7f) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

struct ProtoField<'a> {
    number: u64,
    varint: Option<u64>,
    fixed32: Option<f32>,
    message: Option<&'a [u8]>,
}

fn read_proto_field<'a>(bytes: &'a [u8], idx: &mut usize) -> Option<ProtoField<'a>> {
    let key = read_varint(bytes, idx)?;
    let number = key >> 3;
    if number == 0 || number > 536_870_911 {
        return None;
    }
    match key & 0x07 {
        0 => Some(ProtoField {
            number,
            varint: Some(read_varint(bytes, idx)?),
            fixed32: None,
            message: None,
        }),
        1 => {
            if bytes.len() - *idx < 8 {
                return None;
            }
            *idx += 8;
            Some(ProtoField {
                number,
                varint: None,
                fixed32: None,
                message: None,
            })
        }
        2 => {
            let len = read_varint(bytes, idx)? as usize;
            if bytes.len() - *idx < len {
                return None;
            }
            let msg = &bytes[*idx..*idx + len];
            *idx += len;
            Some(ProtoField {
                number,
                varint: None,
                fixed32: None,
                message: Some(msg),
            })
        }
        5 => {
            if bytes.len() - *idx < 4 {
                return None;
            }
            let bits = u32::from_le_bytes([
                bytes[*idx],
                bytes[*idx + 1],
                bytes[*idx + 2],
                bytes[*idx + 3],
            ]);
            *idx += 4;
            Some(ProtoField {
                number,
                varint: None,
                fixed32: Some(f32::from_bits(bits)),
                message: None,
            })
        }
        _ => None,
    }
}

fn grpc_web_frames(data: &[u8]) -> (Vec<&[u8]>, Option<(i32, String)>) {
    let mut frames = Vec::new();
    let mut trailer_status = None;
    let mut idx = 0;
    while idx + 5 <= data.len() {
        let flags = data[idx];
        let len = u32::from_be_bytes([data[idx + 1], data[idx + 2], data[idx + 3], data[idx + 4]])
            as usize;
        let start = idx + 5;
        if len > data.len() - start {
            break;
        }
        let payload = &data[start..start + len];
        if flags == 0 {
            frames.push(payload);
        } else if flags & 0x80 != 0
            && let Ok(text) = std::str::from_utf8(payload)
        {
            let mut status = None;
            let mut message = String::new();
            for line in text.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    match k.trim().to_ascii_lowercase().as_str() {
                        "grpc-status" => status = v.trim().parse::<i32>().ok(),
                        "grpc-message" => message = v.trim().to_owned(),
                        _ => {}
                    }
                }
            }
            if let Some(code) = status {
                trailer_status = Some((code, message));
            }
        }
        idx = start + len;
    }
    (frames, trailer_status)
}

fn map_grpc_error(code: i32, message: &str) -> String {
    let lower = message.to_ascii_lowercase();
    if code == 16 && (lower.contains("no-credentials") || lower.contains("no credentials")) {
        return "grok.com 账单接口已不再接受浏览器 Cookie，请改用 Grok CLI access_token".into();
    }
    if code == 16 || (code == 7 && (lower.contains("unauthenticated") || lower.contains("bad-credentials"))) {
        return "Grok 登录凭据无效或已过期，请更新 Cookie 或 access_token".into();
    }
    format!("Grok 账单 RPC 返回错误（{code}）")
}

fn is_known_billing_path(path: &[u64]) -> bool {
    matches!(
        path,
        [1]
            | [1, 2..=8]
            | [1, 12]
            | [1, 6, 1..=3]
            | [1, 8, 2..=3]
            | [1, 6, 3, 2..=3]
    )
}

fn scan_billing(
    bytes: &[u8],
    path: &mut Vec<u64>,
    percents: &mut Vec<(usize, f32)>,
    resets: &mut Vec<(Vec<u64>, i64)>,
) {
    let mut idx = 0;
    while idx < bytes.len() {
        let Some(field) = read_proto_field(bytes, &mut idx) else {
            return;
        };
        path.push(field.number);
        if let Some(v) = field.varint
            && (1_700_000_000..=2_100_000_000).contains(&v)
        {
            resets.push((path.clone(), v as i64));
        } else if let Some(msg) = field.message
            && is_known_billing_path(path)
        {
            scan_billing(msg, path, percents, resets);
        } else if let Some(f) = field.fixed32
            && field.number == 1
            && f.is_finite()
            && (0.0..=100.0).contains(&f)
        {
            percents.push((path.len(), f));
        }
        path.pop();
    }
}

fn decode_grpc_web(
    source: &QuotaSource,
    data: &[u8],
    header_status: Option<(i32, &str)>,
    now_ts: i64,
) -> Result<Vec<QuotaSnapshot>, String> {
    if let Some((code, msg)) = header_status
        && code != 0
    {
        return Err(map_grpc_error(code, msg));
    }
    let (frames, trailer) = grpc_web_frames(data);
    if let Some((code, msg)) = trailer
        && code != 0
    {
        return Err(map_grpc_error(code, &msg));
    }
    let payloads: Vec<&[u8]> = if frames.is_empty() && !data.is_empty() {
        vec![data]
    } else {
        frames
    };
    if payloads.is_empty() {
        return Err("Grok 账单接口返回空数据".into());
    }
    let mut percents = Vec::new();
    let mut resets = Vec::new();
    let mut path = Vec::new();
    for p in payloads {
        scan_billing(p, &mut path, &mut percents, &mut resets);
    }
    percents.sort_by_key(|(depth, _)| *depth);
    let used_pct = percents
        .first()
        .map(|(_, p)| f64::from(*p))
        .ok_or("Grok 账单接口未返回有效的额度百分比")?;
    let reset_ts = resets
        .iter()
        .filter(|(p, ts)| *ts > now_ts && p.as_slice() == [1, 5, 1])
        .map(|(_, ts)| *ts)
        .min()
        .or_else(|| {
            resets
                .iter()
                .filter(|(_, ts)| *ts > now_ts)
                .map(|(_, ts)| *ts)
                .min()
        });
    Ok(vec![
        Window {
            label: "订阅额度".into(),
            seconds: None,
            remaining: (100.0 - used_pct).clamp(0.0, 100.0),
            reset: reset_ts,
        }
        .into_snapshot(source, ACCENT),
    ])
}

pub(crate) fn query(
    source: &QuotaSource,
    credential: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let trimmed = credential.trim();
    if is_cookie_credential(trimmed) {
        let cookie = cookie_header(trimmed)?;
        let url = Url::parse(GRPC_WEB_ENDPOINT).expect("valid Grok gRPC-Web URL");
        let resp = request_status(
            &url,
            Some(&[0x00, 0x00, 0x00, 0x00, 0x02, 0x08, 0x00]),
            &[
                ("Origin", "https://grok.com"),
                ("Referer", "https://grok.com/?_s=usage"),
                ("Accept", "*/*"),
                ("Content-Type", "application/grpc-web+proto"),
                ("x-grpc-web", "1"),
                ("x-user-agent", "connect-es/2.1.1"),
                ("User-Agent", "Lumi"),
                ("Cookie", cookie),
            ],
            cancelled,
        )?;
        match resp.status {
            200 => {
                let header_status = resp
                    .grpc_status
                    .map(|c| (c, resp.grpc_message.as_deref().unwrap_or("")));
                decode_grpc_web(
                    source,
                    &resp.body,
                    header_status,
                    crate::local_readers::now()
                        .ok_or("系统时间无效")?
                        .timestamp(),
                )
            }
            401 | 403 => Err("Grok 登录凭据无效或已过期，请更新 Cookie 或 access_token".into()),
            429 => Err("Grok 请求频率受限，请稍后重试".into()),
            500..=599 => Err("Grok 服务暂不可用".into()),
            _ => Err("Grok 账单请求失败".into()),
        }
    } else {
        let parsed_token;
        let token = if trimmed.starts_with('{') {
            let json: Value =
                serde_json::from_str(trimmed).map_err(|_| "Grok 凭据 JSON 格式无效")?;
            parsed_token = json["access_token"]
                .as_str()
                .or_else(|| json["accessToken"].as_str())
                .map(str::to_owned)
                .ok_or("Grok 凭据 JSON 缺少 access_token")?;
            parsed_token.as_str()
        } else {
            trimmed
        };
        if !valid_token(token) {
            return Err("Grok Token 格式无效".into());
        }
        let url = Url::parse(CLI_PROXY_ENDPOINT).expect("valid Grok CLI proxy URL");
        let auth = format!("Bearer {token}");
        let resp = request_status(
            &url,
            None,
            &[
                ("Authorization", &auth),
                ("x-xai-token-auth", "xai-grok-cli"),
                ("Accept", "application/json"),
                ("User-Agent", "Lumi"),
            ],
            cancelled,
        )?;
        match resp.status {
            200 => {
                let value: Value =
                    serde_json::from_slice(&resp.body).map_err(|_| "Grok 返回的 JSON 无效")?;
                decode_cli_proxy(source, &value)
            }
            401 | 403 => Err("Grok CLI access_token 无效或已过期".into()),
            429 => Err("Grok 请求频率受限，请稍后重试".into()),
            500..=599 => Err("Grok 服务暂不可用".into()),
            _ => Err("Grok 额度请求失败".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "grok".into(),
            account_label: "Grok".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn decodes_cli_proxy_usage_products_and_prepaid_balance() {
        let payload = json!({
            "config": {
                "creditUsagePercent": 35.0,
                "currentPeriod": {
                    "start": "2027-01-01T00:00:00Z",
                    "end": "2027-02-01T00:00:00Z"
                },
                "productUsage": [{"product": "GrokBuild", "usagePercent": 20.0}],
                "prepaidBalance": {"val": "1250"}
            }
        });
        let items = decode_cli_proxy(&source(), &payload).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].used, 35.0);
        assert_eq!(items[1].used, 20.0);
        assert_eq!((items[2].used, items[2].unit.as_str()), (12.5, "USD"));
    }

    #[test]
    fn decodes_cli_proxy_on_demand_fallback() {
        let payload = json!({
            "config": {
                "onDemandCap": {"val": 100},
                "onDemandUsed": {"val": 25},
                "billingPeriodEnd": "2027-02-01T00:00:00Z"
            }
        });
        let items = decode_cli_proxy(&source(), &payload).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].used, 25.0);
    }

    #[test]
    fn decodes_grpc_web_frame_and_maps_status_16_error() {
        // Inner message [1]: field 1 (fixed32) = 42.5
        let mut inner = vec![0x0d];
        inner.extend_from_slice(&42.5_f32.to_le_bytes());
        // Outer message: field 1 (length-delimited) = inner
        let mut proto = vec![0x0a, inner.len() as u8];
        proto.extend_from_slice(&inner);
        // gRPC-Web data frame
        let mut frame = vec![0x00];
        frame.extend_from_slice(&(proto.len() as u32).to_be_bytes());
        frame.extend_from_slice(&proto);

        let items = decode_grpc_web(&source(), &frame, None, 1_750_000_000).unwrap();
        assert_eq!(items.len(), 1);
        assert!((items[0].used - 42.5).abs() < 0.01);

        let err = map_grpc_error(16, "no-credentials presented");
        assert!(err.contains("Grok CLI access_token"));
    }
}
