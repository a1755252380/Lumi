pub(crate) mod gmail;

use std::{collections::HashMap, fs, io, path::PathBuf};

use lumi_core::{
    config::{AppConfig, MailAccount},
    secrets,
};
use sha2::{Digest, Sha256};

use crate::{
    imap_client::{Client, MAX_MESSAGE},
    local_state,
    mime::{self, MailLink},
    otp,
};

const LIMIT: u32 = 25;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Qq,
    NetEase163,
    NetEase126,
    Exmail,
    ICloud,
    GmailImap,
    GmailApi,
    Custom,
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderGuide {
    pub label: &'static str,
    pub steps: &'static str,
    pub help_url: &'static str,
}

impl Provider {
    pub fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::Qq),
            1 => Some(Self::NetEase163),
            2 => Some(Self::NetEase126),
            3 => Some(Self::Exmail),
            4 => Some(Self::ICloud),
            5 => Some(Self::GmailImap),
            6 => Some(Self::GmailApi),
            7 => Some(Self::Custom),
            _ => None,
        }
    }

    pub fn host_key(self) -> &'static str {
        match self {
            Self::Qq => "qq",
            Self::NetEase163 => "163",
            Self::NetEase126 => "126",
            Self::Exmail => "exmail",
            Self::ICloud => "icloud",
            Self::GmailImap => "gmail",
            Self::GmailApi => "gmail-api",
            Self::Custom => "",
        }
    }

    pub fn guide(self) -> ProviderGuide {
        match self {
            Self::Qq => ProviderGuide {
                label: "QQ 邮箱",
                steps: "登录 QQ 邮箱网页版 → 设置 → 账号 → POP3/IMAP/SMTP/Exchange → 开启 IMAP/SMTP 服务 → 生成 16 位授权码。",
                help_url: "https://mail.qq.com",
            },
            Self::NetEase163 => ProviderGuide {
                label: "163 邮箱",
                steps: "登录网易 163 邮箱 → 设置 → POP3/SMTP/IMAP → 开启 IMAP/SMTP 服务 → 新增授权密码。",
                help_url: "https://mail.163.com",
            },
            Self::NetEase126 => ProviderGuide {
                label: "126 邮箱",
                steps: "登录网易 126 邮箱 → 设置 → POP3/SMTP/IMAP → 开启 IMAP/SMTP 服务 → 新增授权密码。",
                help_url: "https://mail.126.com",
            },
            Self::Exmail => ProviderGuide {
                label: "腾讯企业邮",
                steps: "登录腾讯企业邮 → 设置 → 微信绑定/客户端设置 → 开启安全登录 → 生成客户端专用密码。",
                help_url: "https://exmail.qq.com",
            },
            Self::ICloud => ProviderGuide {
                label: "iCloud 邮箱",
                steps: "登录 Apple 账户管理（account.apple.com）→ 登录与安全性 → App 专用密码 → 生成专用密码。",
                help_url: "https://account.apple.com",
            },
            Self::GmailImap => ProviderGuide {
                label: "Gmail (IMAP)",
                steps: "开启 Google 两步验证 → 访问应用专用密码页面生成 16 位密码；若国内网络直连受限，请勾选「使用系统代理」。",
                help_url: "https://myaccount.google.com/apppasswords",
            },
            Self::GmailApi => ProviderGuide {
                label: "Gmail (OAuth)",
                steps: "先导入 Google Cloud 桌面客户端 OAuth JSON，再点击按钮在浏览器完成只读授权。",
                help_url: "https://console.cloud.google.com/apis/credentials",
            },
            Self::Custom => ProviderGuide {
                label: "自定义 IMAP",
                steps: "填写隐式 TLS 的 IMAP 服务器域名（默认端口 993，不支持明文 143 端口）及邮箱客户端授权码。",
                help_url: "",
            },
        }
    }
}

pub fn provider_display_name(account: &MailAccount) -> String {
    match account.host.as_str() {
        "qq" => "QQ 邮箱".into(),
        "163" => "163 邮箱".into(),
        "126" => "126 邮箱".into(),
        "exmail" => "腾讯企业邮".into(),
        "icloud" => "iCloud".into(),
        "gmail" => "Gmail (IMAP)".into(),
        "gmail-api" => "Gmail (OAuth)".into(),
        host => format!("IMAP ({host})"),
    }
}

pub fn supports_proxy(account: &MailAccount) -> bool {
    matches!(account.host.as_str(), "gmail" | "gmail-api")
        || !matches!(
            account.host.as_str(),
            "qq" | "163" | "126" | "exmail"
        )
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub subject: String,
    pub sender: String,
    pub date: String,
    pub seen: bool,
    pub trashed: bool,
    pub otp_hint: Option<String>,
    pub state_key: String,
    pub(crate) id: MessageId,
}

impl Entry {
    pub fn is_verification_mail(&self) -> bool {
        self.otp_hint.is_some() || otp::subject_has_context(&self.subject)
    }
}

#[derive(Clone, Debug)]
pub(crate) enum MessageId {
    Imap { validity: u32, uid: u32 },
    Gmail(String),
}

#[derive(Clone, Debug)]
pub struct MessageBody {
    pub text: String,
    pub links: Vec<MailLink>,
    pub otp_code: Option<String>,
    pub explicit_ttl_secs: Option<u32>,
    pub truncated: bool,
}

pub struct Inbox {
    pub unread: u32,
    pub entries: Vec<Entry>,
}

pub struct ConnectRequest {
    pub provider: Provider,
    pub username: String,
    pub password: String,
    pub custom_host: String,
    pub custom_port: u16,
    pub use_proxy: bool,
}

pub fn list(account: &MailAccount) -> io::Result<Inbox> {
    if account.host == Provider::GmailApi.host_key() {
        return gmail::list(account, LIMIT);
    }
    let mut client = Client::examine(account)?;
    let validity = client.uid_validity;
    let uids = client.recent_uids(LIMIT)?;
    let fetched = client.fetch_headers(&uids)?;
    let mut by_uid: HashMap<u32, _> = fetched.into_iter().map(|item| (item.uid, item)).collect();
    let local = local_state::load();

    let mut entries = Vec::with_capacity(uids.len());
    for uid in uids {
        let Some(item) = by_uid.remove(&uid) else {
            continue;
        };
        let message = mime::decode(&item.header_bytes);
        let date = if let Some(internal) = item.internal_date.as_deref() {
            let formatted = mime::format_date(internal);
            if !formatted.is_empty() {
                formatted
            } else {
                message.date
            }
        } else {
            message.date
        };
        let state_key = local_state::entry_key(account, &format!("{validity}:{uid}"));
        let seen = local.effective_seen(&state_key, item.seen);
        let trashed = local.is_trashed(&state_key);
        let otp_hint = otp::extract(&message.subject, "");
        entries.push(Entry {
            subject: message.subject,
            sender: message.sender,
            date,
            seen,
            trashed,
            otp_hint,
            state_key,
            id: MessageId::Imap { validity, uid },
        });
    }
    let unread = entries.iter().filter(|e| !e.trashed && !e.seen).count() as u32;
    Ok(Inbox { unread, entries })
}

pub fn body(account: &MailAccount, entry: &Entry) -> io::Result<MessageBody> {
    let mut body = match &entry.id {
        MessageId::Gmail(id) => gmail::body(account, id)?,
        MessageId::Imap { validity, uid } => {
            let mut client = Client::examine(account)?;
            if client.uid_validity != *validity {
                return Err(io::Error::other("邮箱状态已变更，请刷新收件箱"));
            }
            let bytes = client.fetch(*uid)?;
            let truncated = bytes.len() >= MAX_MESSAGE;
            let decoded = mime::decode(&bytes);
            let otp_match = otp::extract_detailed(
                &decoded.subject,
                &decoded.text,
                (!decoded.html.is_empty()).then_some(decoded.html.as_str()),
            );
            MessageBody {
                text: decoded.text,
                links: decoded.links,
                otp_code: otp_match.as_ref().map(|m| m.code.clone()),
                explicit_ttl_secs: otp_match.and_then(|m| m.explicit_ttl_secs),
                truncated,
            }
        }
    };
    let mut text = body.text.trim().replace('\0', "");
    if text.is_empty() {
        text = "此邮件没有可预览的文字内容。".into();
    } else if body.truncated {
        text.push_str("\n\n（此邮件较长，仅展示前 256 KB 预览内容）");
    }
    body.text = text;
    Ok(body)
}

pub fn set_seen(
    account: &MailAccount,
    entry: &Entry,
    seen: bool,
    sync_actions: bool,
) -> io::Result<()> {
    if sync_actions
        && let MessageId::Imap { validity, uid } = &entry.id
    {
        let mut client = Client::select(account)?;
        if client.uid_validity != *validity {
            return Err(io::Error::other("邮箱状态已变更，请先刷新收件箱"));
        }
        if client.uid_exists(*uid)? {
            if seen {
                client.mark_seen(*uid)?;
            } else {
                client.mark_unseen(*uid)?;
            }
        }
    }
    let mut local = local_state::load();
    local.set_seen(entry.state_key.clone(), seen);
    local_state::save(&local)
}

pub fn mark_all_seen(
    account: &MailAccount,
    entries: &[Entry],
    sync_actions: bool,
) -> io::Result<()> {
    let unread_entries: Vec<&Entry> = entries.iter().filter(|e| !e.trashed && !e.seen).collect();
    if unread_entries.is_empty() {
        return Ok(());
    }
    if sync_actions {
        let mut expected_validity = None;
        let mut uids = Vec::new();
        for entry in &unread_entries {
            if let MessageId::Imap { validity, uid } = entry.id {
                expected_validity.get_or_insert(validity);
                if expected_validity == Some(validity) {
                    uids.push(uid);
                }
            }
        }
        if let Some(validity) = expected_validity
            && !uids.is_empty()
        {
            let mut client = Client::select(account)?;
            if client.uid_validity != validity {
                return Err(io::Error::other("邮箱状态已变更，请先刷新收件箱"));
            }
            client.mark_seen_batch(&uids)?;
        }
    }
    let mut local = local_state::load();
    for entry in unread_entries {
        local.set_seen(entry.state_key.clone(), true);
    }
    local_state::save(&local)
}

pub fn move_to_trash(
    account: &MailAccount,
    entry: &Entry,
    sync_actions: bool,
) -> io::Result<()> {
    if sync_actions
        && let MessageId::Imap { validity, uid } = &entry.id
    {
        let mut client = Client::select(account)?;
        if client.uid_validity != *validity {
            return Err(io::Error::other("邮箱状态已变更，请先刷新收件箱"));
        }
        client.move_to_trash(*uid)?;
    }
    let mut local = local_state::load();
    local.set_trashed(entry.state_key.clone(), true);
    local_state::save(&local)
}

pub fn restore_from_trash(entry: &Entry) -> io::Result<()> {
    let mut local = local_state::load();
    local.set_trashed(entry.state_key.clone(), false);
    local_state::save(&local)
}

pub fn test_connection(account: &MailAccount) -> io::Result<()> {
    if account.host == Provider::GmailApi.host_key() {
        return gmail::test(account);
    }
    Client::examine(account).map(|_| ())
}

pub fn accounts_path() -> io::Result<PathBuf> {
    Ok(AppConfig::path()?.with_file_name("mail-accounts.json"))
}

fn managed() -> io::Result<Vec<MailAccount>> {
    match fs::read(accounts_path()?) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::other),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(error) => Err(error),
    }
}

pub fn accounts() -> io::Result<Vec<MailAccount>> {
    let mut accounts = managed()?;
    if let Ok(config) = AppConfig::load(&AppConfig::path()?) {
        for account in config.mail.accounts {
            if !accounts
                .iter()
                .any(|current| current.credential == account.credential)
            {
                accounts.push(account);
            }
        }
    }
    Ok(accounts)
}

pub fn can_remove(account: &MailAccount) -> bool {
    account.credential.starts_with("inbox:")
}

fn save(accounts: &[MailAccount]) -> io::Result<()> {
    AppConfig::atomic_write(&accounts_path()?, &serde_json::to_vec_pretty(accounts)?)
}

fn lock_accounts() -> io::Result<fs::File> {
    let directory = AppConfig::data_dir();
    fs::create_dir_all(&directory)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("mail-accounts.lock"))?;
    lock.lock()?;
    Ok(lock)
}

pub fn gmail_configured() -> bool {
    gmail::config().is_ok()
}

pub fn import_gmail_config(path: &std::path::Path) -> io::Result<()> {
    gmail::import_config(path)
}

pub fn is_microsoft_account(username: &str, custom_host: &str) -> bool {
    let domain = username
        .rsplit_once('@')
        .map(|(_, d)| d.trim().to_ascii_lowercase())
        .unwrap_or_default();
    let host = custom_host.trim().to_ascii_lowercase();
    matches!(
        domain.as_str(),
        "outlook.com" | "hotmail.com" | "live.com" | "msn.com" | "outlook.cn"
    ) || host.contains("office365.com")
        || host.contains("outlook.com")
        || host.contains("hotmail.com")
}

pub fn validate_custom_imap(host: &str, port: u16) -> io::Result<(String, u16)> {
    let host = host.trim();
    if host.is_empty()
        || host.contains("://")
        || host.contains('/')
        || host.contains(':')
        || host.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(io::Error::other(
            "请输入有效的 IMAP 服务器域名（不含协议头、端口和路径，如 imap.example.com）",
        ));
    }
    let port = if port == 0 { 993 } else { port };
    if port == 143 {
        return Err(io::Error::other("出于安全要求不支持明文 143 端口，请使用隐式 TLS 端口（通常为 993）"));
    }
    Ok((host.to_owned(), port))
}

fn custom_credential_key(email: &str, host: &str, port: u16) -> String {
    let mut hasher = Sha256::new();
    hasher.update(email.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b"\0");
    hasher.update(host.trim().to_ascii_lowercase().as_bytes());
    hasher.update(b"\0");
    hasher.update(port.to_string().as_bytes());
    let digest = hasher.finalize();
    let hex: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
    format!("inbox:custom:{hex}")
}

pub fn connect_request(
    req: ConnectRequest,
    open_url: impl FnOnce(&str) -> io::Result<()>,
) -> io::Result<MailAccount> {
    if !matches!(req.provider, Provider::GmailApi)
        && is_microsoft_account(&req.username, &req.custom_host)
    {
        return Err(io::Error::other(
            "微软 Outlook / Hotmail / Live 邮箱已停用基础密码登录，暂不支持直接 IMAP 密码接入",
        ));
    }

    let (host, port, username, mut secret, credential) = match req.provider {
        Provider::GmailApi => {
            let nonce = gmail::random()?;
            let (username, secret) = gmail::authorize(req.use_proxy, open_url)?;
            (
                Provider::GmailApi.host_key().to_owned(),
                993,
                username,
                secret,
                format!("inbox:gmail-api:{nonce}"),
            )
        }
        Provider::Custom => {
            if req.username.split_once('@').is_none() || req.password.trim().is_empty() {
                return Err(io::Error::other("请输入完整邮箱地址和客户端授权码"));
            }
            let (host, port) = validate_custom_imap(&req.custom_host, req.custom_port)?;
            let cred = custom_credential_key(&req.username, &host, port);
            (
                host,
                port,
                req.username.trim().to_owned(),
                req.password.into_bytes(),
                cred,
            )
        }
        provider => {
            if req.username.split_once('@').is_none() || req.password.trim().is_empty() {
                return Err(io::Error::other("请输入完整邮箱地址和客户端授权码"));
            }
            let host = provider.host_key().to_owned();
            let nonce = gmail::random()?;
            (
                host.clone(),
                993,
                req.username.trim().to_owned(),
                req.password.into_bytes(),
                format!("inbox:{host}:{nonce}"),
            )
        }
    };

    let account = MailAccount {
        label: username.clone(),
        username,
        host: host.clone(),
        port,
        credential,
        enabled: true,
        use_proxy: req.use_proxy,
    };

    let stored = secrets::write(&account.credential, &secret);
    secret.fill(0);
    stored.map_err(|_| io::Error::other("无法保存 Windows 邮箱凭据"))?;

    let result = (|| {
        if !matches!(req.provider, Provider::GmailApi) {
            Client::examine(&account)?;
        }
        let _lock = lock_accounts()?;
        let mut accounts = managed()?;
        let existing = accounts.iter().position(|entry| {
            entry.host.eq_ignore_ascii_case(&host)
                && entry.username.eq_ignore_ascii_case(&account.username)
        });
        let previous = existing.map(|index| accounts.remove(index));
        accounts.insert(0, account.clone());
        save(&accounts)?;
        if let Some(old) = previous
            && old.credential != account.credential
        {
            gmail::invalidate_token(&old.credential);
            let _ = secrets::delete(&old.credential);
        }
        Ok(account.clone())
    })();
    if result.is_err() {
        let _ = secrets::delete(&account.credential);
    }
    result
}

pub fn set_enabled(account: &MailAccount, enabled: bool) -> io::Result<()> {
    let _lock = lock_accounts()?;
    let mut accounts = managed()?;
    let entry = accounts
        .iter_mut()
        .find(|item| item.credential == account.credential)
        .ok_or_else(|| io::Error::other("该账户来自旧版 config.toml，暂不支持在此切换状态"))?;
    entry.enabled = enabled;
    save(&accounts)
}

pub fn set_use_proxy(account: &MailAccount, use_proxy: bool) -> io::Result<()> {
    let _lock = lock_accounts()?;
    let mut accounts = managed()?;
    let entry = accounts
        .iter_mut()
        .find(|item| item.credential == account.credential)
        .ok_or_else(|| io::Error::other("该账户来自旧版 config.toml，暂不支持在此切换代理"))?;
    entry.use_proxy = use_proxy;
    gmail::invalidate_token(&entry.credential);
    save(&accounts)
}

pub fn disconnect(account: &MailAccount) -> io::Result<()> {
    let _lock = lock_accounts()?;
    let mut accounts = managed()?;
    let index = accounts
        .iter()
        .position(|entry| entry.credential == account.credential)
        .ok_or_else(|| io::Error::other("请在原配置中移除此账户"))?;
    accounts.remove(index);
    save(&accounts)?;
    gmail::invalidate_token(&account.credential);
    secrets::delete(&account.credential).map_err(|_| io::Error::other("无法删除 Windows 邮箱凭据"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_microsoft_accounts_and_insecure_ports() {
        assert!(is_microsoft_account("user@outlook.com", ""));
        assert!(is_microsoft_account("user@Hotmail.com", ""));
        assert!(is_microsoft_account("user@corp.com", "outlook.office365.com"));
        assert!(!is_microsoft_account("user@qq.com", ""));

        assert!(validate_custom_imap("imap.example.com", 993).is_ok());
        assert!(validate_custom_imap("imap.example.com", 143).is_err());
        assert!(validate_custom_imap("imaps://imap.example.com", 993).is_err());
    }
}
