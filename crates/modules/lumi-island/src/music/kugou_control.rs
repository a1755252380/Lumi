//! 酷狗本机跳转协议：`kugou://workbuddy` 握手获取本地 HTTP 端点并发送 seek。
use std::{
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use base64::Engine;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn player() -> Option<(u32, PathBuf)> {
    use windows::{
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
                QueryFullProcessImageNameW,
            },
            UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
        },
        core::w,
    };
    unsafe {
        let window = FindWindowW(w!("kugou_ui"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut name = [0u16; 32768];
        let mut length = name.len() as u32;
        let result = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(name.as_mut_ptr()),
            &mut length,
        );
        let _ = CloseHandle(process);
        result.ok()?;
        let path = PathBuf::from(String::from_utf16_lossy(&name[..length as usize]));
        path.file_name()?
            .to_str()?
            .eq_ignore_ascii_case("KuGou.exe")
            .then_some((pid, path))
    }
}

fn endpoint(value: &serde_json::Value, pid: u32) -> Option<(String, String)> {
    if value["pid"].as_str()?.parse::<u32>().ok()? != pid {
        return None;
    }
    let port = value["port"].as_u64().filter(|p| (1..=65535).contains(p))?;
    let host = value["host"].as_str().unwrap_or("127.0.0.1");
    if host != "127.0.0.1" {
        return None;
    }
    let token = value["token"].as_str().filter(|t| !t.is_empty())?;
    Some((format!("http://{host}:{port}"), token.to_owned()))
}

fn read_endpoint(path: &Path, pid: u32) -> Option<(String, String)> {
    let value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
    endpoint(&value, pid)
}

fn send_seek(base: &str, token: &str, seconds: f64) -> Option<()> {
    let body = serde_json::json!({"action": "seek", "position_ms": (seconds * 1000.0).round() as u64});
    let result = super::http::post_json(
        &format!("{base}/v1/player/seek"),
        &[("X-Kugou-Token", token)],
        &body.to_string(),
        Duration::from_secs(1),
        64 * 1024,
    )
    .ok()?;
    (result["code"].as_i64() == Some(0) && result["data"]["accepted"].as_bool() == Some(true))
        .then_some(())
}

pub fn seek(seconds: f64) -> bool {
    if !seconds.is_finite() || !(0.0..86400.0).contains(&seconds) {
        return false;
    }
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(_guard) = LOCK.lock() else {
        return false;
    };
    let Some((pid, executable)) = player() else {
        return false;
    };
    let path = lumi_core::config::AppConfig::data_dir().join("kugou-control.json");
    if let Some((base, token)) = read_endpoint(&path, pid) {
        if send_seek(&base, &token, seconds).is_some() {
            return true;
        }
    }
    if std::fs::create_dir_all(path.parent().unwrap()).is_err() {
        return false;
    }
    let payload = serde_json::json!({"out": path}).to_string();
    let uri = format!(
        "kugou://workbuddy?p={}",
        base64::engine::general_purpose::STANDARD.encode(payload)
    );
    let spawned = std::process::Command::new(executable)
        .arg(uri)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok();
    if !spawned {
        return false;
    }
    let started = std::time::Instant::now();
    while started.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(100));
        if let Some((base, token)) = read_endpoint(&path, pid) {
            if send_seek(&base, &token, seconds).is_some() {
                return true;
            }
        }
    }
    false
}
