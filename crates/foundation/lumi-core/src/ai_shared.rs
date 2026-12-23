//! 宿主和设置中心共用的工作线程账本。只落盘本日计数、插件标识和限频时间。
use super::UsageKind;
use crate::config::AppConfig;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct DailyUsage {
    pub utc_day: u64,
    pub sources: BTreeMap<String, Counts>,
}
#[derive(Default, Serialize, Deserialize, Clone, Debug)]
pub struct Counts {
    pub requests: u64,
    pub tokens: u64,
    pub reserved: u64,
    #[serde(default)]
    pub succeeded: u64,
    #[serde(default)]
    pub failed: u64,
    #[serde(default)]
    pub last_failure: String,
    recent: Vec<u64>,
}

/// 只在工作线程打开。相同数据目录共享资源，便携版与不同用户保持独立。
fn root() -> PathBuf {
    #[cfg(not(test))]
    {
        AppConfig::data_dir().join("ai-usage")
    }
    #[cfg(test)]
    {
        static TEST_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        TEST_DIR
            .get_or_init(|| {
                std::env::temp_dir().join(format!("lumi-test-ai-{}-{}", std::process::id(), now()))
            })
            .clone()
    }
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn lock(path: &Path) -> Result<Option<File>, String> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "无法打开 AI 调度锁")?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(_) => Err("无法锁定 AI 调度状态".into()),
    }
}

// 只有读改写占用账本锁。网络等待期间仅持有并发槽位，进程退出由系统释放。
fn transaction<T>(
    dir: &Path,
    time: u64,
    write: bool,
    op: impl FnOnce(&mut DailyUsage) -> Result<T, String>,
) -> Result<T, String> {
    fs::create_dir_all(dir).map_err(|_| "无法创建 AI 用量目录")?;
    let mut guard = None;
    for _ in 0..100 {
        guard = lock(&dir.join("ledger.lock"))?;
        if guard.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let _guard = guard.ok_or("AI 用量账本繁忙，请稍后重试")?;
    let path = dir.join("today.json");
    let mut data: DailyUsage = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| "AI 用量账本损坏，已停止写入")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DailyUsage::default(),
        Err(_) => return Err("无法读取 AI 用量账本".into()),
    };
    let day = time / 86400;
    if day > data.utc_day {
        // 限频使用滚动窗口，跨日重置额度时仍保留最近一分钟的尝试。
        let mut carried = BTreeMap::new();
        for (id, mut counts) in data.sources {
            counts.recent.retain(|t| time.saturating_sub(*t) < 60);
            if !counts.recent.is_empty() {
                carried.insert(
                    id,
                    Counts {
                        recent: counts.recent,
                        ..Default::default()
                    },
                );
            }
        }
        data = DailyUsage {
            utc_day: day,
            sources: carried,
        };
    }
    let result = op(&mut data)?;
    if write {
        AppConfig::atomic_write(
            &path,
            &serde_json::to_vec(&data).map_err(|_| "无法编码 AI 用量")?,
        )
        .map_err(|_| "无法保存 AI 用量")?;
    }
    Ok(result)
}

/// 当前 UTC 日跨进程汇总。原有进程预算仍独立生效，禁止从 UI 线程同步读取。
pub fn today() -> Result<DailyUsage, String> {
    transaction(&root(), now(), false, |s| Ok(s.clone()))
}

// 每个逻辑调用只记录一次，不能把服务商原文或插件输入写入账本。
pub(crate) fn plugin_result(id: &str, result: &Result<String, String>) {
    let _ = transaction(&root(), now(), true, |data| {
        let counts = data.sources.entry(format!("plugin:{id}")).or_default();
        if let Err(err) = result {
            counts.failed = counts.failed.saturating_add(1);
            counts.last_failure = [
                ("额度", "额度不足"),
                ("余额", "余额不足"),
                ("欠费", "账户欠费"),
                ("并发", "并发已满"),
                ("繁忙", "服务繁忙"),
                ("授权", "授权失效"),
                ("频繁", "调用频繁"),
                ("权限", "权限不足"),
                ("超时", "请求超时"),
                ("DNS", "DNS 解析失败"),
                ("TLS", "TLS 连接失败"),
                ("代理", "代理异常"),
                ("密钥", "密钥异常"),
                ("中断", "响应中断"),
                ("停止", "插件已停止"),
                ("配置", "配置异常"),
                ("速率", "速率受限"),
                ("请求过快", "请求过快"),
                ("受限", "请求受限"),
                ("模型", "模型响应异常"),
                ("渠道", "渠道不可用"),
            ]
            .into_iter()
            .find_map(|(key, label)| err.contains(key).then_some(label))
            .unwrap_or("调用失败")
            .into();
        } else {
            counts.succeeded = counts.succeeded.saturating_add(1)
        }
        Ok(())
    });
}

pub(crate) struct Ticket {
    dir: PathBuf,
    source: String,
    time: u64,
    reserved: u64,
    estimate: u64,
    _slot: File,
}
impl Ticket {
    pub(crate) fn builtin(kind: UsageKind, estimate: usize) -> Result<Self, String> {
        Self::start(
            root(),
            now(),
            kind.label().into(),
            estimate as u64,
            if matches!(kind, UsageKind::Chat) {
                4
            } else {
                3
            },
            None,
        )
    }
    pub(crate) fn plugin(
        id: &str,
        estimate: usize,
        output: u32,
        limit: u64,
        rpm: u32,
    ) -> Result<Self, String> {
        Self::start(
            root(),
            now(),
            format!("plugin:{id}"),
            estimate as u64,
            2,
            Some((output, limit, rpm)),
        )
    }
    fn start(
        dir: PathBuf,
        time: u64,
        source: String,
        estimate: u64,
        slots: usize,
        policy: Option<(u32, u64, u32)>,
    ) -> Result<Self, String> {
        fs::create_dir_all(&dir).map_err(|_| "无法创建 AI 用量目录")?;
        let mut slot = None;
        // 倒序优先使用专属槽。即使两个插件和一个后台任务都在运行，聊天仍可立即发出。
        for i in (0..slots).rev() {
            slot = lock(&dir.join(format!("slot-{i}.lock")))?;
            if slot.is_some() {
                break;
            }
        }
        let slot = slot.ok_or("AI 并发已满，请稍后重试")?;
        let mut reserved = 0;
        if let Some((output, limit, rpm)) = policy {
            reserved = estimate.saturating_add(u64::from(output));
            transaction(&dir, time, true, |s| {
                let c = s.sources.entry(source.clone()).or_default();
                c.recent.retain(|t| time.saturating_sub(*t) < 60);
                if c.recent.len() >= rpm as usize {
                    return Err("插件调用过于频繁".into());
                }
                if c.tokens.saturating_add(c.reserved).saturating_add(reserved) > limit {
                    return Err("插件今日额度不足".into());
                }
                c.recent.push(time);
                c.reserved += reserved;
                Ok(())
            })?;
        }
        Ok(Self {
            dir,
            source,
            time,
            estimate,
            reserved,
            _slot: slot,
        })
    }
    pub(crate) fn finish(mut self, input: Option<u64>, output: Option<u64>) -> Result<(), String> {
        let tokens = input
            .unwrap_or(self.estimate)
            .saturating_add(output.unwrap_or_else(|| self.reserved.saturating_sub(self.estimate)));
        self.settle(Some(tokens))
    }
    fn settle(&mut self, tokens: Option<u64>) -> Result<(), String> {
        // 写入失败时保持保守预留，防止已付费请求被当作免费。跨日返回不能冲抵次日额度。
        let reserved = std::mem::take(&mut self.reserved);
        transaction(&self.dir, self.time, true, |s| {
            if s.utc_day != self.time / 86400 {
                return Ok(());
            }
            let c = s.sources.entry(self.source.clone()).or_default();
            c.reserved = c.reserved.saturating_sub(reserved);
            if let Some(tokens) = tokens {
                c.tokens = c.tokens.saturating_add(tokens);
                c.requests = c.requests.saturating_add(1);
            }
            Ok(())
        })
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        if self.reserved > 0 {
            let _ = self.settle(None);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    fn dir(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "lumi-p2-{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    fn plugin(d: &Path, t: u64, id: &str) -> Result<Ticket, String> {
        Ticket::start(d.into(), t, id.into(), 10, 2, Some((10, 30, 2)))
    }
    #[test]
    fn daily_budget_and_rate_are_isolated() {
        let d = dir("daily");
        let a = plugin(&d, 10, "a").unwrap();
        assert!(plugin(&d, 10, "a").is_err());
        let b = plugin(&d, 10, "b").unwrap();
        assert!(plugin(&d, 10, "c").is_err());
        let background = Ticket::start(d.clone(), 10, "background".into(), 3, 3, None).unwrap();
        assert!(Ticket::start(d.clone(), 10, "background".into(), 3, 3, None).is_err());
        Ticket::start(d.clone(), 10, "chat".into(), 3, 4, None)
            .unwrap()
            .finish(Some(3), Some(1))
            .unwrap();
        drop((background, b));
        a.finish(Some(4), Some(2)).unwrap();
        drop(plugin(&d, 11, "a").unwrap());
        assert!(plugin(&d, 12, "a").is_err());
        let pending = plugin(&d, 72, "a").unwrap();
        plugin(&d, 86401, "a").unwrap().finish(None, None).unwrap();
        pending.finish(Some(6), Some(4)).unwrap();
        let c = transaction(&d, 86402, false, |s| Ok(s.sources["a"].clone())).unwrap();
        assert_eq!((c.requests, c.tokens, c.reserved), (1, 20, 0));
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn two_processes_share_budget_and_release_slots() {
        const ENV: &str = "LUMI_TEST_AI_CHILD_DIR";
        if let Some(d) = std::env::var_os(ENV) {
            let d = PathBuf::from(d);
            assert!(plugin(&d, 11, "same").is_err());
            let t = plugin(&d, 11, "other").unwrap();
            t.finish(Some(7), Some(3)).unwrap();
            // 模拟进程未执行析构，系统仍应释放并发锁。
            let held = Ticket::start(d, 11, "bg".into(), 3, 2, None).unwrap();
            std::mem::forget(held);
            return;
        }
        let d = dir("process");
        let pending = plugin(&d, 10, "same").unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "ai_usage::shared::tests::two_processes_share_budget_and_release_slots",
            ])
            .env(ENV, &d)
            .status()
            .unwrap();
        assert!(result.success());
        assert_eq!(
            transaction(&d, 12, false, |s| Ok(s.sources["other"].tokens)).unwrap(),
            10
        );
        drop(plugin(&d, 12, "third").unwrap());
        drop(pending);
        fs::remove_dir_all(d).unwrap();
    }
}
