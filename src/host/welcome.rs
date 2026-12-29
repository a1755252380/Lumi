use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
};
use windows::Win32::{
    Foundation::{LPARAM, WPARAM},
    UI::WindowsAndMessaging::PostThreadMessageW,
};

// 只在初始化配置之前判断新安装。既有配置（包括损坏的配置）不能推断为新用户。
fn pending(config: &Path) -> std::io::Result<Option<PathBuf>> {
    let path = config.with_extension("welcome-pending");
    if path.try_exists()? {
        return Ok((fs::read(&path)? == b"Lumi onboarding v1").then_some(path));
    }
    if config.try_exists()? {
        return Ok(None);
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    use std::io::Write;
    fs::File::create_new(&path)?.write_all(b"Lumi onboarding v1")?;
    Ok(Some(path))
}

pub(crate) fn prepare(config: &Path) -> Option<PathBuf> {
    pending(config).unwrap_or_else(|err| {
        eprintln!("初始化微光引导失败: {err}");
        None
    })
}

// 仅接受引导子进程明确返回的完成或跳过状态。宿主退出时 Job 会终止窗口，保留重试标记。
pub(crate) fn launch(path: PathBuf, thread: u32) -> Option<mpsc::Receiver<()>> {
    let mut child = super::panels::spawn_panel("--welcome")
        .map_err(|err| eprintln!("启动引导失败: {err}"))
        .ok()?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        if !matches!(code, Some(10 | 11)) {
            return;
        }
        if let Err(err) = fs::remove_file(path) {
            eprintln!("无法记录引导完成状态: {err}");
        }
        if code == Some(10) && tx.send(()).is_ok() {
            let _ =
                unsafe { PostThreadMessageW(thread, super::SERVICE_EVENTS, WPARAM(0), LPARAM(0)) };
        }
    });
    Some(rx)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn welcome_new_upgrade_retry_finish() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-welcome-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let config = dir.join("config.toml");
        let flag = pending(&config).unwrap().unwrap();
        fs::write(&config, b"existing").unwrap();
        assert_eq!(pending(&config).unwrap().as_ref(), Some(&flag));
        fs::remove_file(flag).unwrap();
        assert!(pending(&config).unwrap().is_none());
        fs::remove_file(config).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
