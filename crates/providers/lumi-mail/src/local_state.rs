use std::{
    collections::{HashMap, HashSet},
    fs, io,
    path::PathBuf,
};

use lumi_core::config::{AppConfig, MailAccount};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const MAX_RECORDS: usize = 500;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalMailState {
    /// Key -> true (read) / false (unread)
    pub read_overrides: HashMap<String, bool>,
    /// Keys moved to local trash
    pub trashed: HashSet<String>,
}

fn state_path() -> io::Result<PathBuf> {
    Ok(AppConfig::path()?.with_file_name("mail-local-state.json"))
}

pub fn load() -> LocalMailState {
    let Ok(path) = state_path() else {
        return LocalMailState::default();
    };
    let Ok(bytes) = fs::read(path) else {
        return LocalMailState::default();
    };
    serde_json::from_slice(&bytes).unwrap_or_default()
}

pub fn save(state: &LocalMailState) -> io::Result<()> {
    let mut trimmed = state.clone();
    if trimmed.read_overrides.len() > MAX_RECORDS {
        let excess = trimmed.read_overrides.len() - MAX_RECORDS;
        let keys: Vec<String> = trimmed.read_overrides.keys().take(excess).cloned().collect();
        for key in keys {
            trimmed.read_overrides.remove(&key);
        }
    }
    if trimmed.trashed.len() > MAX_RECORDS {
        let excess = trimmed.trashed.len() - MAX_RECORDS;
        let keys: Vec<String> = trimmed.trashed.iter().take(excess).cloned().collect();
        for key in keys {
            trimmed.trashed.remove(&key);
        }
    }
    AppConfig::atomic_write(&state_path()?, &serde_json::to_vec_pretty(&trimmed)?)
}

pub fn entry_key(account: &MailAccount, message_key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(account.host.as_bytes());
    hasher.update(b"\0");
    hasher.update(account.credential.as_bytes());
    let digest = hasher.finalize();
    let prefix = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5]
    );
    format!("{prefix}:{message_key}")
}

impl LocalMailState {
    pub fn effective_seen(&self, key: &str, server_seen: bool) -> bool {
        self.read_overrides.get(key).copied().unwrap_or(server_seen)
    }

    pub fn is_trashed(&self, key: &str) -> bool {
        self.trashed.contains(key)
    }

    pub fn set_seen(&mut self, key: String, seen: bool) {
        self.read_overrides.insert(key, seen);
    }

    pub fn set_trashed(&mut self, key: String, trashed: bool) {
        if trashed {
            self.trashed.insert(key);
        } else {
            self.trashed.remove(&key);
        }
    }
}
