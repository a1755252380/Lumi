use std::time::{Duration, Instant};

use lumi_core::event::{MailPreview, MailboxPreview, OtpAlert};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum MailFilter {
    #[default]
    All,
    Verification,
    Other,
}

#[derive(Default)]
pub(crate) struct MailboxState {
    pub snapshot: MailboxPreview,
    pub filter: MailFilter,
    pub page: usize,
    pub loading: bool,
    visible: bool,
    loaded_at: Option<Instant>,
}

pub(crate) struct MailDetail {
    pub summary: MailPreview,
    pub body: MailBody,
}

pub(crate) enum MailBody {
    Loading,
    Text(String),
    Unavailable,
}

impl MailboxState {
    pub fn on_visibility(&mut self, visible: bool, now: Instant) -> Option<usize> {
        let was_visible = std::mem::replace(&mut self.visible, visible);
        let entering = visible && !was_visible;
        if entering
            && self.loaded_at.is_none_or(|loaded| {
                now.saturating_duration_since(loaded) >= Duration::from_secs(45)
            })
        {
            self.refresh(self.snapshot.account_index)
        } else {
            None
        }
    }

    pub fn refresh(&mut self, index: usize) -> Option<usize> {
        if self.loading {
            return None;
        }
        self.loading = true;
        Some(index)
    }

    pub fn update(&mut self, snapshot: MailboxPreview, now: Instant) {
        if self.snapshot.account_index != snapshot.account_index
            || self.snapshot.accounts != snapshot.accounts
        {
            self.page = 0;
        }
        self.loaded_at = Some(now);
        self.loading = false;
        self.snapshot = snapshot;
    }

    pub fn select_filter(&mut self, filter: MailFilter) {
        if self.filter != filter {
            self.filter = filter;
            self.page = 0;
        }
    }

    pub fn entries<'a>(
        &'a self,
        alert: Option<&'a OtpAlert>,
    ) -> impl Iterator<Item = &'a MailPreview> {
        let account = self.snapshot.accounts.get(self.snapshot.account_index);
        self.snapshot.entries.iter().filter(move |entry| {
            let verification = entry.verification
                || alert.is_some_and(|alert| {
                    account.is_some_and(|account| *account == alert.account_label)
                        && !alert.subject.is_empty()
                        && entry.subject == alert.subject
                        && entry.sender == alert.sender
                });
            match self.filter {
                MailFilter::All => true,
                MailFilter::Verification => verification,
                MailFilter::Other => !verification,
            }
        })
    }
}
