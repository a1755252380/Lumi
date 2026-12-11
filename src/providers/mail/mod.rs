use std::{sync::mpsc, thread};

use lumi_core::{
    config::MailAccount,
    event::{LumiEvent, MailPreview, MailboxPreview},
};
use lumi_mail::inbox::{self, Entry};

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
                let (preview, mailbox) = load_mailbox(index);
                current = mailbox;
                LumiEvent::MailboxUpdated(preview)
            }
            Request::Body(key) => {
                let body = current.as_ref().and_then(|(account, entries)| {
                    let entry = entries.iter().find(|entry| entry.state_key == key)?;
                    let body = inbox::body(account, entry).ok()?;
                    Some(body.text.chars().take(1200).collect())
                });
                LumiEvent::MailPreviewLoaded { key, body }
            }
        };
        events.send(event);
    }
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
    let mut preview = MailboxPreview {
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
        account_index: index.min(accounts.len().saturating_sub(1)),
        ..MailboxPreview::default()
    };
    let Some(account) = accounts.into_iter().nth(preview.account_index) else {
        return (preview, None);
    };
    let Ok(inbox) = inbox::list(&account) else {
        preview.unavailable = true;
        return (preview, None);
    };
    let entries: Vec<_> = inbox
        .entries
        .into_iter()
        .filter(|entry| !entry.trashed)
        .collect();
    preview.entries = entries
        .iter()
        .map(|entry| MailPreview {
            key: entry.state_key.clone(),
            subject: entry.subject.clone(),
            sender: entry.sender.clone(),
            date: entry.date.clone(),
            unread: !entry.seen,
            verification: entry.is_verification_mail(),
        })
        .collect();
    (preview, Some((account, entries)))
}
