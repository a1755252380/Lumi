//! 设置页按账号保留查询状态。后台线程只持有取消标记和自己的发送端，
//! 移除账号后，即使网络调用稍后才返回，也无法覆盖其他账号的数据。
use super::{QuotaRow, QuotaSnapshot, QuotaSource, QuotaStatus, native};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};

const MAX_ACTIVE: usize = 4;

struct Request {
    rx: Receiver<Vec<QuotaSnapshot>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Request {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

pub(super) struct PreviewAccount {
    source: QuotaSource,
    pub(super) items: Vec<QuotaSnapshot>,
    pub(super) updated: Option<String>,
    error: Option<String>,
    queued: bool,
    request: Option<Request>,
}

impl PreviewAccount {
    pub(super) fn new(source: QuotaSource) -> Self {
        Self {
            source,
            items: Vec::new(),
            updated: None,
            error: None,
            queued: true,
            request: None,
        }
    }

    pub(super) fn busy(&self) -> bool {
        self.queued || self.request.is_some()
    }

    pub(super) fn queue(&mut self) {
        if !self.busy() {
            self.queued = true;
        }
    }

    pub(super) fn complete(&mut self, items: Vec<QuotaSnapshot>) {
        self.queued = false;
        self.request = None;
        if items
            .iter()
            .any(|s| !matches!(s.status, QuotaStatus::Error(_)))
        {
            self.items = items;
            self.updated = Some(
                chrono::Local::now()
                    .format("更新于 %m-%d %H:%M:%S")
                    .to_string(),
            );
            self.error = None;
        } else {
            self.error = Some(
                items
                    .into_iter()
                    .find_map(|s| match s.status {
                        QuotaStatus::Error(reason) => Some(reason),
                        _ => None,
                    })
                    .unwrap_or_else(|| "暂无额度数据".into()),
            );
        }
    }

    pub(super) fn status(&self) -> Option<QuotaRow> {
        let detail = match (&self.error, &self.updated) {
            (Some(error), Some(time)) => format!("上次数据（{time}） · {error}"),
            (Some(error), None) => error.clone(),
            (None, None) if self.queued => "等待查询…".into(),
            (None, None) => "正在查询…".into(),
            _ => return None,
        };
        let label = if self.source.account_label.is_empty() {
            &self.source.provider
        } else {
            &self.source.account_label
        };
        Some(QuotaRow {
            label: label.as_str().into(),
            warning: self.error.is_some(),
            detail: detail.into(),
            percent: -1.0,
            ..Default::default()
        })
    }

    pub(super) fn poll(&mut self) {
        let Some(request) = &self.request else { return };
        match request.rx.try_recv() {
            Ok(items) => self.complete(items),
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                self.request = None;
                self.error = Some("查询中断，请重试".into());
            }
        }
    }

    fn start(&mut self, recipient: usize) {
        let source = self.source.clone();
        let (tx, rx) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&cancelled);
        self.queued = false;
        let worker = std::thread::Builder::new()
            .name("settings-quota".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(|| {
                    lumi_quota::read_sources(&[source], &|| stop.load(Ordering::Acquire))
                });
                if let Ok(items) = result {
                    let _ = tx.send(items);
                }
                drop(tx);
                if !stop.load(Ordering::Acquire) {
                    native::post(recipient, native::QUOTA_READY);
                }
            });
        if worker.is_ok() {
            self.request = Some(Request { rx, cancelled });
        } else {
            self.error = Some("无法启动额度刷新，请重试".into());
        }
    }
}

pub(super) fn reconcile(accounts: &mut Vec<PreviewAccount>, sources: Vec<QuotaSource>) {
    if accounts.iter().map(|a| &a.source).eq(&sources) {
        return;
    }
    let mut previous = std::mem::take(accounts);
    for source in sources {
        let account = match previous.iter().position(|a| a.source == source) {
            Some(index) => previous.remove(index),
            None => PreviewAccount::new(source),
        };
        accounts.push(account);
    }
}

// 同一平台的账号依次查询，避免并发启动多个相同 CLI 或集中请求同一接口。
fn next(accounts: &[PreviewAccount]) -> Option<usize> {
    if accounts.iter().filter(|a| a.request.is_some()).count() >= MAX_ACTIVE {
        return None;
    }
    accounts.iter().position(|a| {
        a.queued
            && !accounts
                .iter()
                .any(|b| b.request.is_some() && a.source.provider == b.source.provider)
    })
}

pub(super) fn schedule(accounts: &mut [PreviewAccount], recipient: usize) {
    while let Some(index) = next(accounts) {
        accounts[index].start(recipient);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(provider: &str) -> QuotaSource {
        QuotaSource {
            provider: provider.into(),
            account_label: "同名".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    fn snapshot(status: QuotaStatus) -> QuotaSnapshot {
        QuotaSnapshot {
            provider: "codex_cli".into(),
            source_account: "同名".into(),
            account_label: "同名 · 本周".into(),
            used: 12.0,
            limit: 100.0,
            unit: "%".into(),
            reset_at: None,
            window_seconds: None,
            balance_details: None,
            status,
            accent_rgb: None,
        }
    }

    fn pending(a: &mut PreviewAccount) -> mpsc::Sender<Vec<QuotaSnapshot>> {
        let (tx, rx) = mpsc::channel();
        a.request = Some(Request {
            rx,
            cancelled: Arc::new(AtomicBool::new(false)),
        });
        a.queued = false;
        tx
    }

    #[test]
    fn independent_accounts_publish_in_place_and_ignore_late_results() {
        let mut entries = vec![];
        reconcile(&mut entries, vec![source("slow"), source("codex_cli")]);
        let slow = pending(&mut entries[0]);
        let fast = pending(&mut entries[1]);
        fast.send(vec![snapshot(QuotaStatus::Ok)]).unwrap();
        for entry in &mut entries {
            entry.poll();
        }
        assert!(entries[0].busy());
        assert!(!entries[1].busy());
        reconcile(&mut entries, vec![source("codex_cli")]);
        assert!(slow.send(vec![]).is_err());
        assert_eq!(entries[0].items[0].used, 12.0);
        assert_eq!(next(&entries), None);
    }

    #[test]
    fn transient_errors_keep_timestamp_until_success() {
        let mut a = PreviewAccount::new(source("codex_cli"));
        a.complete(vec![snapshot(QuotaStatus::Ok)]);
        let time = a.updated.clone();
        a.queue();
        a.complete(vec![snapshot(QuotaStatus::Error("超时".into()))]);
        assert_eq!(a.updated, time);
        assert_eq!(a.items[0].used, 12.0);
        assert!(a.status().unwrap().detail.contains("上次数据"));
        a.complete(vec![snapshot(QuotaStatus::Ok)]);
        assert!(a.status().is_none());
    }

    #[test]
    fn scheduler_bounds_parallelism_and_coalesces_retries() {
        let mut entries = ["a", "a", "b", "c", "d", "e"].map(|p| PreviewAccount::new(source(p)));
        let mut senders = Vec::new();
        for i in [0, 2, 3, 4] {
            assert_eq!(next(&entries), Some(i));
            senders.push(pending(&mut entries[i]));
            entries[i].queue();
            assert!(!entries[i].queued);
        }
        assert_eq!(next(&entries), None);
        drop(senders);
        entries[0].poll();
        assert!(entries[0].status().unwrap().warning);
        assert_eq!(next(&entries), Some(1));
    }
}
