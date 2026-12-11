use std::{
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use chrono::{DateTime, Days, Utc};
use serde_json::Value;

use crate::provider::{QuotaProvider, number, reset, snapshot};

const JSON_CAP: u64 = 1024 * 1024;
const LOG_TAIL: u64 = 192 * 1024;

pub(crate) struct Local;

impl QuotaProvider for Local {
    fn read(&self, source: &QuotaSource, cancelled: &dyn Fn() -> bool) -> Vec<QuotaSnapshot> {
        if cancelled() {
            return Vec::new();
        }
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from);
        let path = source.endpoint.as_deref().map(PathBuf::from);
        let items = match source.provider.trim().to_ascii_lowercase().as_str() {
            "claude" | "claude_local" => {
                claude_local(source, path.as_deref(), home.as_deref(), cancelled)
            }
            "antigravity" | "antigravity_local" => {
                let explicit = path.is_some();
                let cache = path
                    .or_else(|| std::env::var_os("AGY_HUD_QUOTA_CACHE").map(PathBuf::from));
                let parse = |value: &Value| antigravity_windows(source, value);
                let cached = match cache {
                    Some(file) => json(&file).map_or_else(Vec::new, |value| parse(&value)),
                    None => home.map_or_else(Vec::new, |home| {
                        let cache_root = std::env::var_os("XDG_CACHE_HOME")
                            .map_or_else(|| home.join(".cache"), PathBuf::from);
                        first_cached_quota(
                            [
                                cache_root.join("agy-hud/quota_cache.json"),
                                home.join(".gemini/antigravity-cli/scratch/agy-hud/quota_cache.json"),
                            ],
                            parse,
                        )
                    }),
                };
                if !cached.is_empty() || explicit {
                    cached
                } else {
                    crate::protocols::antigravity::query(source, cancelled).unwrap_or_default()
                }
            }
            "gemini" | "gemini_local" => {
                let cache = path
                    .or_else(|| std::env::var_os("GEMINI_QUOTA_CACHE").map(PathBuf::from));
                let parse = |value: &Value| gemini_windows(source, value);
                match cache {
                    Some(file) => json(&file).map_or_else(Vec::new, |value| parse(&value)),
                    None => home.map_or_else(Vec::new, |home| {
                        first_cached_quota(
                            [
                                ".gemini/quota_cache.json",
                                ".gemini/usage.json",
                                ".cache/gemini-cli/quota_cache.json",
                                ".gemini/antigravity-cli/scratch/gemini_quota.json",
                            ]
                            .map(|path| home.join(path)),
                            parse,
                        )
                    }),
                }
            }
            "codex" | "codex_local" => {
                let data = if let Some(file) = path {
                    json(&file).or_else(|| latest_limits(&file))
                } else {
                    let root = std::env::var_os("CODEX_HOME")
                        .map(PathBuf::from)
                        .or_else(|| home.map(|home| home.join(".codex")));
                    root.and_then(|root| codex(&root, cancelled))
                };
                data.map_or_else(Vec::new, |value| local_windows(source, &value))
            }
            _ => return Vec::new(),
        };
        if items.is_empty() && !cancelled() {
            return vec![crate::provider::error(source, "暂无可读取的本地额度数据")];
        }
        items
    }
}

fn first_cached_quota(
    paths: impl IntoIterator<Item = PathBuf>,
    parse: impl Fn(&Value) -> Vec<QuotaSnapshot>,
) -> Vec<QuotaSnapshot> {
    paths
        .into_iter()
        .filter_map(|path| json(&path))
        .map(|value| parse(&value))
        .find(|items| !items.is_empty())
        .unwrap_or_default()
}

fn antigravity_windows(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    if value.get("command").is_some() {
        return crate::protocols::antigravity::decode(source, value)
            .unwrap_or_else(|message| vec![crate::provider::error(source, &message)]);
    }
    let mut items = local_windows(source, value);
    for key in ["quota", "models"] {
        if let Some(buckets) = value.get(key).and_then(Value::as_object) {
            items.extend(buckets.iter().take(32).filter_map(|(label, row)| {
                if row["disabled"].as_bool() == Some(true) {
                    return None;
                }
                let remaining = number(&row["remaining_fraction"])
                    .or_else(|| number(&row["remainingFraction"]))?;
                if remaining > 1.0 {
                    return None;
                }
                let reset_at = reset(&row["reset_time"]).or_else(|| reset(&row["resetTime"]));
                Some(snapshot(
                    source,
                    label,
                    (1.0 - remaining) * 100.0,
                    100.0,
                    "%",
                    reset_at,
                    Some([95, 146, 230]),
                ))
            }));
        }
    }
    items
}

fn gemini_windows(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    let accent = Some([66, 133, 244]);
    let mut items = local_windows(source, value);
    for item in &mut items {
        item.accent_rgb = source.accent_rgb.or(accent);
    }
    let parse = |label: &str, row: &Value| {
        if row["disabled"].as_bool() == Some(true) {
            return None;
        }
        let used = number(&row["used_percent"])
            .or_else(|| number(&row["usedPercent"]))
            .or_else(|| {
                let remaining = number(&row["remaining_fraction"])
                    .or_else(|| number(&row["remainingFraction"]))?;
                (remaining <= 1.0).then_some((1.0 - remaining) * 100.0)
            })?;
        let reset_at = reset(&row["reset_time"]).or_else(|| reset(&row["resetTime"]));
        Some(snapshot(source, label, used, 100.0, "%", reset_at, accent))
    };
    for key in ["quota", "models", "buckets"] {
        let parsed: Vec<_> = match &value[key] {
            Value::Object(rows) => rows
                .iter()
                .take(32)
                .filter_map(|(label, row)| parse(label, row))
                .collect(),
            Value::Array(rows) => rows
                .iter()
                .take(32)
                .filter_map(|row| {
                    let label = ["name", "model", "model_id", "modelId", "label"]
                        .iter()
                        .find_map(|key| row[*key].as_str())?;
                    parse(label, row)
                })
                .collect(),
            _ => continue,
        };
        for item in parsed {
            // Prefer the Gemini fields when the generic reader recognized the same model.
            if let Some(previous) = items
                .iter_mut()
                .find(|old| old.account_label == item.account_label)
            {
                *previous = item;
            } else {
                items.push(item);
            }
        }
    }
    items
}

pub(crate) fn local_path(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    match path.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        }
        Some(Component::RootDir) => false,
        _ => true,
    }
}

pub(crate) fn json(file: &Path) -> Option<Value> {
    if !local_path(file) {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(file)
        .ok()?
        .take(JSON_CAP + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > JSON_CAP {
        return None;
    }
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes)).ok()
}

fn claude_local(
    source: &QuotaSource,
    path: Option<&Path>,
    home: Option<&Path>,
    cancelled: &dyn Fn() -> bool,
) -> Vec<QuotaSnapshot> {
    let read = |path: &Path| match path.file_name().and_then(|name| name.to_str()) {
        Some("config.json" | "plan-usage-history.json") => claude_desktop(source, path),
        Some("settings.json" | ".credentials.json") => {
            let record = path.with_file_name("daozai-usage.json");
            claude_code(source, &record)
        }
        _ => json(path).map_or_else(Vec::new, |value| {
            if value["version"] == 1 && value.get("rate_limits").is_some() {
                claude_code(source, path)
            } else {
                claude(source, &value)
            }
        }),
    };
    if let Some(path) = path {
        return read(path);
    }
    let code_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| home.map(|home| home.join(".claude")));
    let mut candidates = Vec::new();
    if let Some(dir) = &code_dir {
        candidates.push(dir.join("daozai-usage.json"));
    }
    for root in ["APPDATA", "LOCALAPPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
    {
        candidates.push(root.join("Claude/plan-usage-history.json"));
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        for (parent, suffix) in [
            ("Claude-Data", "plan-usage-history.json"),
            (
                "Packages",
                "LocalCache/Roaming/Claude/plan-usage-history.json",
            ),
        ] {
            if let Ok(entries) = fs::read_dir(local.join(parent)) {
                let mut paths: Vec<_> = entries
                    .flatten()
                    .take(1024)
                    .filter(|entry| {
                        entry
                            .file_name()
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .starts_with("claude_")
                    })
                    .map(|entry| entry.path().join(suffix))
                    .collect();
                paths.sort_unstable();
                candidates.extend(paths);
            }
        }
    }
    if let Some(dir) = code_dir {
        candidates.push(dir.join("stats-cache.json"));
    }
    candidates
        .into_iter()
        .take_while(|_| !cancelled())
        .map(|path| read(&path))
        .find(|items| !items.is_empty())
        .unwrap_or_default()
}

fn claude_desktop(source: &QuotaSource, path: &Path) -> Vec<QuotaSnapshot> {
    let config = path.with_file_name("config.json");
    let identity = || {
        let stamp = fs::metadata(&config).ok()?.modified().ok()?;
        let value = json(&config)?;
        let account = value["lastKnownAccountUuid"]
            .as_str()
            .filter(|id| !id.is_empty())?;
        Some((
            account.to_owned(),
            DateTime::<Utc>::from(stamp).timestamp_millis(),
        ))
    };
    let Some((account, login)) = identity() else {
        return Vec::new();
    };
    let Some(data) = json(&path.with_file_name("plan-usage-history.json")) else {
        return Vec::new();
    };
    if data["version"] != 2 {
        return Vec::new();
    }
    let Some(now) = now().map(|time| time.timestamp_millis()) else {
        return Vec::new();
    };
    let sample = data["samples"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|sample| sample["t"].as_i64().is_some_and(|t| t > login && t <= now))
        .max_by_key(|sample| sample["t"].as_i64());
    let Some(sample) = sample else {
        return Vec::new();
    };
    if !sample["org"].as_str().is_some_and(|org| !org.is_empty())
        || identity() != Some((account, login))
    {
        return Vec::new();
    }
    [("fh", "5 小时"), ("sd", "本周")]
        .into_iter()
        .filter_map(|(key, label)| {
            let used = number(&sample["u"][key]).filter(|used| *used <= 100.0)?;
            Some(snapshot(
                source,
                label,
                used,
                100.0,
                "%",
                None,
                Some([217, 119, 87]),
            ))
        })
        .collect()
}

fn claude_code(source: &QuotaSource, path: &Path) -> Vec<QuotaSnapshot> {
    let Some(dir) = path.parent() else {
        return Vec::new();
    };
    let config = dir.join(".claude.json");
    let config = if !config.is_file() && dir.file_name().is_some_and(|name| name == ".claude") {
        dir.with_file_name(".claude.json")
    } else {
        config
    };
    let identity = || {
        let value = json(&config)?;
        let account = &value["oauthAccount"];
        Some((
            account["accountUuid"].as_str()?.to_owned(),
            account["organizationUuid"].as_str()?.to_owned(),
        ))
    };
    let Some((account, org)) = identity() else {
        return Vec::new();
    };
    let Some(data) = json(path) else {
        return Vec::new();
    };
    if data["version"] != 1
        || account.is_empty()
        || org.is_empty()
        || data["account"] != account
        || data["organization"] != org
        || identity() != Some((account, org))
    {
        return Vec::new();
    }
    let Some(now) = now().map(|time| time.timestamp()) else {
        return Vec::new();
    };
    if !data["at"]
        .as_i64()
        .is_some_and(|time| time > 0 && time <= now + 60)
    {
        return Vec::new();
    }
    [("five_hour", "5 小时"), ("seven_day", "本周")]
        .into_iter()
        .filter_map(|(key, label)| {
            let row = &data["rate_limits"][key];
            let used = number(&row["used_percentage"]).filter(|used| *used <= 100.0)?;
            if crate::protocols::reset(&row["resets_at"]).is_some_and(|time| time <= now) {
                return None;
            }
            Some(snapshot(
                source,
                label,
                used,
                100.0,
                "%",
                reset(&row["resets_at"]),
                Some([217, 119, 87]),
            ))
        })
        .collect()
}

fn claude(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    let windows = local_windows(source, value);
    if !windows.is_empty() {
        return windows;
    }
    let Some(daily) = value["dailyModelTokens"].as_array() else {
        return Vec::new();
    };
    let Some(today) = now().map(|date| date.date_naive()) else {
        return Vec::new();
    };
    let cutoff = today
        .checked_sub_days(Days::new(6))
        .unwrap_or(today)
        .to_string();
    let total: f64 = daily
        .iter()
        .filter(|row| {
            row["date"]
                .as_str()
                .is_some_and(|date| date >= cutoff.as_str())
        })
        .filter_map(|row| row["tokensByModel"].as_object())
        .flat_map(|counts| counts.values().filter_map(number))
        .sum();
    vec![snapshot(
        source,
        "近 7 天",
        total,
        0.0,
        "tokens",
        None,
        Some([220, 135, 100]),
    )]
}

pub(crate) fn now() -> Option<DateTime<Utc>> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
    DateTime::<Utc>::from_timestamp(now.as_secs() as i64, 0)
}

fn codex(root: &Path, cancelled: &dyn Fn() -> bool) -> Option<Value> {
    if !local_path(root) {
        return None;
    }
    let today = now()?.date_naive();
    for days_ago in 0..7 {
        if cancelled() {
            break;
        }
        let date = today.checked_sub_days(Days::new(days_ago))?;
        let directory = root
            .join("sessions")
            .join(date.format("%Y/%m/%d").to_string());
        let Ok(entries) = fs::read_dir(directory) else {
            continue;
        };
        let mut logs: Vec<_> = entries
            .filter_map(Result::ok)
            .take(128)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "jsonl")
            })
            .collect();
        logs.sort_unstable_by(|left, right| right.cmp(left));
        for file in logs.into_iter().take(12) {
            if cancelled() {
                return None;
            }
            if let Some(usage) = latest_limits(&file) {
                return Some(usage);
            }
        }
    }
    None
}

fn latest_limits(path: &Path) -> Option<Value> {
    if !local_path(path) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)))
        .ok()?;
    let mut data = Vec::new();
    file.take(LOG_TAIL).read_to_end(&mut data).ok()?;
    data.rsplit(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .find_map(|mut event| {
            let limits = event.pointer_mut("/payload/rate_limits")?.take();
            if limits.is_object() {
                Some(limits)
            } else {
                None
            }
        })
}

pub(crate) fn local_windows(source: &QuotaSource, value: &Value) -> Vec<QuotaSnapshot> {
    if value["rate_limit"].is_object() {
        return crate::protocols::subscriptions::codex(source, value);
    }
    let value = value.get("rate_limits").unwrap_or(value);
    let mut result: Vec<_> = [
        ("primary", "短时"),
        ("secondary", "长期"),
        ("five_hour", "5 小时"),
        ("seven_day", "7 天"),
    ]
    .into_iter()
    .filter_map(|(key, label)| {
        let row = value.get(key)?;
        let used = number(&row["used_percent"]).or_else(|| number(&row["utilization"]))?;
        let seconds = match key {
            "five_hour" => Some(18_000),
            "seven_day" => Some(604_800),
            _ => row["limit_window_seconds"].as_i64()
                .or_else(|| row["window_minutes"].as_i64()?.checked_mul(60))
                .filter(|&seconds| seconds > 0),
        };
        let cadence = seconds.map(|seconds| crate::protocols::cadence(Some(seconds)));
        let mut item = snapshot(
            source,
            cadence.as_deref().unwrap_or(label),
            used,
            100.0,
            "%",
            reset(&row["resets_at"]).or_else(|| reset(&row["reset_at"])),
            Some([87, 182, 151]),
        );
        item.window_seconds = seconds;
        Some(item)
    })
    .collect();
    if let Some(models) = value.get("models").and_then(Value::as_array) {
        result.extend(models.iter().take(32).filter_map(|row| {
            if row["disabled"].as_bool() == Some(true) {
                return None;
            }
            let label = row["name"].as_str().or_else(|| row["model"].as_str())?;
            let remaining = number(&row["remainingFraction"])?;
            if remaining > 1.0 {
                return None;
            }
            Some(snapshot(
                source,
                label,
                (1.0 - remaining) * 100.0,
                100.0,
                "%",
                reset(&row["resetTime"]),
                None,
            ))
        }));
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_gemini_object_and_array_buckets_without_duplicate_models() {
        let source = QuotaSource {
            provider: "gemini_local".into(),
            account_label: "Gemini".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let items = gemini_windows(
            &source,
            &json!({
                "primary": {"used_percent": 10},
                "models": [
                    {"name": "Flash", "remainingFraction": 0.5, "reset_time": 1790000000},
                    {"name": "Disabled", "remainingFraction": 0.75, "disabled": true}
                ],
                "quota": {"Pro": {"remaining_fraction": 0.25}},
                "buckets": [{"modelId": "Lite", "usedPercent": 12}, {"model": "Invalid", "remainingFraction": 2}]
            }),
        );
        assert_eq!(
            items.iter().map(|item| item.used).collect::<Vec<_>>(),
            [10.0, 50.0, 75.0, 12.0]
        );
        assert!(items[1].reset_at.is_some());
        assert!(
            items
                .iter()
                .all(|item| item.accent_rgb == Some([66, 133, 244]))
        );
    }

    #[test]
    fn skips_an_empty_cache_before_a_usable_cache() {
        let dir = std::env::temp_dir().join(format!("lumi-quota-gemini-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let empty = dir.join("quota_cache.json");
        let usable = dir.join("usage.json");
        fs::write(&empty, "{}").unwrap();
        fs::write(&usable, r#"{"buckets":[{"modelId":"Flash","remainingFraction":0.75}]}"#).unwrap();

        let source = QuotaSource {
            provider: "gemini_local".into(),
            account_label: "Gemini".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let items = first_cached_quota([empty.clone(), usable.clone()], |value| {
            gemini_windows(&source, value)
        });

        fs::remove_file(empty).unwrap();
        fs::remove_file(usable).unwrap();
        fs::remove_dir(dir).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].used, 25.0);
    }

    #[test]
    fn reads_only_explicit_local_usage_windows() {
        let source = QuotaSource {
            provider: "codex".into(),
            account_label: "Work".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        };
        let values = local_windows(
            &source,
            &json!({"primary":{"used_percent":82.7,"window_minutes":300,"resets_at":1790000000},
                    "secondary":{"used_percent":9,"window_minutes":10080}}),
        );
        assert_eq!(values.len(), 2);
        assert_eq!(values[0].used, 82.7);
        assert!(values[0].reset_at.is_some());
        assert_eq!(values[0].window_seconds, Some(18_000));
        assert_eq!(values[0].account_label, "Work · 5 小时");
        assert_eq!(values[1].window_seconds, Some(604_800));
        assert!(local_windows(&source, &json!({"auth":{"token":"unused"}})).is_empty());
    }
}
