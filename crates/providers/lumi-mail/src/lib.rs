pub mod imap_client;
pub mod inbox;
mod inbox_cache;
pub mod local_state;
mod mime;
pub mod otp;
pub mod privacy;
pub mod proxy;

pub use inbox::{AccountConnStatus, account_status};
pub use mime::{MailImage, MailLink};

use std::{
    collections::{HashMap, HashSet, VecDeque},
    io,
    net::{Shutdown, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use imap_client::{Client, IdleOutcome};
use lumi_core::{
    config::{Mail, MailAccount},
    event::{LumiEvent, OtpAlert},
};

const UID_CACHE: usize = 256;
const IDLE_REFRESH_WINDOW: Duration = Duration::from_secs(480);

type Publisher = Arc<Mutex<Box<dyn Fn(LumiEvent) + Send>>>;

fn emit(publish: &Publisher, event: LumiEvent) {
    if let Ok(func) = publish.lock() {
        func(event);
    }
}

enum Command {
    MarkSeen {
        account_label: String,
        source: String,
        uid: u32,
    },
    Stop,
}

#[derive(Default)]
struct Shared {
    stopped: AtomicBool,
    socket: Mutex<Option<TcpStream>>,
}

impl Shared {
    fn abort(&self) {
        self.stopped.store(true, Ordering::Release);
        if let Some(socket) = self
            .socket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
    }
}

struct AccountWorker {
    account: MailAccount,
    shared: Arc<Shared>,
    handle: Option<JoinHandle<()>>,
}

impl AccountWorker {
    fn stop(mut self) {
        self.shared.abort();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

pub struct MailMonitor {
    shared: Arc<Shared>,
    commands: mpsc::SyncSender<Command>,
    worker: Option<JoinHandle<()>>,
}

impl MailMonitor {
    pub fn start(
        config: &Mail,
        publish: impl Fn(LumiEvent) + Send + 'static,
    ) -> io::Result<Option<Self>> {
        if !config.enabled {
            return Ok(None);
        }
        let (commands, receiver) = mpsc::sync_channel(16);
        let shared = Arc::new(Shared::default());
        let signal = Arc::clone(&shared);
        let config = config.clone();
        let publisher: Publisher = Arc::new(Mutex::new(Box::new(publish)));
        let worker = thread::Builder::new()
            .name("lumi-mail".into())
            .spawn(move || run(&config, &signal, &receiver, publisher))?;
        Ok(Some(Self {
            shared,
            commands,
            worker: Some(worker),
        }))
    }

    pub fn mark_seen(&self, alert: &OtpAlert) {
        if let Some(uid) = alert.uid {
            let _ = self.commands.try_send(Command::MarkSeen {
                account_label: alert.account_label.clone(),
                source: alert.source.clone(),
                uid,
            });
        }
    }

    pub fn stop(&mut self) {
        self.shared.abort();
        let _ = self.commands.try_send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for MailMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[derive(Default)]
struct Mailbox {
    initialized: bool,
    validity: Option<u32>,
    checked_uids: VecDeque<u32>,
    checked_gmail_ids: VecDeque<String>,
    alerts: HashSet<u32>,
}

impl Mailbox {
    fn select(&mut self, validity: u32) {
        if self.validity != Some(validity) {
            self.validity = Some(validity);
            self.initialized = false;
            self.checked_uids.clear();
            self.alerts.clear();
        }
    }

    fn remember_uid(&mut self, uid: u32) {
        if self.checked_uids.contains(&uid) {
            return;
        }
        if self.checked_uids.len() == UID_CACHE
            && let Some(old) = self.checked_uids.pop_front()
        {
            self.alerts.remove(&old);
        }
        self.checked_uids.push_back(uid);
    }

    fn remember_gmail_id(&mut self, id: String) {
        if self.checked_gmail_ids.contains(&id) {
            return;
        }
        if self.checked_gmail_ids.len() == UID_CACHE {
            self.checked_gmail_ids.pop_front();
        }
        self.checked_gmail_ids.push_back(id);
    }
}

fn source(account: &MailAccount) -> String {
    if account.host == "gmail-api" {
        format!("{}@gmail", account.username)
    } else {
        format!("{}@{}", account.username, imap_client::server(account).0)
    }
}

fn sleep_interruptible(duration: Duration, stopped: &AtomicBool) {
    let deadline = Instant::now() + duration;
    while Instant::now() < deadline && !stopped.load(Ordering::Acquire) {
        let step = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_millis(500));
        thread::sleep(step);
    }
}

fn scan_imap_unseen(
    config: &Mail,
    account: &MailAccount,
    client: &mut Client,
    mailbox: &mut Mailbox,
    stopped: &AtomicBool,
    publish: &Publisher,
    validities: &Mutex<HashMap<String, u32>>,
) -> io::Result<()> {
    mailbox.select(client.uid_validity);
    if let Ok(mut map) = validities.lock() {
        map.insert(account.credential.clone(), client.uid_validity);
    }
    let unseen = client.unseen()?;
    if !mailbox.initialized {
        // 首次连接建立静默基线，避免把历史未读验证码一股脑弹出
        for uid in unseen {
            mailbox.remember_uid(uid);
        }
        mailbox.initialized = true;
        return Ok(());
    }
    // unseen 已按 UID 倒序排列，优先检查最新到达的未读邮件
    let mut emitted = false;
    for uid in unseen.into_iter().take(12) {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        if mailbox.checked_uids.contains(&uid) {
            continue;
        }
        let raw = client.fetch(uid)?;
        let message = mime::decode(&raw);
        mailbox.remember_uid(uid);
        let src = source(account);
        if otp::sender_is_ignored(&message.sender, &src, &config.ignored_senders) {
            continue;
        }
        if let Some(found) = otp::extract_detailed_with_keywords(
            &message.subject,
            &message.text,
            (!message.html.is_empty()).then_some(message.html.as_str()),
            &config.custom_otp_keywords,
        ) {
            let state_key =
                local_state::entry_key(account, &format!("{}:{uid}", client.uid_validity));
            inbox::remember_otp_hint(&state_key, &found.code);
            mailbox.alerts.insert(uid);
            if !emitted {
                emitted = true;
                let expires_secs = privacy::effective_auto_hide_secs(
                    config.otp_auto_hide_secs,
                    found.explicit_ttl_secs,
                );
                emit(
                    publish,
                    LumiEvent::OtpDetected(OtpAlert {
                        source: src,
                        code: found.code,
                        subject: message.subject,
                        sender: message.sender,
                        expires_secs,
                        account_label: account.label.clone(),
                        uid: Some(uid),
                    }),
                );
            }
        }
    }
    Ok(())
}

/// 单 IMAP 账户持久监控线程：优先使用 RFC 2177 IDLE 实时推送，不支持时复用连接 NOOP 轮询，
/// 断线自动指数退避重连，退出时规范 LOGOUT，彻底避免反复建连与 60s 延迟。
fn run_imap_account(
    config: Mail,
    account: MailAccount,
    shared: Arc<Shared>,
    publish: Publisher,
    validities: Arc<Mutex<HashMap<String, u32>>>,
) {
    let poll_interval = Duration::from_secs(u64::from(config.poll_interval_secs.clamp(15, 600)));
    let mut mailbox = Mailbox::default();
    let mut junk_mailbox = Mailbox::default();
    let mut backoff_secs: u64 = 2;

    while !shared.stopped.load(Ordering::Acquire) {
        let route = proxy::route(account.use_proxy);
        let mut client = match Client::login(&account, &shared.stopped, &shared.socket) {
            Ok(client) => {
                backoff_secs = 2;
                client
            }
            Err(err) => {
                shared
                    .socket
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
                if shared.stopped.load(Ordering::Acquire) {
                    break;
                }
                let msg = err.to_string();
                eprintln!("[lumi-mail] {} 连接失败（{backoff_secs}s 后重试）：{msg}", account.username);
                inbox::set_account_status(&account.credential, AccountConnStatus::Error(msg));
                sleep_interruptible(Duration::from_secs(backoff_secs), &shared.stopped);
                backoff_secs = (backoff_secs * 2).min(60);
                continue;
            }
        };

        let supports_idle = client.has_capability("IDLE").unwrap_or(false);
        let junk_folder = if config.scan_junk {
            client.find_junk_mailbox().ok().flatten()
        } else {
            None
        };
        let session_result: io::Result<()> = (|| {
            loop {
                if proxy::route(account.use_proxy) != route {
                    return Ok(());
                }
                if shared.stopped.load(Ordering::Acquire) {
                    return Ok(());
                }
                scan_imap_unseen(
                    &config,
                    &account,
                    &mut client,
                    &mut mailbox,
                    &shared.stopped,
                    &publish,
                    &validities,
                )?;
                // 若开启垃圾箱监测，在扫完 INBOX 后顺带轻量检查 Junk/Spam 并切回 INBOX
                if let Some(ref junk) = junk_folder
                    && !shared.stopped.load(Ordering::Acquire)
                {
                    if client.select_mailbox(junk).is_ok() {
                        let _ = scan_imap_unseen(
                            &config,
                            &account,
                            &mut client,
                            &mut junk_mailbox,
                            &shared.stopped,
                            &publish,
                            &validities,
                        );
                    }
                    client.select_mailbox("INBOX")?;
                }
                if shared.stopped.load(Ordering::Acquire) {
                    return Ok(());
                }
                if supports_idle {
                    inbox::set_account_status(&account.credential, AccountConnStatus::Idle);
                    match client.idle(IDLE_REFRESH_WINDOW, &shared.stopped)? {
                        IdleOutcome::MailboxChanged => continue,
                        IdleOutcome::TimeoutOrStopped => {
                            if shared.stopped.load(Ordering::Acquire) {
                                return Ok(());
                            }
                            // 保活续命后再进入下一轮 IDLE
                            client.noop()?;
                        }
                    }
                } else {
                    inbox::set_account_status(&account.credential, AccountConnStatus::Polling);
                    sleep_interruptible(poll_interval, &shared.stopped);
                    if shared.stopped.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    client.noop()?;
                }
            }
        })();

        shared
            .socket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();

        if shared.stopped.load(Ordering::Acquire) {
            client.logout();
            break;
        }

        if let Err(err) = session_result {
            drop(client);
            let msg = err.to_string();
            eprintln!("[lumi-mail] {} 会话断开（{backoff_secs}s 后重连）：{msg}", account.username);
            inbox::set_account_status(&account.credential, AccountConnStatus::Reconnecting);
            sleep_interruptible(Duration::from_secs(backoff_secs), &shared.stopped);
            backoff_secs = (backoff_secs * 2).min(60);
        } else {
            client.logout();
        }
    }
}

fn poll_gmail(
    config: &Mail,
    account: &MailAccount,
    mailbox: &mut Mailbox,
    stopped: &AtomicBool,
    publish: &Publisher,
) -> io::Result<()> {
    let ids = inbox::gmail::unseen_ids(account, 16)?;
    if !mailbox.initialized {
        for id in ids {
            mailbox.remember_gmail_id(id);
        }
        mailbox.initialized = true;
        return Ok(());
    }
    let mut emitted = false;
    for id in ids.into_iter().take(12) {
        if stopped.load(Ordering::Acquire) {
            break;
        }
        if mailbox.checked_gmail_ids.contains(&id) {
            continue;
        }
        let raw = inbox::gmail::fetch_raw(account, &id)?;
        let message = mime::decode(&raw);
        let state_key = local_state::entry_key(account, &format!("gmail:{id}"));
        mailbox.remember_gmail_id(id);
        let src = source(account);
        if otp::sender_is_ignored(&message.sender, &src, &config.ignored_senders) {
            continue;
        }
        if let Some(found) = otp::extract_detailed_with_keywords(
            &message.subject,
            &message.text,
            (!message.html.is_empty()).then_some(message.html.as_str()),
            &config.custom_otp_keywords,
        ) {
            inbox::remember_otp_hint(&state_key, &found.code);
            if !emitted {
                emitted = true;
                let expires_secs = privacy::effective_auto_hide_secs(
                    config.otp_auto_hide_secs,
                    found.explicit_ttl_secs,
                );
                emit(
                    publish,
                    LumiEvent::OtpDetected(OtpAlert {
                        source: src,
                        code: found.code,
                        subject: message.subject,
                        sender: message.sender,
                        expires_secs,
                        account_label: account.label.clone(),
                        uid: None,
                    }),
                );
            }
        }
    }
    Ok(())
}

fn run_gmail_account(
    config: Mail,
    account: MailAccount,
    shared: Arc<Shared>,
    publish: Publisher,
) {
    let poll_interval = Duration::from_secs(u64::from(config.poll_interval_secs.clamp(15, 600)));
    let mut mailbox = Mailbox::default();
    let mut backoff_secs: u64 = 5;

    while !shared.stopped.load(Ordering::Acquire) {
        match poll_gmail(&config, &account, &mut mailbox, &shared.stopped, &publish) {
            Ok(()) => {
                backoff_secs = 5;
                inbox::set_account_status(&account.credential, AccountConnStatus::Polling);
                sleep_interruptible(poll_interval, &shared.stopped);
            }
            Err(err) => {
                if shared.stopped.load(Ordering::Acquire) {
                    break;
                }
                let msg = err.to_string();
                eprintln!("[lumi-mail] Gmail {} 同步失败（{backoff_secs}s 后重试）：{msg}", account.username);
                inbox::set_account_status(&account.credential, AccountConnStatus::Error(msg));
                sleep_interruptible(Duration::from_secs(backoff_secs), &shared.stopped);
                backoff_secs = (backoff_secs * 2).min(60);
            }
        }
    }
}

fn active_accounts(config: &Mail) -> Vec<MailAccount> {
    let mut list = inbox::accounts().unwrap_or_else(|_| config.accounts.clone());
    for fallback in &config.accounts {
        if !list
            .iter()
            .any(|current| current.credential == fallback.credential)
        {
            list.push(fallback.clone());
        }
    }
    list.into_iter().filter(|a| a.enabled).collect()
}

fn run(
    config: &Mail,
    shared: &Shared,
    commands: &mpsc::Receiver<Command>,
    publish: Publisher,
) {
    let mut workers: HashMap<String, AccountWorker> = HashMap::new();
    let validities: Arc<Mutex<HashMap<String, u32>>> = Arc::new(Mutex::new(HashMap::new()));

    while !shared.stopped.load(Ordering::Acquire) {
        let accounts = active_accounts(config);
        let active_keys: HashSet<String> = accounts.iter().map(|a| a.credential.clone()).collect();

        // 停止已移除、已暂停或配置变更（代理/主机变动）的账户工作线程
        let stale: Vec<String> = workers
            .iter()
            .filter_map(|(key, worker)| {
                let current = accounts.iter().find(|a| a.credential == *key);
                if current != Some(&worker.account) || !active_keys.contains(key) {
                    Some(key.clone())
                } else {
                    None
                }
            })
            .collect();
        for key in stale {
            if let Some(worker) = workers.remove(&key) {
                worker.stop();
            }
        }

        // 为新增或重启的启用账户拉起持久工作线程
        for account in &accounts {
            if workers.contains_key(&account.credential) {
                continue;
            }
            let worker_shared = Arc::new(Shared::default());
            let thread_shared = Arc::clone(&worker_shared);
            let cfg = config.clone();
            let acc = account.clone();
            let pub_ref = Arc::clone(&publish);
            let val_ref = Arc::clone(&validities);
            let handle = thread::Builder::new()
                .name(format!("lumi-mail-{}", acc.host))
                .spawn(move || {
                    if acc.host == "gmail-api" {
                        run_gmail_account(cfg, acc, thread_shared, pub_ref);
                    } else {
                        run_imap_account(cfg, acc, thread_shared, pub_ref, val_ref);
                    }
                })
                .ok();
            workers.insert(
                account.credential.clone(),
                AccountWorker {
                    account: account.clone(),
                    shared: worker_shared,
                    handle,
                },
            );
        }

        match commands.recv_timeout(Duration::from_secs(5)) {
            Ok(Command::MarkSeen {
                account_label,
                source: sender,
                uid,
            }) => {
                if let Some(account) = accounts
                    .iter()
                    .find(|account| account.label == account_label && source(account) == sender)
                    && let Some(validity) = validities
                        .lock()
                        .ok()
                        .and_then(|map| map.get(&account.credential).copied())
                {
                    let _ = inbox::mark_uid_seen(account, validity, uid);
                }
            }
            Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }

    for (_, worker) in workers {
        worker.stop();
    }
}

pub fn copy_code(owner: windows::Win32::Foundation::HWND, code: &str) -> windows::core::Result<()> {
    use windows::{
        Win32::{
            Foundation::{GlobalFree, HANDLE, HGLOBAL},
            System::{
                DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
                Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
                Ole::CF_UNICODETEXT,
            },
        },
        core::Error,
    };
    struct Clipboard;
    impl Drop for Clipboard {
        fn drop(&mut self) {
            let _ = unsafe { CloseClipboard() };
        }
    }
    struct Buffer(HGLOBAL);
    impl Drop for Buffer {
        fn drop(&mut self) {
            let _ = unsafe { GlobalFree(self.0) };
        }
    }

    let text: Vec<_> = code.encode_utf16().chain([0]).collect();
    let buffer = Buffer(unsafe {
        GlobalAlloc(GMEM_MOVEABLE, text.len() * std::mem::size_of::<u16>())
    }?);
    let destination = unsafe { GlobalLock(buffer.0) }.cast::<u16>();
    if destination.is_null() {
        return Err(Error::from_win32());
    }
    unsafe {
        destination.copy_from_nonoverlapping(text.as_ptr(), text.len());
        let _ = GlobalUnlock(buffer.0);
        OpenClipboard(owner)?;
    }
    let _clipboard = Clipboard;
    unsafe {
        EmptyClipboard()?;
        SetClipboardData(u32::from(CF_UNICODETEXT.0), HANDLE(buffer.0.0))?;
    }
    // Windows owns the moveable allocation after SetClipboardData succeeds.
    std::mem::forget(buffer);
    Ok(())
}
