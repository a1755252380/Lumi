use std::{collections::HashMap, fs, io, path::PathBuf};

use lumi_core::config::{AppConfig, MailAccount};
use serde::{Deserialize, Serialize};

use crate::{
    inbox::{Entry, Inbox, MessageId},
    local_state,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
enum CachedId {
    Imap { validity: u32, uid: u32 },
    Gmail(String),
}

/// 仅缓存邮件列表元数据（不落盘正文与验证码明文，兼顾冷启动秒开与隐私安全）。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedEntry {
    subject: String,
    sender: String,
    date: String,
    seen: bool,
    trashed: bool,
    has_otp: bool,
    state_key: String,
    id: CachedId,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CacheStore {
    accounts: HashMap<String, Vec<CachedEntry>>,
}

fn cache_path() -> PathBuf {
    AppConfig::data_dir()
        .join("cache")
        .join("mail-inbox-cache.json")
}

fn load_store() -> CacheStore {
    let path = cache_path();
    fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn save_store(store: &CacheStore) -> io::Result<()> {
    let path = cache_path();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec(store).map_err(io::Error::other)?;
    AppConfig::atomic_write(&path, &bytes)
}

pub(crate) fn load_account(account: &MailAccount) -> Option<Inbox> {
    let store = load_store();
    let cached = store.accounts.get(&account.credential)?;
    let local = local_state::load();
    let entries: Vec<Entry> = cached
        .iter()
        .map(|item| {
            let seen = local.effective_seen(&item.state_key, item.seen);
            let trashed = local.is_trashed(&item.state_key);
            let otp_hint = crate::inbox::cached_otp_hint(&item.state_key)
                .or_else(|| item.has_otp.then(|| "••••••".to_owned()));
            Entry {
                subject: item.subject.clone(),
                sender: item.sender.clone(),
                date: item.date.clone(),
                seen,
                trashed,
                otp_hint,
                state_key: item.state_key.clone(),
                id: match &item.id {
                    CachedId::Imap { validity, uid } => MessageId::Imap {
                        validity: *validity,
                        uid: *uid,
                    },
                    CachedId::Gmail(id) => MessageId::Gmail(id.clone()),
                },
            }
        })
        .collect();
    let unread = entries.iter().filter(|e| !e.trashed && !e.seen).count() as u32;
    Some(Inbox { unread, entries })
}

pub(crate) fn save_account(account: &MailAccount, entries: &[Entry]) {
    let mut store = load_store();
    let list: Vec<CachedEntry> = entries
        .iter()
        .take(30)
        .map(|e| CachedEntry {
            subject: e.subject.clone(),
            sender: e.sender.clone(),
            date: e.date.clone(),
            seen: e.seen,
            trashed: e.trashed,
            has_otp: e.is_verification_mail(),
            state_key: e.state_key.clone(),
            id: match &e.id {
                MessageId::Imap { validity, uid } => CachedId::Imap {
                    validity: *validity,
                    uid: *uid,
                },
                MessageId::Gmail(id) => CachedId::Gmail(id.clone()),
            },
        })
        .collect();
    store.accounts.insert(account.credential.clone(), list);
    let _ = save_store(&store);
}

pub(crate) fn remove_account(credential: &str) {
    let mut store = load_store();
    if store.accounts.remove(credential).is_some() {
        let _ = save_store(&store);
    }
}
