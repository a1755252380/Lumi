pub mod imap_client;
pub mod inbox;
pub mod local_state;
mod mime;
pub mod otp;
pub mod privacy;
pub mod proxy;

pub use mime::MailLink;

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

use lumi_core::{
    config::{Mail, MailAccount},
    event::{LumiEvent, OtpAlert},
};
use imap_client::Client;

const UID_CACHE: usize = 256;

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
        let worker = thread::Builder::new()
            .name("lumi-mail".into())
            .spawn(move || run(&config, &signal, &receiver, publish))?;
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
        self.shared.stopped.store(true, Ordering::Release);
        if let Some(socket) = self
            .shared
            .socket
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
        {
            let _ = socket.shutdown(Shutdown::Both);
        }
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

fn with_client<T>(
    shared: &Shared,
    account: &MailAccount,
    use_client: impl FnOnce(&mut Client) -> io::Result<T>,
) -> io::Result<T> {
    let result = Client::login(account, &shared.stopped, &shared.socket)
        .and_then(|mut client| use_client(&mut client));
    shared
        .socket
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take();
    result
}

fn poll_imap(
    config: &Mail,
    account: &MailAccount,
    mailbox: &mut Mailbox,
    shared: &Shared,
    publish: &impl Fn(LumiEvent),
) -> io::Result<()> {
    with_client(shared, account, |client| {
        mailbox.select(client.uid_validity);
        let unseen = client.unseen()?;
        if !mailbox.initialized {
            // Establish silent baseline on first sync so historical unread OTPs are not re-popped.
            for uid in unseen {
                mailbox.remember_uid(uid);
            }
            mailbox.initialized = true;
            return Ok(());
        }
        for uid in unseen {
            if shared.stopped.load(Ordering::Acquire) {
                break;
            }
            if mailbox.checked_uids.contains(&uid) {
                continue;
            }
            let raw = client.fetch(uid)?;
            let message = mime::decode(&raw);
            mailbox.remember_uid(uid);
            if let Some(found) = otp::extract_detailed(
                &message.subject,
                &message.text,
                (!message.html.is_empty()).then_some(message.html.as_str()),
            ) {
                mailbox.alerts.insert(uid);
                let expires_secs = privacy::effective_auto_hide_secs(
                    config.otp_auto_hide_secs,
                    found.explicit_ttl_secs,
                );
                publish(LumiEvent::OtpDetected(OtpAlert {
                    source: source(account),
                    code: found.code,
                    subject: message.subject,
                    sender: message.sender,
                    expires_secs,
                    account_label: account.label.clone(),
                    uid: Some(uid),
                }));
                break;
            }
        }
        Ok(())
    })
}

fn poll_gmail(
    config: &Mail,
    account: &MailAccount,
    mailbox: &mut Mailbox,
    shared: &Shared,
    publish: &impl Fn(LumiEvent),
) -> io::Result<()> {
    let ids = inbox::gmail::unseen_ids(account, 16)?;
    if !mailbox.initialized {
        for id in ids {
            mailbox.remember_gmail_id(id);
        }
        mailbox.initialized = true;
        return Ok(());
    }
    for id in ids {
        if shared.stopped.load(Ordering::Acquire) {
            break;
        }
        if mailbox.checked_gmail_ids.contains(&id) {
            continue;
        }
        let raw = inbox::gmail::fetch_raw(account, &id)?;
        let message = mime::decode(&raw);
        mailbox.remember_gmail_id(id);
        if let Some(found) = otp::extract_detailed(
            &message.subject,
            &message.text,
            (!message.html.is_empty()).then_some(message.html.as_str()),
        ) {
            let expires_secs = privacy::effective_auto_hide_secs(
                config.otp_auto_hide_secs,
                found.explicit_ttl_secs,
            );
            publish(LumiEvent::OtpDetected(OtpAlert {
                source: source(account),
                code: found.code,
                subject: message.subject,
                sender: message.sender,
                expires_secs,
                account_label: account.label.clone(),
                uid: None,
            }));
            break;
        }
    }
    Ok(())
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
    publish: impl Fn(LumiEvent),
) {
    let poll_interval = Duration::from_secs(u64::from(config.poll_interval_secs.clamp(15, 600)));
    let mut mailboxes: HashMap<String, Mailbox> = HashMap::new();
    let mut next_poll = Instant::now();
    while !shared.stopped.load(Ordering::Acquire) {
        let accounts = active_accounts(config);
        if Instant::now() >= next_poll {
            // Prune removed accounts' state.
            let active_keys: HashSet<&str> =
                accounts.iter().map(|a| a.credential.as_str()).collect();
            mailboxes.retain(|key, _| active_keys.contains(key.as_str()));

            for account in &accounts {
                if shared.stopped.load(Ordering::Acquire) {
                    return;
                }
                let mailbox = mailboxes.entry(account.credential.clone()).or_default();
                if account.host == "gmail-api" {
                    let _ = poll_gmail(config, account, mailbox, shared, &publish);
                } else {
                    let _ = poll_imap(config, account, mailbox, shared, &publish);
                }
            }
            next_poll = Instant::now() + poll_interval;
        }
        let wait = next_poll
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(5));
        match commands.recv_timeout(wait) {
            Ok(Command::MarkSeen {
                account_label,
                source: sender,
                uid,
            }) => {
                if let Some(account) = accounts
                    .iter()
                    .find(|account| account.label == account_label && source(account) == sender)
                    && let Some(mailbox) = mailboxes.get_mut(&account.credential)
                    && mailbox.alerts.contains(&uid)
                {
                    let result = with_client(shared, account, |client| {
                        if mailbox.validity == Some(client.uid_validity) {
                            client.mark_seen(uid)?;
                        }
                        Ok(())
                    });
                    if result.is_ok() {
                        mailbox.alerts.remove(&uid);
                    }
                }
            }
            Ok(Command::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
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
