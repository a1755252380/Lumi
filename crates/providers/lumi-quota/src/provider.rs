use lumi_core::{config::QuotaSource, event::{QuotaSnapshot, QuotaStatus}};
use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::Value;

pub trait QuotaProvider {
    fn read(&self, source: &QuotaSource, cancelled: &dyn Fn() -> bool) -> Vec<QuotaSnapshot>;
}

pub(crate) fn number(value: &Value) -> Option<f64> {
    value.as_f64().or_else(|| value.as_str()?.parse().ok()).filter(|n| n.is_finite() && *n >= 0.0)
}

pub(crate) fn reset(value: &Value) -> Option<String> {
    if let Some(date) = value.as_str()
        && let Ok(date) = DateTime::parse_from_rfc3339(date)
    {
        return Some(date.to_rfc3339_opts(SecondsFormat::Secs, true));
    }
    let mut timestamp = number(value)? as i64;
    if timestamp >= 10_000_000_000 {
        timestamp /= 1000;
    }
    DateTime::<Utc>::from_timestamp(timestamp, 0).map(|date| date.to_rfc3339_opts(SecondsFormat::Secs, true))
}

pub(crate) fn snapshot(
    source: &QuotaSource, suffix: &str, used: f64, limit: f64, unit: &str,
    reset_at: Option<String>, accent_rgb: Option<[u8; 3]>,
) -> QuotaSnapshot {
    let status = if limit > 0.0 && used >= limit {
        QuotaStatus::Exhausted
    } else if limit > 0.0 && used / limit >= 0.8 {
        QuotaStatus::Warning
    } else {
        QuotaStatus::Ok
    };
    let account_label = if suffix.is_empty() {
        source.account_label.clone()
    } else {
        format!("{} · {suffix}", source.account_label)
    };
    QuotaSnapshot {
        provider: source.provider.clone(), source_account: source.account_label.clone(),
        account_label, used, limit, unit: unit.into(),
        reset_at, window_seconds: None, balance_details: None, status, accent_rgb: source.accent_rgb.or(accent_rgb),
    }
}

pub(crate) fn error(source: &QuotaSource, message: &str) -> QuotaSnapshot {
    let mut item = snapshot(source, "", 0.0, 0.0, "", None, None);
    item.status = QuotaStatus::Error(message.into());
    item
}
