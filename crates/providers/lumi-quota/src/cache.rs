use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use lumi_core::{
    config::{AppConfig, QuotaSource},
    event::{QuotaSnapshot, QuotaStatus},
};
use serde_json::{Value, json};

const CACHE_FILE: &str = "ai-quota-cache.json";

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct SourceKey {
    pub provider: String,
    pub account_label: String,
    pub endpoint: Option<String>,
    pub credential: Option<String>,
}

impl SourceKey {
    pub fn from_source(source: &QuotaSource) -> Self {
        Self {
            provider: source.provider.trim().to_ascii_lowercase(),
            account_label: source.account_label.clone(),
            endpoint: source.endpoint.clone(),
            credential: source.credential.clone(),
        }
    }

    pub fn cacheable(&self) -> bool {
        !matches!(
            self.provider.as_str(),
            "antigravity"
                | "antigravity_local"
                | "antigravity_cli"
                | "codex_cli"
                | "alibaba_token_plan"
                | "volcengine_ark"
                | "zcode"
        )
    }

    fn storage_key(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.provider,
            self.account_label,
            self.endpoint.as_deref().unwrap_or(""),
            self.credential.as_deref().unwrap_or("")
        )
    }
}

pub(crate) struct QuotaCache {
    path: PathBuf,
    entries: HashMap<String, Vec<QuotaSnapshot>>,
}

impl QuotaCache {
    pub fn load_default() -> Self {
        Self::load(AppConfig::data_dir().join(CACHE_FILE))
    }

    pub fn load(path: PathBuf) -> Self {
        let mut entries = HashMap::new();
        if let Ok(bytes) = fs::read(&path)
            && let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(&bytes)
        {
            for (key, value) in map {
                if let Some(snapshots) = decode_entry(&value)
                    && !snapshots.is_empty()
                {
                    entries.insert(key, snapshots);
                }
            }
        }
        Self { path, entries }
    }

    pub fn get(&self, source: &QuotaSource) -> Option<Vec<QuotaSnapshot>> {
        let key = SourceKey::from_source(source);
        if !key.cacheable() {
            return None;
        }
        self.entries.get(&key.storage_key()).cloned()
    }

    pub fn update(&mut self, source: &QuotaSource, snapshots: &[QuotaSnapshot]) -> bool {
        let key = SourceKey::from_source(source);
        if !key.cacheable() {
            return false;
        }
        let valid: Vec<QuotaSnapshot> = snapshots
            .iter()
            .filter(|item| !matches!(item.status, QuotaStatus::Error(_)))
            .cloned()
            .collect();
        if valid.is_empty() {
            return false;
        }
        let storage = key.storage_key();
        if self.entries.get(&storage).is_some_and(|existing| existing == &valid) {
            return false;
        }
        self.entries.insert(storage, valid);
        true
    }

    pub fn save(&self) {
        let _ = self.save_to(&self.path);
    }

    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        let mut root = serde_json::Map::new();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_secs() as i64);
        for (key, items) in &self.entries {
            root.insert(
                key.clone(),
                json!({
                    "at": now,
                    "snapshots": items.iter().map(encode_snapshot).collect::<Vec<_>>(),
                }),
            );
        }
        let bytes = serde_json::to_vec(&Value::Object(root))
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error))?;
        AppConfig::atomic_write(path, &bytes)
    }
}

fn encode_snapshot(item: &QuotaSnapshot) -> Value {
    let status = match &item.status {
        QuotaStatus::Ok => "ok",
        QuotaStatus::Warning => "warning",
        QuotaStatus::Exhausted => "exhausted",
        QuotaStatus::Error(_) => "error",
    };
    json!({
        "provider": item.provider,
        "source_account": item.source_account,
        "account_label": item.account_label,
        "used": item.used,
        "limit": item.limit,
        "unit": item.unit,
        "reset_at": item.reset_at,
        "window_seconds": item.window_seconds,
        "balance_details": item.balance_details.map(|details| json!({
            "granted": details.granted,
            "topped_up": details.topped_up,
        })),
        "status": status,
        "accent_rgb": item.accent_rgb,
    })
}

fn decode_entry(value: &Value) -> Option<Vec<QuotaSnapshot>> {
    let at = value.get("at")?.as_i64()?;
    if at <= 0 {
        return None;
    }
    let arr = value.get("snapshots")?.as_array()?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let status = match item.get("status")?.as_str()? {
            "ok" => QuotaStatus::Ok,
            "warning" => QuotaStatus::Warning,
            "exhausted" => QuotaStatus::Exhausted,
            _ => continue,
        };
        let accent_rgb = item.get("accent_rgb").and_then(|rgb| {
            let a = rgb.as_array()?;
            if a.len() == 3 {
                Some([
                    u8::try_from(a[0].as_u64()?).ok()?,
                    u8::try_from(a[1].as_u64()?).ok()?,
                    u8::try_from(a[2].as_u64()?).ok()?,
                ])
            } else {
                None
            }
        });
        out.push(QuotaSnapshot {
            provider: item.get("provider")?.as_str()?.to_owned(),
            source_account: item.get("source_account")?.as_str()?.to_owned(),
            account_label: item.get("account_label")?.as_str()?.to_owned(),
            used: item.get("used")?.as_f64()?,
            limit: item.get("limit")?.as_f64()?,
            unit: item.get("unit")?.as_str()?.to_owned(),
            reset_at: item.get("reset_at").and_then(Value::as_str).map(str::to_owned),
            window_seconds: item.get("window_seconds").and_then(Value::as_i64),
            balance_details: item.get("balance_details").filter(|details| details.is_object()).map(|details| {
                lumi_core::event::QuotaBalanceDetails {
                    granted: details.get("granted").and_then(crate::provider::number),
                    topped_up: details.get("topped_up").and_then(crate::provider::number),
                }
            }),
            status,
            accent_rgb,
        });
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_persists_valid_snapshots_isolates_accounts_and_skips_antigravity() {
        let path = std::env::temp_dir().join(format!(
            "lumi-quota-cache-test-{}.json",
            std::process::id()
        ));
        let _ = fs::remove_file(&path);
        let src_a = QuotaSource {
            provider: "deepseek".into(),
            account_label: "Work".into(),
            endpoint: None,
            credential: Some("cred-a".into()),
            accent_rgb: None,
        };
        let src_b = QuotaSource {
            credential: Some("cred-b".into()),
            ..src_a.clone()
        };
        let ag = QuotaSource {
            provider: "antigravity_cli".into(),
            account_label: "AG".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let snap = QuotaSnapshot {
            provider: "deepseek".into(),
            source_account: "Work".into(),
            account_label: "Work".into(),
            used: 12.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: None,
            window_seconds: Some(18_000),
            balance_details: None,
            status: QuotaStatus::Ok,
            accent_rgb: Some([16, 163, 127]),
        };

        let mut cache = QuotaCache::load(path.clone());
        assert!(cache.update(&src_a, std::slice::from_ref(&snap)));
        assert!(!cache.update(&ag, std::slice::from_ref(&snap)));
        cache.save();

        let reloaded = QuotaCache::load(path.clone());
        assert_eq!(reloaded.get(&src_a), Some(vec![snap]));
        assert_eq!(reloaded.get(&src_b), None);
        assert_eq!(reloaded.get(&ag), None);
        for cli in ["codex_cli", "alibaba_token_plan", "volcengine_ark"] {
            assert!(!SourceKey::from_source(&QuotaSource {
                provider: cli.into(),
                ..ag.clone()
            })
            .cacheable());
        }
        let _ = fs::remove_file(&path);
    }
}
