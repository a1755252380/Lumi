use std::io;
use std::path::PathBuf;
use std::process::Command;
use serde::{Deserialize, Serialize};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum FirewallOp {
    Block {
        group: String,
        rule_name: String,
        program: String,
        include_inbound: bool,
    },
    TempAllow {
        group: String,
        rule_name: String,
    },
    Relock {
        group: String,
        rule_name: String,
    },
    Remove {
        group: String,
        rule_name: String,
    },
    BatchRelock {
        group: String,
        rule_names: Vec<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct HelperResult {
    pub ok: bool,
    pub message: String,
}

/// 当进程以 `--fw-helper <req.json> <res.json>` 启动时，以管理员权限执行防火墙规则变更并退出
pub fn maybe_run_elevated_helper() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|s| s.as_str()) != Some("--fw-helper") {
        return None;
    }

    let req_path = args.get(2).cloned().unwrap_or_default();
    let res_path = args.get(3).cloned().unwrap_or_default();

    let result = match std::fs::read_to_string(&req_path)
        .map_err(|e| format!("读取请求文件失败: {e}"))
        .and_then(|s| serde_json::from_str::<FirewallOp>(&s).map_err(|e| format!("解析请求失败: {e}")))
        .and_then(execute_firewall_op)
    {
        Ok(msg) => HelperResult { ok: true, message: msg },
        Err(err) => HelperResult { ok: false, message: err },
    };

    if !res_path.is_empty() {
        if let Ok(json) = serde_json::to_string(&result) {
            let _ = std::fs::write(&res_path, json);
        }
    }

    Some(if result.ok { 0 } else { 1 })
}

/// 普通权限主进程调用：将操作序列化到临时文件，并通过 UAC 按需提权拉起自身 helper 子命令
pub fn run_elevated(op: &FirewallOp) -> Result<String, String> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let temp_dir = std::env::temp_dir();
    let req_path = temp_dir.join(format!("lumi-netguard-req-{stamp}.json"));
    let res_path = temp_dir.join(format!("lumi-netguard-res-{stamp}.json"));

    let payload = serde_json::to_string(op).map_err(|e| format!("序列化失败: {e}"))?;
    std::fs::write(&req_path, payload).map_err(|e| format!("写入临时请求失败: {e}"))?;

    let spawn_res = spawn_uac_helper(&req_path, &res_path);
    let _ = std::fs::remove_file(&req_path);

    if let Err(err) = spawn_res {
        let _ = std::fs::remove_file(&res_path);
        return Err(err);
    }

    let raw = std::fs::read_to_string(&res_path)
        .map_err(|_| "未收到防火墙提权助手返回结果".to_string());
    let _ = std::fs::remove_file(&res_path);

    let res: HelperResult = serde_json::from_str(&raw?)
        .map_err(|e| format!("解析提权结果失败: {e}"))?;

    if res.ok {
        Ok(res.message)
    } else {
        Err(res.message)
    }
}

#[cfg(windows)]
fn spawn_uac_helper(req_path: &PathBuf, res_path: &PathBuf) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{INFINITE, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let exe = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {e}"))?;
    let params = format!(
        "--fw-helper \"{}\" \"{}\"",
        req_path.display(),
        res_path.display()
    );

    let to_wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(Some(0)).collect() };
    let verb_w = to_wide(OsStr::new("runas"));
    let file_w = to_wide(exe.as_os_str());
    let params_w = to_wide(OsStr::new(&params));

    let mut info: SHELLEXECUTEINFOW = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
    info.fMask = SEE_MASK_NOCLOSEPROCESS;
    info.lpVerb = verb_w.as_ptr();
    info.lpFile = file_w.as_ptr();
    info.lpParameters = params_w.as_ptr();
    info.nShow = SW_HIDE;

    let ok = unsafe { ShellExecuteExW(&mut info) };
    if ok == 0 {
        let err = io::Error::last_os_error();
        return Err(format!("UAC 提权已取消或失败: {err}"));
    }

    if !info.hProcess.is_null() {
        unsafe {
            WaitForSingleObject(info.hProcess, INFINITE);
            CloseHandle(info.hProcess);
        }
    }
    Ok(())
}

#[cfg(not(windows))]
fn spawn_uac_helper(_req_path: &PathBuf, _res_path: &PathBuf) -> Result<(), String> {
    Err("Windows 防火墙控制仅支持在 Windows 平台运行".to_string())
}

fn ps_escape(s: &str) -> String {
    s.replace('\'', "''")
}

fn execute_firewall_op(op: FirewallOp) -> Result<String, String> {
    let script = match op {
        FirewallOp::Block {
            group,
            rule_name,
            program,
            include_inbound,
        } => {
            let g = ps_escape(&group);
            let n = ps_escape(&rule_name);
            let p = ps_escape(&program);
            let inbound_cmd = if include_inbound {
                format!(
                    "New-NetFirewallRule -DisplayName '{n} (In)' -Group '{g}' -Direction Inbound -Action Block -Program '{p}' -Profile Any -Enabled True | Out-Null;"
                )
            } else {
                String::new()
            };
            format!(
                "Get-NetFirewallRule -Group '{g}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq '{n}' -or $_.DisplayName -eq '{n} (In)' }} | Remove-NetFirewallRule -ErrorAction SilentlyContinue; \
                 New-NetFirewallRule -DisplayName '{n}' -Group '{g}' -Direction Outbound -Action Block -Program '{p}' -Profile Any -Enabled True | Out-Null; \
                 {inbound_cmd}"
            )
        }
        FirewallOp::TempAllow { group, rule_name } => {
            let g = ps_escape(&group);
            let n = ps_escape(&rule_name);
            format!(
                "Get-NetFirewallRule -Group '{g}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq '{n}' -or $_.DisplayName -eq '{n} (In)' }} | Disable-NetFirewallRule -ErrorAction Stop | Out-Null;"
            )
        }
        FirewallOp::Relock { group, rule_name } => {
            let g = ps_escape(&group);
            let n = ps_escape(&rule_name);
            format!(
                "Get-NetFirewallRule -Group '{g}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq '{n}' -or $_.DisplayName -eq '{n} (In)' }} | Enable-NetFirewallRule -ErrorAction Stop | Out-Null;"
            )
        }
        FirewallOp::Remove { group, rule_name } => {
            let g = ps_escape(&group);
            let n = ps_escape(&rule_name);
            format!(
                "Get-NetFirewallRule -Group '{g}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq '{n}' -or $_.DisplayName -eq '{n} (In)' }} | Remove-NetFirewallRule -ErrorAction SilentlyContinue;"
            )
        }
        FirewallOp::BatchRelock { group, rule_names } => {
            let g = ps_escape(&group);
            let mut lines = Vec::new();
            for rn in rule_names {
                let n = ps_escape(&rn);
                lines.push(format!(
                    "Get-NetFirewallRule -Group '{g}' -ErrorAction SilentlyContinue | Where-Object {{ $_.DisplayName -eq '{n}' -or $_.DisplayName -eq '{n} (In)' }} | Enable-NetFirewallRule -ErrorAction SilentlyContinue | Out-Null;"
                ));
            }
            lines.join(" ")
        }
    };

    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-Command",
        &script,
    ]);
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let output = cmd
        .output()
        .map_err(|e| format!("调用 PowerShell 失败: {e}"))?;

    if output.status.success() {
        Ok("防火墙规则已更新".to_string())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "防火墙规则更新失败（请确认已授予管理员权限）".to_string()
        } else {
            stderr
        })
    }
}
