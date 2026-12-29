use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::{
    config::QuotaSource,
    event::{QuotaSnapshot, QuotaStatus},
};

use crate::{api_providers, cache::SourceKey, local_readers, provider::{QuotaProvider, error}};

pub(crate) const GROUP_COUNT: usize = 11;

/// Maps each provider to one of 11 independent worker groups, matching
/// `xiaotang-daozai-main`'s grouped worker pool (`service_group`).
pub(crate) fn service_group(provider: &str) -> usize {
    match provider.trim().to_ascii_lowercase().as_str() {
        "deepseek" => 1,
        "workbuddy" => 2,
        "opencode_go" | "opencode-go" | "opencode go" => 3,
        "minimax" | "minimax_cn" | "minimax_global" => 4,
        "glm" | "glm_cn" | "glm_global" | "glm_coding" | "zai" | "zhipu" => 5,
        "newapi" | "new_api" | "new-api" | "new_api_user" | "relay_general" | "relay_custom"
        | "openai" | "openai_compatible" => 6,
        "oneapi" | "one_api" | "one-api" => 7,
        "sub2api" | "sub2_api" | "sub2-api" => 8,
        "kiro" => 9,
        "antigravity" | "antigravity_local" | "antigravity_cli" | "antigravity_oauth" => 10,
        "mimo" => 1,
        "alibaba_token_plan" => 2,
        "copilot" => 3,
        "volcengine_ark" => 4,
        "cursor" => 5,
        "trae_cn" => 7,
        "qoder" => 8,
        "grok" => 9,
        _ => 0,
    }
}

pub(crate) fn cooldown_for_error(message: &str, retry_after: Option<u64>) -> u64 {
    if message.contains("频率受限") || message.contains("过于频繁") || message.contains("429") {
        return retry_after.unwrap_or(180).clamp(30, 3600);
    }
    if message.contains("暂不可用") {
        return 60;
    }
    if message.contains("请求失败") || message.contains("无法连接") || message.contains("读取额度响应失败") {
        return 30;
    }
    0
}

pub(crate) fn fetch_source(
    source: &QuotaSource,
    cancelled: &dyn Fn() -> bool,
) -> (Vec<QuotaSnapshot>, u64) {
    let _ = api_providers::take_retry_after();
    let normalized = source.provider.trim().to_ascii_lowercase();
    let provider: &dyn QuotaProvider = if matches!(
        normalized.as_str(),
        "claude"
            | "claude_local"
            | "gemini"
            | "gemini_local"
            | "antigravity"
            | "antigravity_local"
            | "codex"
            | "codex_local"
    ) {
        &local_readers::Local
    } else {
        &api_providers::Api
    };
    let items = provider.read(source, cancelled);
    let retry_after = api_providers::take_retry_after();
    let wait = items
        .iter()
        .find_map(|item| match &item.status {
            QuotaStatus::Error(msg) => {
                let secs = cooldown_for_error(msg, retry_after);
                (secs > 0).then_some(secs)
            }
            _ => None,
        })
        .unwrap_or(0);
    (items, wait)
}

pub(crate) struct GroupOutcome {
    pub index: usize,
    pub key: SourceKey,
    pub snapshots: Vec<QuotaSnapshot>,
}

#[derive(Default)]
struct GroupPending {
    tasks: Option<Vec<(usize, QuotaSource)>>,
    running: bool,
    cooldowns: HashMap<SourceKey, (Instant, String)>,
}

type SharedPending = Arc<Mutex<GroupPending>>;

struct GroupWorker {
    pending: SharedPending,
    wake: Option<mpsc::SyncSender<()>>,
    handle: Option<JoinHandle<()>>,
}

pub(crate) struct GroupedService {
    workers: HashMap<usize, GroupWorker>,
    results: mpsc::Sender<GroupOutcome>,
    pub rx: mpsc::Receiver<GroupOutcome>,
}

impl GroupedService {
    pub fn start() -> Self {
        let (results, rx) = mpsc::channel();
        Self {
            workers: HashMap::new(),
            results,
            rx,
        }
    }

    pub fn refresh(&mut self, sources: &[QuotaSource], cancelled: &Arc<AtomicBool>) -> bool {
        self.refresh_with(sources, cancelled, fetch_source)
    }

    pub fn refresh_with<F>(
        &mut self,
        sources: &[QuotaSource],
        cancelled: &Arc<AtomicBool>,
        run: F,
    ) -> bool
    where
        F: Fn(&QuotaSource, &dyn Fn() -> bool) -> (Vec<QuotaSnapshot>, u64) + Clone + Send + 'static,
    {
        let mut groups: Vec<Vec<(usize, QuotaSource)>> = (0..GROUP_COUNT).map(|_| Vec::new()).collect();
        for (index, source) in sources.iter().enumerate() {
            groups[service_group(&source.provider)].push((index, source.clone()));
        }

        for (group, tasks) in groups.into_iter().enumerate() {
            if let Some(worker) = self.workers.get(&group)
                && let Ok(mut pending) = worker.pending.lock()
                && pending.running
            {
                pending.tasks = Some(tasks);
                if let Some(wake) = &worker.wake
                    && matches!(wake.try_send(()), Err(mpsc::TrySendError::Disconnected(_)))
                {
                    return false;
                }
                continue;
            }
            if tasks.is_empty() {
                continue;
            }
            // Preserve per-source rate-limit cooldowns even if a worker was retired and restarted.
            let pending = self
                .workers
                .get(&group)
                .map(|worker| Arc::clone(&worker.pending))
                .unwrap_or_default();
            if let Ok(mut state) = pending.lock() {
                state.tasks = Some(tasks);
                state.running = true;
            } else {
                return false;
            }

            let next = Arc::clone(&pending);
            let results = self.results.clone();
            let cancel_flag = Arc::clone(cancelled);
            let run = run.clone();
            let (wake, requests) = mpsc::sync_channel::<()>(1);

            let spawned = thread::Builder::new()
                .name(format!("lumi-quota-{group}"))
                .spawn(move || {
                    let stopped = || cancel_flag.load(Ordering::Acquire);
                    while requests.recv().is_ok() {
                        if stopped() {
                            break;
                        }
                        let tasks = {
                            let Ok(mut state) = next.lock() else { break };
                            let Some(tasks) = state.tasks.take() else { continue };
                            if tasks.is_empty() {
                                state.running = false;
                                return;
                            }
                            let now = Instant::now();
                            state.cooldowns.retain(|_, (until, _)| *until > now);
                            tasks
                        };

                        for (index, source) in tasks {
                            if stopped() {
                                break;
                            }
                            let key = SourceKey::from_source(&source);
                            let cooldown = {
                                let Ok(state) = next.lock() else { break };
                                if state.tasks.as_ref().is_some_and(Vec::is_empty) {
                                    break;
                                }
                                state
                                    .cooldowns
                                    .get(&key)
                                    .filter(|(until, _)| *until > Instant::now())
                                    .map(|(_, message)| message.clone())
                            };
                            if let Some(message) = cooldown {
                                let outcome = GroupOutcome {
                                    index,
                                    key,
                                    snapshots: vec![error(&source, &message)],
                                };
                                if results.send(outcome).is_err() {
                                    return;
                                }
                                continue;
                            }

                            let (snapshots, wait) = run(&source, &stopped);
                            if stopped() {
                                break;
                            }
                            if wait > 0
                                && let Some(msg) = snapshots.iter().find_map(|s| match &s.status {
                                    QuotaStatus::Error(m) => Some(m.clone()),
                                    _ => None,
                                })
                                && let Ok(mut state) = next.lock()
                            {
                                state.cooldowns.insert(
                                    key.clone(),
                                    (Instant::now() + Duration::from_secs(wait.min(3600)), msg),
                                );
                            }
                            if results
                                .send(GroupOutcome {
                                    index,
                                    key,
                                    snapshots,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                    }
                    if let Ok(mut state) = next.lock() {
                        state.running = false;
                    }
                });

            let Ok(handle) = spawned else {
                if let Ok(mut state) = pending.lock() {
                    state.running = false;
                }
                return false;
            };
            let _ = wake.try_send(());
            self.workers.insert(
                group,
                GroupWorker {
                    pending,
                    wake: Some(wake),
                    handle: Some(handle),
                },
            );
        }
        true
    }

    pub fn shutdown(&mut self) {
        for worker in self.workers.values_mut() {
            if let Ok(mut state) = worker.pending.lock() {
                state.tasks = Some(Vec::new());
            }
            if let Some(wake) = worker.wake.take() {
                let _ = wake.try_send(());
            }
        }
        for worker in self.workers.values_mut() {
            if let Some(handle) = worker.handle.take() {
                let _ = handle.join();
            }
        }
    }
}

impl Drop for GroupedService {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    #[test]
    fn service_group_isolates_providers_into_eleven_groups() {
        assert_eq!(service_group("claude_local"), 0);
        assert_eq!(service_group("deepseek"), 1);
        assert_eq!(service_group("workbuddy"), 2);
        assert_eq!(service_group("opencode_go"), 3);
        assert_eq!(service_group("minimax"), 4);
        assert_eq!(service_group("glm_cn"), 5);
        assert_eq!(service_group("newapi"), 6);
        assert_eq!(service_group("one_api"), 7);
        assert_eq!(service_group("sub2api"), 8);
        assert_eq!(service_group("kiro"), 9);
        assert_eq!(service_group("antigravity_cli"), 10);
    }

    #[test]
    fn rate_limited_source_uses_cooldown_and_skips_redundant_fetches() {
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_ref = Arc::clone(&calls);
        let cancelled = Arc::new(AtomicBool::new(false));
        let mut service = GroupedService::start();
        let sources = vec![QuotaSource {
            provider: "deepseek".into(),
            account_label: "API".into(),
            endpoint: None,
            credential: Some("k".into()),
            accent_rgb: None,
        }];

        let runner = move |source: &QuotaSource, _: &dyn Fn() -> bool| {
            calls_ref.fetch_add(1, Ordering::SeqCst);
            (vec![error(source, "额度接口请求频率受限")], 180)
        };

        assert!(service.refresh_with(&sources, &cancelled, runner.clone()));
        let first = service.rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(matches!(first.snapshots[0].status, QuotaStatus::Error(_)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        // Second refresh within cooldown returns the cached rate-limit error without invoking runner.
        assert!(service.refresh_with(&sources, &cancelled, runner));
        let second = service.rx.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(matches!(second.snapshots[0].status, QuotaStatus::Error(_)));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        cancelled.store(true, Ordering::Release);
        service.shutdown();
    }
}
