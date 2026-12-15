use std::{
    env,
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{ChildStdin, Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError},
    thread,
    time::{Duration, Instant},
};

use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::{Value, json};

use super::{Window, balance, cadence, reset};
use crate::provider::number;

const MAX_LINE: u64 = 1024 * 1024;
const NO_WINDOW: u32 = 0x0800_0000;
const CLI_MISSING: &str = "未找到 Codex CLI，请安装或填写 codex.exe 的绝对路径";

pub(crate) fn query(
    source: &QuotaSource,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let executable = executable(source.endpoint.as_deref()).ok_or(CLI_MISSING)?;
    let mut command = Command::new(executable);
    lumi_core::proxy::configure_command(&mut command);
    let mut child = command
        .args([
            "-s",
            "read-only",
            "-a",
            "never",
            "app-server",
            "--listen",
            "stdio://",
        ])
        .current_dir(env::temp_dir())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|_| "无法启动 Codex CLI")?;
    let result = (|| {
        let stdin = child.stdin.take().ok_or("无法连接 Codex App Server")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("无法读取 Codex App Server 输出")?;
        let (sender, receiver) = mpsc::sync_channel(8);
        thread::Builder::new()
            .name("quota-codex-rpc".into())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                let mut line = Vec::new();
                loop {
                    line.clear();
                    let size = (&mut reader)
                        .take(MAX_LINE + 1)
                        .read_until(b'\n', &mut line);
                    if !matches!(size, Ok(n) if n > 0 && n as u64 <= MAX_LINE) {
                        break;
                    }
                    if let Ok(message) = serde_json::from_slice::<Value>(&line)
                        && message.get("id").is_some()
                        && sender.send(message).is_err()
                    {
                        break;
                    }
                }
            })
            .map_err(|_| "无法启动 Codex 响应读取")?;
        let mut rpc = Rpc { stdin, receiver };
        rpc.send(json!({
            "id": 1, "method": "initialize",
            "params": {"clientInfo": {
                "name": "lumi", "title": "Lumi", "version": env!("CARGO_PKG_VERSION")
            }}
        }))?;
        rpc.result(1, Duration::from_secs(8), cancelled)?;
        rpc.send(json!({"method": "initialized"}))?;
        rpc.send(json!({"id": 2, "method": "account/rateLimits/read"}))?;
        let response = rpc.result(2, Duration::from_secs(8), cancelled)?;
        let items = decode(source, &response);
        if items.is_empty() {
            return Err("Codex 未返回额度，请运行 codex login 并登录 ChatGPT".into());
        }
        Ok(items)
    })();
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn executable(configured: Option<&str>) -> Option<PathBuf> {
    fn valid(path: &Path) -> bool {
        path.is_absolute()
            && path
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("codex.exe"))
            && path.is_file()
    }
    if let Some(path) = configured.filter(|path| !path.is_empty()) {
        let path = PathBuf::from(path);
        return valid(&path).then_some(path);
    }
    let architecture = if cfg!(target_arch = "aarch64") {
        ("arm64", "aarch64")
    } else {
        ("x64", "x86_64")
    };
    let npm = format!(
        "node_modules/@openai/codex/node_modules/@openai/codex-win32-{}/vendor/{}-pc-windows-msvc/codex/codex.exe",
        architecture.0, architecture.1
    );
    let local = env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let path = env::var_os("PATH").unwrap_or_default();
    local
        .into_iter()
        .map(|dir| dir.join("Microsoft/WinGet/Links/codex.exe"))
        .chain(env::split_paths(&path).flat_map(|dir| [dir.join("codex.exe"), dir.join(&npm)]))
        .find(|path| valid(path))
}

struct Rpc {
    stdin: ChildStdin,
    receiver: Receiver<Value>,
}

impl Rpc {
    fn send(&mut self, request: Value) -> Result<(), String> {
        writeln!(self.stdin, "{request}").map_err(|_| "无法写入 Codex App Server".into())
    }

    fn result(
        &self,
        id: u64,
        timeout: Duration,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Value, String> {
        let deadline = Instant::now() + timeout;
        loop {
            if cancelled() {
                return Err("已取消 Codex 额度查询".into());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("Codex App Server 额度查询超时".into());
            }
            match self
                .receiver
                .recv_timeout(remaining.min(Duration::from_millis(100)))
            {
                Ok(mut message)
                    if message["id"].as_u64() == Some(id) && message.get("method").is_none() =>
                {
                    return message
                        .as_object_mut()
                        .and_then(|body| body.remove("result"))
                        .ok_or_else(|| {
                            "Codex App Server 请求失败，请确认 CLI 版本和 ChatGPT 登录状态".into()
                        });
                }
                Ok(_) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err("Codex App Server 已退出，请检查 CLI 安装和登录状态".into());
                }
            }
        }
    }
}

fn decode(source: &QuotaSource, response: &Value) -> Vec<QuotaSnapshot> {
    let mut items = Vec::new();
    let mut append = |bucket: &Value, name: Option<&str>| {
        for slot in ["primary", "secondary"] {
            let row = &bucket[slot];
            let Some(used) = row["usedPercent"]
                .as_f64()
                .filter(|n| (0.0..=100.0).contains(n))
            else {
                continue;
            };
            let seconds = row["windowDurationMins"]
                .as_i64()
                .filter(|&mins| mins > 0)
                .and_then(|mins| mins.checked_mul(60));
            let period = cadence(seconds);
            let label = match name {
                Some(name) => format!("{name} · {period}"),
                None => period,
            };
            items.push(
                Window {
                    label,
                    seconds,
                    remaining: 100.0 - used,
                    reset: reset(&row["resetsAt"]),
                }
                .into_snapshot(source, [16, 163, 127]),
            );
        }
    };
    let buckets = response["rateLimitsByLimitId"].as_object();
    let default = &response["rateLimits"];
    let default_id = default["limitId"].as_str().unwrap_or("codex");
    let default_bucket = buckets
        .and_then(|buckets| buckets.get(default_id))
        .unwrap_or(default);
    append(default_bucket, None);
    if let Some(buckets) = buckets {
        for (id, bucket) in buckets
            .iter()
            .filter(|(id, _)| id.as_str() != default_id)
            .take(32)
        {
            let name = bucket["limitName"].as_str().unwrap_or(id);
            append(bucket, Some(name));
        }
    }
    let credits = &default_bucket["credits"];
    if credits["unlimited"].as_bool() != Some(true)
        && let Some(remaining) = number(&credits["balance"])
    {
        items.push(balance(
            source,
            "额外点数",
            remaining,
            "点",
            None,
            [16, 163, 127],
        ));
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "codex_cli".into(),
            account_label: "Codex".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn deduplicates_default_bucket_and_preserves_additional_windows() {
        let source = source();
        let default = json!({
            "limitId": "codex",
            "primary": {"usedPercent": 25, "windowDurationMins": 300, "resetsAt": 1893456000},
            "secondary": null
        });
        let result = decode(
            &source,
            &json!({
                "rateLimits": default.clone(),
                "rateLimitsByLimitId": {
                    "codex": default,
                    "other": {"limitName": "Extra", "secondary": {"usedPercent": 100, "windowDurationMins": 10080}}
                }
            }),
        );
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].used, 25.0);
        assert_eq!(result[0].window_seconds, Some(18_000));
        assert!(result[0].reset_at.is_some());
        assert_eq!(result[1].account_label, "Codex · Extra · 本周");
        assert_eq!(result[1].used, 100.0);
    }

    #[test]
    fn reports_only_a_measured_credits_balance() {
        let source = source();
        let result = decode(
            &source,
            &json!({"rateLimits": {"credits": {"balance": "4.25"}}}),
        );
        assert_eq!(result.len(), 1);
        assert_eq!((result[0].used, result[0].unit.as_str()), (4.25, "点"));
        assert!(
            decode(
                &source,
                &json!({"rateLimits": {"credits": {"unlimited": true, "balance": "0"}}})
            )
            .is_empty()
        );
    }

    #[test]
    fn missing_and_invalid_windows_do_not_look_unused() {
        let source = source();
        assert!(decode(&source, &json!({
            "rateLimits": {"primary": {"usedPercent": 101}, "secondary": {"resetsAt": 1893456000}}
        })).is_empty());
    }
}
