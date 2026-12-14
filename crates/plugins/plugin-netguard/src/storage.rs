use std::io;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use serde::{Deserialize, Serialize};

const RULES_FILE: &str = "rules.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuleState {
    Blocked,
    TempAllowed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ManagedApp {
    pub id: String,
    pub name: String,
    pub exe_path: String,
    pub rule_name: String,
    pub state: RuleState,
    /// 临时放行开始时间戳（秒）
    pub allow_started_at: Option<u64>,
    /// 临时放行截止时间戳（秒）
    pub allow_until: Option<u64>,
    /// 可选绑定的 GitHub 仓库（格式: owner/repo）
    pub github_repo: String,
    /// 本地当前版本号
    pub current_version: String,
    /// 最近检测到的 GitHub 最新版本号
    pub latest_version: String,
    /// 最新版发布页 URL
    pub release_url: String,
    /// 上次检查更新的时间戳（秒）
    pub last_checked_at: Option<u64>,
}

impl ManagedApp {
    pub fn remaining_seconds(&self, now: u64) -> Option<u64> {
        if self.state != RuleState::TempAllowed {
            return None;
        }
        self.allow_until.map(|until| until.saturating_sub(now))
    }

    pub fn has_update(&self) -> bool {
        if self.latest_version.is_empty() || self.current_version.is_empty() {
            return false;
        }
        is_newer_version(&self.current_version, &self.latest_version)
    }
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct RuleStore {
    pub apps: Vec<ManagedApp>,
}

pub fn now_epoch_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn make_rule_name(group: &str, app_id: &str) -> String {
    format!("[{group}] Block - {app_id}")
}

pub fn make_app_id(exe_path: &str) -> String {
    let stem = PathBuf::from(exe_path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("app")
        .to_lowercase();
    let clean: String = stem
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let hash = simple_fnv1a(exe_path.to_lowercase().as_bytes());
    format!("{}-{:08x}", clean.trim_matches('-'), hash)
}

fn simple_fnv1a(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for &b in bytes {
        hash ^= b as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

pub fn load_store(data_dir: Option<&PathBuf>) -> RuleStore {
    let Some(path) = store_path(data_dir) else {
        return RuleStore::default();
    };
    let Ok(raw) = std::fs::read_to_string(path) else {
        return RuleStore::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

pub fn save_store(data_dir: Option<&PathBuf>, store: &RuleStore) -> io::Result<()> {
    let Some(path) = store_path(data_dir) else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    let data = serde_json::to_string_pretty(store)
        .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    std::fs::write(&tmp, data)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

fn store_path(data_dir: Option<&PathBuf>) -> Option<PathBuf> {
    data_dir.map(|d| d.join(RULES_FILE))
}

/// 比较语义化版本号（自动忽略前缀 v/V）
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split(|c: char| c == '.' || c == '-' || c == '+')
            .filter_map(|part| part.parse::<u64>().ok())
            .collect()
    };
    let c = parse(current);
    let l = parse(latest);
    if c.is_empty() || l.is_empty() {
        return current.trim().trim_start_matches(['v', 'V'])
            != latest.trim().trim_start_matches(['v', 'V']);
    }
    let len = c.len().max(l.len());
    for i in 0..len {
        let cv = *c.get(i).unwrap_or(&0);
        let lv = *l.get(i).unwrap_or(&0);
        if lv > cv {
            return true;
        }
        if lv < cv {
            return false;
        }
    }
    false
}
