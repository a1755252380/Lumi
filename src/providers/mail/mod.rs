use std::{sync::mpsc, thread};

use lumi_core::{
    config::{AppConfig, MailAccount},
    event::{LumiEvent, MailPreview, MailboxPreview, OtpAlert},
};
use lumi_mail::{
    inbox::{self, Entry},
    privacy,
};

use crate::{
    host::EventSink,
    runtime::{ModuleAction, ProviderModule, RuntimeContext},
};

enum Request {
    List(usize),
    Body(String),
}

impl Request {
    fn unavailable(self) -> LumiEvent {
        match self {
            Self::List(account_index) => LumiEvent::MailboxUpdated(MailboxPreview {
                account_index,
                unavailable: true,
                ..MailboxPreview::default()
            }),
            Self::Body(key) => LumiEvent::MailPreviewLoaded { key, body: None },
        }
    }
}

#[derive(Default)]
pub struct MailboxProvider {
    worker: Option<mpsc::SyncSender<Request>>,
}

impl ProviderModule for MailboxProvider {
    fn id(&self) -> &'static str {
        "mailbox"
    }

    fn on_action(&mut self, action: &ModuleAction, ctx: &mut RuntimeContext<'_>) -> bool {
        let request = match action {
            ModuleAction::RefreshMailbox(account) => Request::List(*account),
            ModuleAction::LoadMailPreview(key) => Request::Body(key.clone()),
            _ => return false,
        };
        if self.worker.is_none() {
            let (send, receive) = mpsc::sync_channel(4);
            let events = EventSink {
                sender: ctx.events.sender.clone(),
                thread: ctx.ui_thread(),
            };
            if thread::Builder::new()
                .name("lumi-island-mail".into())
                .spawn(move || run(receive, events))
                .is_ok()
            {
                self.worker = Some(send);
            }
        }
        if let Some(worker) = &self.worker {
            match worker.try_send(request) {
                Ok(()) => {}
                Err(mpsc::TrySendError::Full(request)) => ctx.emit(request.unavailable()),
                Err(mpsc::TrySendError::Disconnected(request)) => {
                    self.worker = None;
                    ctx.emit(request.unavailable());
                }
            }
        } else {
            ctx.emit(request.unavailable());
        }
        true
    }
}

fn run(requests: mpsc::Receiver<Request>, events: EventSink) {
    let mut current: Option<(MailAccount, Vec<Entry>)> = None;
    for request in requests {
        let event = match request {
            Request::List(index) => {
                // 先瞬间推送本地离线缓存（0ms 秒开），再静默拉取服务器最新列表
                let had_cache = emit_cached_mailbox(index, &events, &mut current);
                let (preview, mailbox) = load_mailbox(index);
                if mailbox.is_some() || !had_cache {
                    current = mailbox;
                    LumiEvent::MailboxUpdated(preview)
                } else {
                    continue;
                }
            }
            Request::Body(key) => {
                let mut detected_otp = None;
                let body = current.as_ref().and_then(|(account, entries)| {
                    let entry = entries.iter().find(|entry| entry.state_key == key)?;
                    let body = inbox::body(account, entry).ok()?;
                    if let Some(code) = &body.otp_code {
                        let auto_hide = AppConfig::path()
                            .ok()
                            .and_then(|p| AppConfig::load(&p).ok())
                            .map_or(60, |cfg| cfg.mail.otp_auto_hide_secs);
                        let expires_secs = privacy::effective_auto_hide_secs(
                            auto_hide,
                            body.explicit_ttl_secs,
                        );
                        detected_otp = Some(OtpAlert {
                            source: format!("{}@{}", account.username, account.host),
                            code: code.clone(),
                            subject: entry.subject.clone(),
                            sender: entry.sender.clone(),
                            expires_secs,
                            account_label: if account.label.is_empty() {
                                account.username.clone()
                            } else {
                                account.label.clone()
                            },
                            uid: None,
                        });
                    }
                    Some(body.text.chars().take(1200).collect())
                });
                if let Some(alert) = detected_otp {
                    events.send(LumiEvent::OtpDetected(alert));
                }
                LumiEvent::MailPreviewLoaded { key, body }
            }
        };
        events.send(event);
    }
}

fn build_preview(
    accounts: &[MailAccount],
    account_index: usize,
    entries: &[Entry],
) -> MailboxPreview {
    MailboxPreview {
        accounts: accounts
            .iter()
            .map(|account| {
                if account.label.is_empty() {
                    account.username.clone()
                } else {
                    account.label.clone()
                }
            })
            .collect(),
        account_index,
        entries: entries
            .iter()
            .map(|entry| MailPreview {
                key: entry.state_key.clone(),
                subject: entry.subject.clone(),
                sender: entry.sender.clone(),
                date: entry.date.clone(),
                unread: !entry.seen,
                verification: entry.is_verification_mail(),
            })
            .collect(),
        unavailable: false,
    }
}

fn emit_cached_mailbox(
    index: usize,
    events: &EventSink,
    current: &mut Option<(MailAccount, Vec<Entry>)>,
) -> bool {
    let Ok(accounts) = inbox::accounts() else {
        return false;
    };
    let account_index = index.min(accounts.len().saturating_sub(1));
    let Some(account) = accounts.get(account_index).cloned() else {
        return false;
    };
    let Some(cached) = inbox::cached_list(&account) else {
        return false;
    };
    let entries: Vec<_> = cached
        .entries
        .into_iter()
        .filter(|entry| !entry.trashed)
        .collect();
    let preview = build_preview(&accounts, account_index, &entries);
    *current = Some((account, entries));
    events.send(LumiEvent::MailboxUpdated(preview));
    true
}

fn load_mailbox(index: usize) -> (MailboxPreview, Option<(MailAccount, Vec<Entry>)>) {
    let Ok(accounts) = inbox::accounts() else {
        return (
            MailboxPreview {
                unavailable: true,
                ..MailboxPreview::default()
            },
            None,
        );
    };
    let account_index = index.min(accounts.len().saturating_sub(1));
    let Some(account) = accounts.get(account_index).cloned() else {
        return (build_preview(&accounts, account_index, &[]), None);
    };
    let Ok(inbox) = inbox::list(&account) else {
        let mut preview = build_preview(&accounts, account_index, &[]);
        preview.unavailable = true;
        return (preview, None);
    };
    let entries: Vec<_> = inbox
        .entries
        .into_iter()
        .filter(|entry| !entry.trashed)
        .collect();
    let preview = build_preview(&accounts, account_index, &entries);
    (preview, Some((account, entries)))
}
