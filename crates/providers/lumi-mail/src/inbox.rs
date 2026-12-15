pub(crate) mod gmail;

use std::{
    collections::HashMap,
    fs,
    io::{self, Read},
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

use lumi_core::{
    config::{AppConfig, MailAccount},
    secrets,
};
use sha2::{Digest, Sha256};

use crate::{
    imap_client::{Client, MAX_MESSAGE},
    local_state,
    mime::{self, MailImage, MailLink},
    otp,
};

const LIMIT: u32 = 25;
const POOL_IDLE_TTL: Duration = Duration::from_secs(240);
const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;

struct PooledClient {
    route: Option<crate::proxy::ProxyEndpoint>,
    client: Client,
    last_used: Instant,
}

fn imap_pool() -> &'static Mutex<HashMap<String, PooledClient>> {
    static POOL: OnceLock<Mutex<HashMap<String, PooledClient>>> = OnceLock::new();
    POOL.get_or_init(|| Mutex::new(HashMap::new()))
}

fn otp_hint_cache() -> &'static Mutex<HashMap<String, String>> {
    static CACHE: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn remember_otp_hint(state_key: &str, code: &str) {
    if let Ok(mut cache) = otp_hint_cache().lock() {
        if cache.len() >= 256 {
            cache.clear();
        }
        cache.insert(state_key.to_owned(), code.to_owned());
    }
}

pub(crate) fn cached_otp_hint(state_key: &str) -> Option<String> {
    otp_hint_cache()
        .lock()
        .ok()
        .and_then(|cache| cache.get(state_key).cloned())
}

/// 清除并优雅关闭某账户在交互连接池中的缓存连接。
pub(crate) fn evict_pooled_client(credential: &str) {
    let removed = imap_pool()
        .lock()
        .ok()
        .and_then(|mut pool| pool.remove(credential));
    if let Some(entry) = removed {
        entry.client.logout();
    }
}

/// 复用单账户持久化 IMAP 连接（使用 SELECT + BODY.PEEK 兼顾读写且不破坏未读状态），
/// 连接失效时透明重连一次，避免每次刷新/看正文/标已读都重复 TCP+TLS+LOGIN 握手。
fn with_pooled_client<T>(
    account: &MailAccount,
    mut op: impl FnMut(&mut Client) -> io::Result<T>,
) -> io::Result<T> {
    let route = crate::proxy::route(account.use_proxy);
    let cached = imap_pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(&account.credential);

    if let Some(mut entry) = cached {
        let fresh = entry.route == route && entry.last_used.elapsed() < POOL_IDLE_TTL && entry.client.noop().is_ok();
        if fresh {
            match op(&mut entry.client) {
                Ok(value) => {
                    entry.last_used = Instant::now();
                    imap_pool()
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .insert(account.credential.clone(), entry);
                    return Ok(value);
                }
                Err(_) => {
                    // 复用连接上发生异常，丢弃旧连接并回退到全新连接重试一次
                    drop(entry.client);
                }
            }
        } else {
            entry.client.logout();
        }
    }

    let mut client = Client::select(account)?;
    let value = op(&mut client)?;
    imap_pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(
            account.credential.clone(),
            PooledClient {
                route,
                client,
                last_used: Instant::now(),
            },
        );
    Ok(value)
}

/// 后台静默将某条 UID 标为已读（复用连接池，不打断 IDLE 监控连接）。
pub(crate) fn mark_uid_seen(account: &MailAccount, expected_validity: u32, uid: u32) -> io::Result<()> {
    with_pooled_client(account, |client| {
        if client.uid_validity == expected_validity {
            client.mark_seen(uid)?;
        }
        Ok(())
    })
}

/// 获取邮件内嵌或远程图片字节流（自动复用 HTTP 客户端，上限 2 MB，防止超大资源卡顿）。
pub fn fetch_image_bytes(image: &MailImage, use_proxy: bool) -> Option<Vec<u8>> {
    if let Some(bytes) = &image.inline_bytes {
        return Some(bytes.clone());
    }
    let route = crate::proxy::route(use_proxy).map(|ep| ep.url());
    static IMG_CLIENTS: OnceLock<Mutex<HashMap<Option<String>, reqwest::blocking::Client>>> = OnceLock::new();
    let pool = IMG_CLIENTS.get_or_init(|| Mutex::new(HashMap::new()));
    let client = {
        let mut guard = pool.lock().ok()?;
        if let Some(existing) = guard.get(&route) {
            existing.clone()
        } else {
            let mut builder = reqwest::blocking::Client::builder().no_proxy()
                .timeout(Duration::from_secs(8))
                .user_agent("LumiMail/1.5");
            if let Some(url) = &route {
                builder = builder.proxy(reqwest::Proxy::all(url).ok()?);
            }
            let built = builder.build().ok()?;
            guard.clear();
            guard.insert(route, built.clone());
            built
        }
    };
    let resp = client.get(&image.src).send().ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let mut bytes = Vec::new();
    resp.take(MAX_IMAGE_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.is_empty() || bytes.len() as u64 > MAX_IMAGE_BYTES {
        return None;
    }
    Some(bytes)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountConnStatus {
    Idle,
    Polling,
    Reconnecting,
    Error(String),
}

fn status_map() -> &'static Mutex<HashMap<String, AccountConnStatus>> {
    static MAP: OnceLock<Mutex<HashMap<String, AccountConnStatus>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn set_account_status(credential: &str, status: AccountConnStatus) {
    if let Ok(mut map) = status_map().lock() {
        map.insert(credential.to_owned(), status);
    }
}

pub fn account_status(credential: &str) -> Option<AccountConnStatus> {
    status_map()
        .lock()
        .ok()
        .and_then(|map| map.get(credential).cloned())
}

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
                steps: "开启 Google 两步验证 → 访问应用专用密码页面生成 16 位密码。如需代理，请在 Windows 中开启系统代理。",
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

/// 返回该邮箱服务商的网页版收件箱入口，供收件箱面板一键在浏览器中打开。
pub fn webmail_url(account: &MailAccount) -> Option<&'static str> {
    match account.host.as_str() {
        "qq" => Some("https://mail.qq.com"),
        "163" => Some("https://mail.163.com"),
        "126" => Some("https://mail.126.com"),
        "exmail" => Some("https://exmail.qq.com"),
        "icloud" => Some("https://www.icloud.com/mail"),
        "gmail" | "gmail-api" => Some("https://mail.google.com"),
        _ => None,
    }
}

/// 读取离线持久化缓存的收件箱元数据（仅元数据，不含正文和验证码明文），供冷启动秒开。
pub fn cached_list(account: &MailAccount) -> Option<Inbox> {
    crate::inbox_cache::load_account(account)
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
    pub images: Vec<MailImage>,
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
        let inbox = gmail::list(account, LIMIT)?;
        crate::inbox_cache::save_account(account, &inbox.entries);
        return Ok(inbox);
    }
    let (validity, uids, fetched) = with_pooled_client(account, |client| {
        let validity = client.uid_validity;
        let uids = client.recent_uids(LIMIT)?;
        let fetched = client.fetch_headers(&uids)?;
        Ok((validity, uids, fetched))
    })?;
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
        let otp_hint = otp::extract(&message.subject, "")
            .or_else(|| cached_otp_hint(&state_key));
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
    crate::inbox_cache::save_account(account, &entries);
    Ok(Inbox { unread, entries })
}

pub fn body(account: &MailAccount, entry: &Entry) -> io::Result<MessageBody> {
    let mut body = match &entry.id {
        MessageId::Gmail(id) => gmail::body(account, id)?,
        MessageId::Imap { validity, uid } => {
            let bytes = with_pooled_client(account, |client| {
                if client.uid_validity != *validity {
                    return Err(io::Error::other("邮箱状态已变更，请刷新收件箱"));
                }
                client.fetch(*uid)
            })?;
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
                images: decoded.images,
                otp_code: otp_match.as_ref().map(|m| m.code.clone()),
                explicit_ttl_secs: otp_match.and_then(|m| m.explicit_ttl_secs),
                truncated,
            }
        }
    };
    if let Some(code) = &body.otp_code {
        remember_otp_hint(&entry.state_key, code);
    }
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
        with_pooled_client(account, |client| {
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
            Ok(())
        })?;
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
            with_pooled_client(account, |client| {
                if client.uid_validity != validity {
                    return Err(io::Error::other("邮箱状态已变更，请先刷新收件箱"));
                }
                client.mark_seen_batch(&uids)
            })?;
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
        with_pooled_client(account, |client| {
            if client.uid_validity != *validity {
                return Err(io::Error::other("邮箱状态已变更，请先刷新收件箱"));
            }
            client.move_to_trash(*uid)
        })?;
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
            evict_pooled_client(&old.credential);
            gmail::invalidate_token(&old.credential);
            let _ = secrets::delete(&old.credential);
        }
        // 关联新邮箱后，若全局邮件监控开关尚未开启，自动启用以保证灵动岛能识别验证码
        if let Ok(path) = AppConfig::path()
            && let Ok(mut cfg) = AppConfig::load(&path)
            && !cfg.mail.enabled
        {
            cfg.mail.enabled = true;
            let _ = cfg.save(&path);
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
    evict_pooled_client(&entry.credential);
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
    evict_pooled_client(&account.credential);
    crate::inbox_cache::remove_account(&account.credential);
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
