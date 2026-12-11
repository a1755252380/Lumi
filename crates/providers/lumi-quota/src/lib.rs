pub mod provider;
mod api_providers;
mod cache;
mod local_readers;
mod protocols;
mod service;

use std::{
    io,
    sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::{config::{Quota, QuotaSource}, event::{LumiEvent, QuotaSnapshot}};
use cache::{QuotaCache, SourceKey};
use service::GroupedService;

pub fn effective_sources(config: &Quota) -> Vec<QuotaSource> {
    config.providers.clone()
}

pub fn has_active_sources(config: &Quota) -> bool {
    !effective_sources(config).is_empty()
}

pub fn read_sources(sources: &[QuotaSource], cancelled: &dyn Fn() -> bool) -> Vec<QuotaSnapshot> {
    let mut next = Vec::new();
    for source in sources {
        if cancelled() {
            break;
        }
        next.extend(service::fetch_source(source, cancelled).0);
    }
    next
}

enum Command {
    Stop,
    Refresh,
}

pub struct QuotaMonitor {
    cancelled: Arc<AtomicBool>,
    command: mpsc::Sender<Command>,
    worker: Option<JoinHandle<()>>,
}

impl QuotaMonitor {
    pub fn start(config: &Quota, publish: impl Fn(LumiEvent) + Send + 'static) -> io::Result<Option<Self>> {
        let sources = effective_sources(config);
        if !config.enabled || sources.is_empty() {
            return Ok(None);
        }
        let (command, signal) = mpsc::channel();
        let cancelled = Arc::new(AtomicBool::new(false));
        let running = Arc::clone(&cancelled);
        let interval = Duration::from_secs(u64::from(config.poll_interval_secs.max(1)));
        let worker = thread::Builder::new().name("lumi-quota".into()).spawn(move || {
            let mut cache = QuotaCache::load_default();
            let keys: Vec<SourceKey> = sources.iter().map(SourceKey::from_source).collect();
            let mut slots: Vec<Option<Vec<QuotaSnapshot>>> = sources
                .iter()
                .map(|source| cache.get(source))
                .collect();
            let mut previous: Vec<QuotaSnapshot> = Vec::new();

            // Publish any valid cached snapshots immediately on startup.
            let initial: Vec<QuotaSnapshot> = slots
                .iter()
                .flatten()
                .flat_map(|items| items.iter().cloned())
                .collect();
            if !initial.is_empty() && !running.load(Ordering::Acquire) {
                previous = initial.clone();
                publish(LumiEvent::QuotaUpdated(initial));
            }

            let mut service = GroupedService::start();
            let mut reported = vec![false; sources.len()];
            let mut dirty = false;
            let mut cache_dirty = false;
            let mut force_publish = true;
            let mut first_arrival: Option<Instant> = None;
            let mut next_poll = Instant::now() + interval;

            service.refresh(&sources, &running);

            while !running.load(Ordering::Acquire) {
                let in_flight = reported.iter().any(|&done| !done);
                let wait = if in_flight {
                    Duration::from_millis(35)
                } else {
                    next_poll
                        .saturating_duration_since(Instant::now())
                        .min(Duration::from_millis(250))
                };

                match service.rx.recv_timeout(wait) {
                    Ok(outcome) => {
                        if outcome.index < sources.len() && keys[outcome.index] == outcome.key {
                            if cache.update(&sources[outcome.index], &outcome.snapshots) {
                                cache_dirty = true;
                            }
                            slots[outcome.index] = Some(outcome.snapshots);
                            reported[outcome.index] = true;
                            dirty = true;
                            first_arrival.get_or_insert_with(Instant::now);
                        }
                        // Drain any additional outcomes already queued.
                        while let Ok(more) = service.rx.try_recv() {
                            if more.index < sources.len() && keys[more.index] == more.key {
                                if cache.update(&sources[more.index], &more.snapshots) {
                                    cache_dirty = true;
                                }
                                slots[more.index] = Some(more.snapshots);
                                reported[more.index] = true;
                                dirty = true;
                                first_arrival.get_or_insert_with(Instant::now);
                            }
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }

                let all_done = reported.iter().all(|&done| done);
                let progressive_ready = first_arrival
                    .is_some_and(|at| at.elapsed() >= Duration::from_millis(350));
                if dirty && (all_done || progressive_ready) && !running.load(Ordering::Acquire) {
                    let merged: Vec<QuotaSnapshot> = slots
                        .iter()
                        .flatten()
                        .flat_map(|items| items.iter().cloned())
                        .collect();
                    if force_publish || merged != previous {
                        previous = merged.clone();
                        publish(LumiEvent::QuotaUpdated(merged));
                    }
                    if cache_dirty {
                        cache.save();
                        cache_dirty = false;
                    }
                    dirty = false;
                    if all_done {
                        force_publish = false;
                        first_arrival = None;
                    } else {
                        first_arrival = Some(Instant::now());
                    }
                }

                let mut trigger_refresh = false;
                loop {
                    match signal.try_recv() {
                        Ok(Command::Refresh) => {
                            force_publish = true;
                            trigger_refresh = true;
                        }
                        Ok(Command::Stop) | Err(mpsc::TryRecvError::Disconnected) => {
                            running.store(true, Ordering::Release);
                            break;
                        }
                        Err(mpsc::TryRecvError::Empty) => break,
                    }
                }
                if running.load(Ordering::Acquire) {
                    break;
                }
                let now = Instant::now();
                if trigger_refresh || now >= next_poll {
                    reported.fill(false);
                    first_arrival = None;
                    next_poll = now + interval;
                    service.refresh(&sources, &running);
                }
            }
            if cache_dirty {
                cache.save();
            }
            service.shutdown();
        })?;
        Ok(Some(Self { cancelled, command, worker: Some(worker) }))
    }

    pub fn refresh(&self) {
        let _ = self.command.send(Command::Refresh);
    }

    pub fn stop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        let _ = self.command.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for QuotaMonitor {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_publishes_local_reports_and_unavailable_sources_together() {
        let path = std::env::temp_dir().join(format!(
            "lumi-quota-antigravity-{}.json",
            std::process::id()
        ));
        std::fs::write(
            &path,
            serde_json::to_vec(&serde_json::json!({
                "status": "SUCCESS",
                "num_turns": 0,
                "command": {
                    "name": "usage",
                    "data": {"groups": [{"buckets": [
                        {"id": "gemini-5h", "remaining_fraction": 0.25}
                    ]}]}
                }
            }))
            .unwrap(),
        )
        .unwrap();
        let config = Quota {
            enabled: true,
            auto_local_claude: false,
            auto_local_codex: false,
            auto_local_gemini: false,
            auto_local_antigravity: false,
            providers: [
                ("claude_local", "Claude", Some(path.with_extension("missing.json"))),
                ("antigravity_local", "Work", Some(path.clone())),
                ("deepseek", "API", None),
            ]
            .into_iter()
            .map(|(provider, label, endpoint)| QuotaSource {
                provider: provider.into(),
                account_label: label.into(),
                endpoint: endpoint.map(|path| path.to_string_lossy().into_owned()),
                credential: None,
                accent_rgb: None,
            })
            .collect(),
            ..Quota::default()
        };
        let (sender, receiver) = mpsc::channel();
        let mut monitor = QuotaMonitor::start(&config, move |event| {
            let _ = sender.send(event);
        })
        .unwrap()
        .unwrap();
        let event = receiver.recv_timeout(Duration::from_secs(5));
        monitor.stop();
        std::fs::remove_file(path).unwrap();
        let LumiEvent::QuotaUpdated(items) = event.unwrap() else {
            panic!("expected a quota event");
        };
        use lumi_core::event::QuotaStatus;

        assert_eq!(items.len(), 3);
        assert_eq!(items[0].provider, "claude_local");
        assert!(matches!(items[0].status, QuotaStatus::Error(_)));
        assert_eq!(items[1].provider, "antigravity_local");
        assert_eq!(items[1].account_label, "Work · Gemini 5 小时");
        assert_eq!((items[1].used, items[1].limit), (75.0, 100.0));
        assert_eq!(items[2].provider, "deepseek");
        assert!(matches!(items[2].status, QuotaStatus::Error(_)));
    }

    #[test]
    fn effective_sources_only_returns_user_configured_providers() {
        let mut config = Quota {
            auto_local_claude: true,
            auto_local_codex: true,
            auto_local_gemini: true,
            auto_local_antigravity: true,
            ..Quota::default()
        };
        assert!(!has_active_sources(&config));
        assert!(effective_sources(&config).is_empty());

        config.providers.push(QuotaSource {
            provider: "codex_local".into(),
            account_label: "Codex 本地缓存".into(),
            endpoint: None,
            credential: None,
            accent_rgb: Some([16, 163, 127]),
        });
        assert!(has_active_sources(&config));
        assert_eq!(effective_sources(&config), config.providers);
    }
}
