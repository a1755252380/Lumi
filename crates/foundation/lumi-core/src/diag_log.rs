//! 轻量本地滚动诊断日志与异常退出自愈守卫。
//! 严格禁止写入用户输入、通知正文、剪贴板、令牌等任何隐私内容，仅记录模块事件码与错误摘要。
use crate::config::AppConfig;
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_LOG_BYTES: u64 = 256 * 1024;
static LOG_LOCK: Mutex<()> = Mutex::new(());

fn diag_dir() -> PathBuf {
    AppConfig::data_dir().join("diagnostics")
}

/// 向 `diagnostics/lumi-diag.log` 追加一行结构化诊断事件（超过 256 KB 自动轮转）。
pub fn log_event(scope: &str, detail: &str) {
    let dir = diag_dir();
    let _ = write_event_to(&dir, scope, detail);
}

fn write_event_to(dir: &Path, scope: &str, detail: &str) -> std::io::Result<()> {
    let _guard = LOG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    fs::create_dir_all(dir)?;
    let path = dir.join("lumi-diag.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() >= MAX_LOG_BYTES) {
        let prev = dir.join("lumi-diag.prev.log");
        let _ = fs::remove_file(&prev);
        let _ = fs::rename(&path, &prev);
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let clean: String = detail
        .chars()
        .take(240)
        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
        .collect();
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    writeln!(file, "[{ts}] [{scope}] {clean}")
}

/// 进程运行会话守卫：启动写入 `session.active`，正常退出时删除。
/// 若启动时发现旧标记仍在，说明上次进程可能异常崩溃或被强杀，供宿主触发状态自愈。
pub struct RuntimeSessionGuard {
    marker: PathBuf,
    pub unclean_previous: bool,
}

impl RuntimeSessionGuard {
    pub fn enter() -> Self {
        Self::enter_in(diag_dir())
    }

    fn enter_in(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        let marker = dir.join("session.active");
        let unclean_previous = marker.exists();
        let pid = std::process::id();
        let _ = fs::write(&marker, format!("{pid}\n"));
        if unclean_previous {
            let _ = write_event_to(
                &dir,
                "recovery",
                &format!("detected_unclean_previous_exit pid={pid}"),
            );
        } else {
            let _ = write_event_to(&dir, "lifecycle", &format!("startup pid={pid}"));
        }
        Self {
            marker,
            unclean_previous,
        }
    }
}

impl Drop for RuntimeSessionGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.marker);
        if let Some(dir) = self.marker.parent() {
            let _ = write_event_to(dir, "lifecycle", "clean_shutdown");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_guard_detects_unclean_exit_and_clears_on_drop() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-diag-test-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&dir);
        {
            let first = RuntimeSessionGuard::enter_in(dir.clone());
            assert!(!first.unclean_previous);
            assert!(dir.join("session.active").exists());
            // 模拟异常未正常 drop
            std::mem::forget(first);
        }
        {
            let second = RuntimeSessionGuard::enter_in(dir.clone());
            assert!(second.unclean_previous);
        }
        assert!(!dir.join("session.active").exists());
        let log = fs::read_to_string(dir.join("lumi-diag.log")).unwrap();
        assert!(log.contains("detected_unclean_previous_exit"));
        assert!(log.contains("clean_shutdown"));
        let _ = fs::remove_dir_all(&dir);
    }
}
