//! Shared normalization for the imported quota protocols.
use lumi_core::{
    config::QuotaSource,
    event::{QuotaSnapshot, QuotaStatus},
};
use serde_json::Value;

use crate::provider::{reset as format_reset, snapshot};

pub(crate) mod alibaba_token_plan;
pub(crate) mod antigravity;
pub(crate) mod codex_cli;
pub(crate) mod copilot;
pub(crate) mod cursor;
pub(crate) mod doubao;
pub(crate) mod gemini;
pub(crate) mod google_quota;
pub(crate) mod grok;
pub(crate) mod kiro;
pub(crate) mod mimo;
pub(crate) mod openrouter;
pub(crate) mod plans;
pub(crate) mod qoder;
pub(crate) mod relay;
pub(crate) mod subscriptions;
pub(crate) mod trae_cn;
pub(crate) mod volcengine_ark;

#[derive(Debug)]
struct Window {
    label: String,
    seconds: Option<i64>,
    remaining: f64,
    reset: Option<i64>,
}

impl Window {
    fn into_snapshot(self, source: &QuotaSource, accent: [u8; 3]) -> QuotaSnapshot {
        let mut item = snapshot(
            source,
            &self.label,
            (100.0 - self.remaining).max(0.0),
            100.0,
            "%",
            timestamp(self.reset),
            Some(accent),
        );
        item.window_seconds = self.seconds;
        if self.remaining <= 0.0 {
            item.status = QuotaStatus::Exhausted;
        } else if item.status == QuotaStatus::Exhausted {
            item.status = QuotaStatus::Warning;
        }
        item
    }
}

fn timestamp(value: Option<i64>) -> Option<String> {
    format_reset(&Value::from(value.filter(|time| *time > 0)?))
}

pub(crate) fn reset(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .filter(|n| *n > 0)
        .map(|n| if n >= 10_000_000_000 { n / 1000 } else { n })
        .or_else(|| {
            chrono::DateTime::parse_from_rfc3339(value.as_str()?)
                .ok()
                .map(|date| date.timestamp())
        })
}

pub(crate) fn cadence(seconds: Option<i64>) -> String {
    match seconds {
        Some(18_000) => "5 小时".into(),
        Some(604_800) => "本周".into(),
        Some(86_400) => "今日".into(),
        Some(s) if s >= 86_400 && s % 86_400 == 0 => format!("{} 天", s / 86_400),
        Some(s) if s >= 3600 && s % 3600 == 0 => format!("{} 小时", s / 3600),
        Some(s) if s >= 60 => format!("{} 分钟", s / 60),
        _ => "额度周期".into(),
    }
}

fn balance(
    source: &QuotaSource,
    label: &str,
    remaining: f64,
    unit: &str,
    expires: Option<i64>,
    accent: [u8; 3],
) -> QuotaSnapshot {
    let mut item = snapshot(
        source,
        label,
        remaining,
        0.0,
        unit,
        timestamp(expires),
        Some(accent),
    );
    if remaining <= 0.0 {
        item.status = QuotaStatus::Exhausted;
    }
    item
}
