//! L0 本地 LRU 缓存 + 在线接口熔断器（落盘于 cache_dir，不存截图原图）

use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAX_CACHE_ENTRIES: usize = 512;
const MAX_CACHE_TEXT_LEN: usize = 512;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PersistedEntry {
    key: String,
    value: String,
}

pub struct TranslationCache {
    path: Option<PathBuf>,
    map: HashMap<String, String>,
    order: VecDeque<String>,
}

impl TranslationCache {
    pub fn open(cache_dir: Option<&std::path::Path>) -> Self {
        let path = cache_dir.map(|d| d.join("l0_translate_lru.json"));
        let mut cache = Self {
            path: path.clone(),
            map: HashMap::new(),
            order: VecDeque::new(),
        };
        if let Some(ref p) = path {
            if let Ok(bytes) = fs::read(p) {
                if let Ok(items) = serde_json::from_slice::<Vec<PersistedEntry>>(&bytes) {
                    for item in items.into_iter().take(MAX_CACHE_ENTRIES) {
                        cache.order.push_back(item.key.clone());
                        cache.map.insert(item.key, item.value);
                    }
                }
            }
        }
        cache
    }

    fn make_key(src_is_zh: bool, text: &str) -> String {
        format!("{}:{}", if src_is_zh { "zh" } else { "en" }, text.trim())
    }

    pub fn get(&mut self, src_is_zh: bool, text: &str) -> Option<String> {
        let key = Self::make_key(src_is_zh, text);
        let val = self.map.get(&key)?.clone();
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
            self.order.push_back(key);
        }
        Some(val)
    }

    pub fn put(&mut self, src_is_zh: bool, text: &str, translated: String) {
        if text.len() > MAX_CACHE_TEXT_LEN {
            return;
        }
        let key = Self::make_key(src_is_zh, text);
        if let Some(pos) = self.order.iter().position(|k| k == &key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
        self.map.insert(key, translated);

        while self.order.len() > MAX_CACHE_ENTRIES {
            if let Some(oldest) = self.order.pop_front() {
                self.map.remove(&oldest);
            }
        }
        self.persist();
    }

    fn persist(&self) {
        let Some(ref p) = self.path else { return };
        let items: Vec<PersistedEntry> = self
            .order
            .iter()
            .filter_map(|k| {
                self.map.get(k).map(|v| PersistedEntry {
                    key: k.clone(),
                    value: v.clone(),
                })
            })
            .collect();
        if let Ok(bytes) = serde_json::to_vec(&items) {
            let tmp = p.with_extension("json.tmp");
            if fs::write(&tmp, bytes).is_ok() {
                let _ = fs::rename(&tmp, p);
            }
        }
    }
}

pub struct CircuitBreaker {
    consecutive_failures: u32,
    tripped_until: Option<Instant>,
    threshold: u32,
    cooldown: Duration,
}

impl CircuitBreaker {
    pub fn new(threshold: u32, cooldown: Duration) -> Self {
        Self {
            consecutive_failures: 0,
            tripped_until: None,
            threshold,
            cooldown,
        }
    }

    pub fn is_open(&mut self) -> bool {
        if let Some(until) = self.tripped_until {
            if Instant::now() < until {
                return true;
            }
            self.tripped_until = None;
            self.consecutive_failures = 0;
        }
        false
    }

    pub fn record_success(&mut self) {
        self.consecutive_failures = 0;
        self.tripped_until = None;
    }

    pub fn record_failure(&mut self) {
        self.consecutive_failures += 1;
        if self.consecutive_failures >= self.threshold {
            self.tripped_until = Some(Instant::now() + self.cooldown);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn breaker_trips_after_two_failures() {
        let mut cb = CircuitBreaker::new(2, Duration::from_secs(300));
        assert!(!cb.is_open());
        cb.record_failure();
        assert!(!cb.is_open());
        cb.record_failure();
        assert!(cb.is_open());
        cb.record_success();
        assert!(!cb.is_open());
    }
}
