//! 五级零浪费翻译路由器
//! L0 本地 LRU 缓存 -> L1 Google(1.5s 超时 + 5分钟熔断) -> L2 Edge / MyMemory
//! -> L3 本地 ct2rs 离线兜底 (DNS/无网 0 等待直切) -> L4 宿主 AI (手动按需 / 显式开关兜底)

pub mod ai;
pub mod cache;
pub mod edge;
pub mod google;
pub mod mymemory;
pub mod offline_ct2;

use crate::config::{OfflineModelId, OnlineEngine, SnapTranslateConfig};
use crate::storage_paths::PluginDirs;
use cache::{CircuitBreaker, TranslationCache};
use offline_ct2::OfflineTranslatorManager;
use std::time::{Duration, Instant};

#[derive(Debug)]
pub enum TranslateError {
    NetworkUnreachable(String),
    Timeout(String),
    RateLimited,
    OfflineUnavailable(String),
    Other(String),
}

impl TranslateError {
    pub fn from_ureq(err: ureq::Error) -> Self {
        match err {
            ureq::Error::Status(429, _) => Self::RateLimited,
            ureq::Error::Status(code, _) => Self::Other(format!("HTTP {code}")),
            ureq::Error::Transport(t) => {
                let kind = t.kind();
                let msg = t.to_string();
                match kind {
                    ureq::ErrorKind::Dns | ureq::ErrorKind::ConnectionFailed => {
                        Self::NetworkUnreachable(msg)
                    }
                    ureq::ErrorKind::Io => {
                        if msg.contains("timed out") || msg.contains("TimedOut") {
                            Self::Timeout(msg)
                        } else {
                            Self::NetworkUnreachable(msg)
                        }
                    }
                    _ => Self::Other(msg),
                }
            }
        }
    }

    pub fn is_network_down(&self) -> bool {
        matches!(self, Self::NetworkUnreachable(_))
    }

    pub fn detail(&self) -> &str {
        match self {
            Self::NetworkUnreachable(s)
            | Self::Timeout(s)
            | Self::OfflineUnavailable(s)
            | Self::Other(s) => s.as_str(),
            Self::RateLimited => "请求过于频繁 (HTTP 429)",
        }
    }
}

#[derive(Debug, Clone)]
pub struct RouteResult {
    pub text: String,
    pub status_line: String,
    pub status_level: i32,
    pub need_ai_fallback: bool,
}

pub struct TranslationRouter {
    cache: TranslationCache,
    google_breaker: CircuitBreaker,
    offline: OfflineTranslatorManager,
}

impl TranslationRouter {
    pub fn new(dirs: Option<&PluginDirs>) -> Self {
        Self {
            cache: TranslationCache::open(dirs.map(|d| d.cache_dir.as_path())),
            google_breaker: CircuitBreaker::new(2, Duration::from_secs(300)),
            offline: OfflineTranslatorManager::new(),
        }
    }

    pub fn offline_idle_remaining(&self, limit: Duration) -> Option<Duration> {
        self.offline.idle_remaining(limit)
    }

    pub fn unload_offline_now(&mut self) {
        self.offline.unload_now();
    }

    pub fn is_offline_loaded(&self) -> bool {
        self.offline.is_loaded()
    }

    pub fn translate(
        &mut self,
        dirs: Option<&PluginDirs>,
        cfg: &SnapTranslateConfig,
        active_offline: OfflineModelId,
        active_engine: OnlineEngine,
        raw_text: &str,
        src_is_zh: bool,
    ) -> RouteResult {
        let text = raw_text.trim();
        if text.is_empty() {
            return RouteResult {
                text: String::new(),
                status_line: "等待输入...".into(),
                status_level: 0,
                need_ai_fallback: false,
            };
        }

        if let Some(hit) = self.cache.get(src_is_zh, text) {
            return RouteResult {
                text: hit,
                status_line: "L0 缓存命中 · 0ms · 0 Token".into(),
                status_level: 0,
                need_ai_fallback: false,
            };
        }

        let started = Instant::now();
        let order = match active_engine {
            OnlineEngine::Google => [OnlineEngine::Google, OnlineEngine::Edge, OnlineEngine::Mymemory],
            OnlineEngine::Edge => [OnlineEngine::Edge, OnlineEngine::Mymemory, OnlineEngine::Google],
            OnlineEngine::Mymemory => [OnlineEngine::Mymemory, OnlineEngine::Edge, OnlineEngine::Google],
        };

        let mut downgraded_from: Option<&'static str> = None;
        let mut fast_offline = false;

        for engine in order {
            if engine == OnlineEngine::Google && self.google_breaker.is_open() {
                downgraded_from.get_or_insert("Google(已熔断)");
                continue;
            }

            let attempt = match engine {
                OnlineEngine::Google => google::translate(text, src_is_zh),
                OnlineEngine::Edge => edge::translate(text, src_is_zh),
                OnlineEngine::Mymemory => mymemory::translate(text, src_is_zh),
            };

            match attempt {
                Ok(out) => {
                    if engine == OnlineEngine::Google {
                        self.google_breaker.record_success();
                    }
                    self.cache.put(src_is_zh, text, out.clone());
                    let ms = started.elapsed().as_millis();
                    let (status_line, level) = if let Some(prev) = downgraded_from {
                        (format!("{prev} → {} · {ms}ms", engine.as_str()), 1)
                    } else {
                        (format!("{} · {ms}ms · 0 Token", engine.as_str()), 0)
                    };
                    return RouteResult {
                        text: out,
                        status_line,
                        status_level: level,
                        need_ai_fallback: false,
                    };
                }
                Err(err) => {
                    if engine == OnlineEngine::Google {
                        self.google_breaker.record_failure();
                    }
                    downgraded_from.get_or_insert(engine.as_str());
                    if err.is_network_down() {
                        fast_offline = true;
                        break;
                    }
                }
            }
        }

        let mut offline_reason: Option<String> = None;
        if let Some(d) = dirs {
            match self.offline.translate(d, active_offline, text, src_is_zh) {
                Ok((out, model_used)) => {
                    let ms = started.elapsed().as_millis();
                    let prefix = if fast_offline {
                        "断网直切离线"
                    } else {
                        "在线不可用 → 离线兜底"
                    };
                    return RouteResult {
                        text: out,
                        status_line: format!("{prefix} · {} · {ms}ms", model_used.display_name()),
                        status_level: 3,
                        need_ai_fallback: false,
                    };
                }
                Err(err) => {
                    offline_reason = Some(err.detail().to_string());
                }
            }
        }

        if cfg.ai_fallback_enabled {
            return RouteResult {
                text: String::new(),
                status_line: "在线与离线均不可用，正在尝试宿主 AI 兜底...".into(),
                status_level: 1,
                need_ai_fallback: true,
            };
        }

        RouteResult {
            text: String::new(),
            status_line: offline_reason.unwrap_or_else(|| {
                "在线接口不可用且未启用离线模型（请在管理面板下载）".into()
            }),
            status_level: 1,
            need_ai_fallback: false,
        }
    }
}
