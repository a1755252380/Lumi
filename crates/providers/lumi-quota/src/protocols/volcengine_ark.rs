use std::{
    env,
    io::Read,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use lumi_core::{config::QuotaSource, event::QuotaSnapshot};
use serde_json::Value;

use super::{Window, reset};
use crate::provider::number;

const NO_WINDOW: u32 = 0x0800_0000;
const MAX_OUTPUT: u64 = 256 * 1024;
const TIMEOUT: Duration = Duration::from_secs(15);
const ACCENT: [u8; 3] = [22, 100, 255];

fn find_cli(configured: Option<&str>) -> Option<PathBuf> {
    if let Some(raw) = configured.map(str::trim).filter(|s| !s.is_empty()) {
        let p = PathBuf::from(raw);
        let valid_name = p
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| {
                n.eq_ignore_ascii_case("arkcli.exe") || n.eq_ignore_ascii_case("arkcli.cmd")
            });
        return (p.is_absolute() && valid_name && p.is_file()).then_some(p);
    }
    let path = env::var_os("PATH").unwrap_or_default();
    env::split_paths(&path)
        .flat_map(|dir| [dir.join("arkcli.exe"), dir.join("arkcli.cmd")])
        .find(|p| p.is_absolute() && p.is_file())
}

fn is_auth_error(message: &str) -> bool {
    let lower = message.to_ascii_lowercase();
    [
        "not logged in",
        "not authenticated",
        "authentication required",
        "login required",
        "please login",
        "please log in",
        "arkcli auth login",
        "credentialinvalid",
        "requires volcengine ark sso sts",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

fn run_arkcli(binary: &Path, cancelled: &dyn Fn() -> bool) -> Result<String, String> {
    let is_cmd = binary
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd"));
    let mut cmd = if is_cmd {
        let mut c = Command::new("cmd.exe");
        c.arg("/C").arg(binary);
        c
    } else {
        Command::new(binary)
    };
    cmd.args(["usage", "plan", "--format", "json"])
        .env("ARKCLI_NO_UPDATE_NOTIFIER", "1")
        .current_dir(env::temp_dir())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(NO_WINDOW);
    lumi_core::proxy::configure_command(&mut cmd);

    let mut child = cmd
        .spawn()
        .map_err(|_| "无法启动 arkcli，请确认已正确安装".to_owned())?;
    let mut stdout = child.stdout.take().ok_or("无法读取 arkcli 输出")?;
    let mut stderr = child.stderr.take().ok_or("无法读取 arkcli 错误输出")?;
    let (tx_out, rx_out) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT + 1).read_to_end(&mut buf);
        let _ = tx_out.send(buf);
    });
    let (tx_err, rx_err) = mpsc::channel();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut stderr).take(MAX_OUTPUT + 1).read_to_end(&mut buf);
        let _ = tx_err.send(buf);
    });

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            return Err("已取消火山方舟额度查询".into());
        }
        if let Ok(Some(status)) = child.try_wait() {
            break status;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err("火山方舟 arkcli 额度查询超时".into());
        }
        thread::sleep(Duration::from_millis(50));
    };

    let out_bytes = rx_out.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let err_bytes = rx_err.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    if out_bytes.len() as u64 > MAX_OUTPUT {
        return Err("arkcli 返回数据过大".into());
    }
    if !status.success() {
        let err_text = String::from_utf8_lossy(&err_bytes);
        if is_auth_error(&err_text) {
            return Err("arkcli 未登录，请先运行 arkcli auth login".into());
        }
        return Err("arkcli 读取火山方舟套餐额度失败".into());
    }
    String::from_utf8(out_bytes).map_err(|_| "arkcli 输出编码无效".into())
}

fn period_info(raw: &str) -> (String, Option<i64>) {
    match raw.trim().to_ascii_lowercase().as_str() {
        "5h" | "five_hour" | "session" | "5-hour" => ("5 小时".into(), Some(18_000)),
        "weekly" | "week" => ("本周".into(), Some(604_800)),
        "monthly" | "month" => ("本月".into(), Some(2_592_000)),
        other => (other.to_owned(), None),
    }
}

fn decode(source: &QuotaSource, value: &Value) -> Result<Vec<QuotaSnapshot>, String> {
    if value
        .pointer("/viewer/authMethod")
        .and_then(Value::as_str)
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("none"))
    {
        return Err("arkcli 未登录，请先运行 arkcli auth login".into());
    }
    let items_arr = value["items"]
        .as_array()
        .ok_or("arkcli 返回缺少 items 字段")?;
    let mut out = Vec::new();
    for item in items_arr {
        let prefix = match item["product"]
            .as_str()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "coding-plan" => "",
            "agent-plan" => "Agent",
            "coding-plan-team" => "团队 Coding",
            "agent-plan-team" => "团队 Agent",
            _ => continue,
        };
        if item["subscribed"].as_bool() == Some(false) {
            continue;
        }
        let Some(periods) = item["periods"].as_array().filter(|p| !p.is_empty()) else {
            continue;
        };
        for period in periods {
            let Some(percent) = number(&period["percent"]) else {
                continue;
            };
            let (name, seconds) = period_info(period["label"].as_str().unwrap_or("额度"));
            let label = if prefix.is_empty() {
                name
            } else {
                format!("{prefix} · {name}")
            };
            let reset_ts = period
                .get("resetAt")
                .map(|r| {
                    if let Some(d) = r.get("date") {
                        reset(d)
                    } else {
                        reset(r)
                    }
                })
                .flatten();
            out.push(
                Window {
                    label,
                    seconds,
                    remaining: (100.0 - percent).clamp(0.0, 100.0),
                    reset: reset_ts,
                }
                .into_snapshot(source, ACCENT),
            );
        }
    }
    if out.is_empty() {
        return Err("arkcli 未返回有效的 Coding 或 Agent 套餐额度".into());
    }
    Ok(out)
}

pub(crate) fn query(
    source: &QuotaSource,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<QuotaSnapshot>, String> {
    let binary = find_cli(source.endpoint.as_deref())
        .ok_or("未找到 arkcli，请安装后运行 arkcli auth login，或填写 arkcli.exe 绝对路径")?;
    let out = run_arkcli(&binary, cancelled)?;
    let value: Value = serde_json::from_str(&out).map_err(|_| "arkcli 返回的 JSON 无效")?;
    decode(source, &value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn source() -> QuotaSource {
        QuotaSource {
            provider: "volcengine_ark".into(),
            account_label: "火山方舟".into(),
            endpoint: None,
            credential: None,
            accent_rgb: None,
        }
    }

    #[test]
    fn decodes_coding_agent_and_team_plans_and_skips_unsubscribed() {
        let payload = json!({
            "viewer": {"authMethod": "sso"},
            "items": [
                {
                    "product": "coding-plan",
                    "subscribed": true,
                    "periods": [
                        {"label": "5h", "percent": 20.0, "resetAt": "2027-02-01T00:00:00Z"},
                        {"label": "weekly", "percent": 50.0}
                    ]
                },
                {
                    "product": "agent-plan",
                    "subscribed": true,
                    "periods": [{"label": "monthly", "percent": 10.0}]
                },
                {
                    "product": "coding-plan-team",
                    "subscribed": false,
                    "periods": [{"label": "5h", "percent": 99.0}]
                }
            ]
        });
        let items = decode(&source(), &payload).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].used, 20.0);
        assert_eq!(items[0].window_seconds, Some(18_000));
        assert!(items[2].account_label.contains("Agent"));
    }

    #[test]
    fn detects_unauthenticated_viewer_and_stderr() {
        assert!(
            decode(&source(), &json!({"viewer": {"authMethod": "none"}, "items": []}))
                .unwrap_err()
                .contains("未登录")
        );
        assert!(is_auth_error("Error: CredentialInvalid please run arkcli auth login"));
        assert!(!is_auth_error("network timeout"));
    }
}
