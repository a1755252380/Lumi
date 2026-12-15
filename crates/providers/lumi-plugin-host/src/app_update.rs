//! 主程序在线更新服务：通过 GitHub Releases 重定向检测最新版本、读取 RELEASE_NOTES.md、校验 SHA-256、带进度下载并执行静默自动更新与重启。

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use semver::Version;
use sha2::{Digest, Sha256};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::w,
};

use crate::store::{format_reqwest_error, system_http_proxy};

pub const APP_REPO_BASE: &str = "https://github.com/a1755252380/Lumi";
pub const APP_RELEASES_PAGE: &str = "https://github.com/a1755252380/Lumi/releases/latest";
const APP_RAW_BASE: &str = "https://raw.githubusercontent.com/a1755252380/Lumi";

const CHECK_CONNECT_TIMEOUT: Duration = Duration::from_secs(12);
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);
const MAX_INSTALLER_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SHA256_BYTES: usize = 4 * 1024;
const MAX_NOTES_BYTES: usize = 64 * 1024;

const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// 跨进程应用更新传输/安装互斥锁：保证同一时刻只有一个窗口在下载或安装更新。
pub struct UpdateTransferGuard(HANDLE);

impl UpdateTransferGuard {
    /// 尝试立即获取全局更新锁；若已有其他进程/窗口正在更新，返回 `Ok(None)`。
    pub fn try_acquire() -> io::Result<Option<Self>> {
        let handle = unsafe { CreateMutexW(None, false, w!("Local\\Lumi.AppUpdate.Transfer")) }
            .map_err(|e| io::Error::other(format!("创建更新互斥锁失败：{e}")))?;
        let wait = unsafe { WaitForSingleObject(handle, 0) };
        if wait == WAIT_OBJECT_0 || wait == WAIT_ABANDONED {
            Ok(Some(Self(handle)))
        } else {
            let _ = unsafe { CloseHandle(handle) };
            Ok(None)
        }
    }
}

impl Drop for UpdateTransferGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// 触发更新后的安装执行模式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallMode {
    /// 已启动无界面静默安装程序，完成后将自动重启 Lumi。
    SilentAutoRestart,
    /// 当前安装目录不可直接写入（例如受保护的 Program Files），已回退为标准安装向导。
    InteractiveFallback,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppReleaseInfo {
    pub tag: String,
    pub version: String,
    pub notes: String,
    pub html_url: String,
    pub installer_name: String,
    pub installer_url: String,
    pub installer_size: u64,
    pub sha256_url: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate { current: String, latest: String },
    Available(AppReleaseInfo),
}

fn build_client(
    timeout: Duration,
    user_agent: &str,
    follow_redirects: bool,
) -> io::Result<reqwest::blocking::Client> {
    let mut builder = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(CHECK_CONNECT_TIMEOUT)
        .timeout(timeout)
        .user_agent(user_agent);
    if !follow_redirects {
        builder = builder.redirect(reqwest::redirect::Policy::none());
    }
    if let Some(proxy_url) = system_http_proxy()
        && let Ok(proxy) = reqwest::Proxy::all(&proxy_url)
    {
        builder = builder.proxy(proxy);
    }
    builder
        .build()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))
}

fn normalize_version(raw: &str) -> &str {
    raw.trim().trim_start_matches(['v', 'V'])
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    let r = normalize_version(remote);
    let c = normalize_version(current);
    match (Version::parse(r), Version::parse(c)) {
        (Ok(rv), Ok(cv)) => rv > cv,
        _ => {
            let parse_parts = |s: &str| -> Vec<u64> {
                s.split('.')
                    .map(|p| p.split('-').next().unwrap_or("0").parse().unwrap_or(0))
                    .collect()
            };
            parse_parts(r) > parse_parts(c)
        }
    }
}

/// 从 `.../releases/tag/<tag>` 重定向地址或最终 URL 中提取版本标签。
fn extract_tag_from_release_url(url: &str) -> Option<String> {
    let (_, after) = url.split_once("/releases/tag/")?;
    let tag = after.split(['?', '#']).next()?.trim().trim_end_matches('/');
    if tag.is_empty() || tag.contains('/') {
        return None;
    }
    Some(tag.to_owned())
}

fn build_release_info(tag: String, notes: String) -> AppReleaseInfo {
    let version = normalize_version(&tag).to_owned();
    let installer_name = format!("Lumi-Setup-{version}.exe");
    let installer_url = format!("{APP_REPO_BASE}/releases/download/{tag}/{installer_name}");
    let sha256_url = Some(format!("{installer_url}.sha256"));
    let html_url = format!("{APP_REPO_BASE}/releases/tag/{tag}");
    AppReleaseInfo {
        tag,
        version,
        notes,
        html_url,
        installer_name,
        installer_url,
        installer_size: 0,
        sha256_url,
    }
}

fn fetch_release_notes(tag: &str, user_agent: &str) -> String {
    let url = format!("{APP_RAW_BASE}/{tag}/RELEASE_NOTES.md");
    let Ok(client) = build_client(Duration::from_secs(10), user_agent, true) else {
        return String::new();
    };
    let Ok(resp) = client.get(&url).send() else {
        return String::new();
    };
    if !resp.status().is_success() {
        return String::new();
    }
    let mut bytes = Vec::new();
    if resp
        .take(MAX_NOTES_BYTES as u64)
        .read_to_end(&mut bytes)
        .is_err()
    {
        return String::new();
    }
    String::from_utf8_lossy(&bytes).trim().to_owned()
}

/// 通过 `releases/latest` 的 302 重定向获取最新正式版 Tag（不调用 GitHub API，无 60 次/小时限流）。
pub fn check_latest(current_version: &str) -> io::Result<UpdateCheckResult> {
    let ua = format!("Lumi-Updater/{}", normalize_version(current_version));
    let client = build_client(CHECK_TIMEOUT, &ua, false)?;
    let response = client
        .get(APP_RELEASES_PAGE)
        .send()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;

    let status = response.status();
    let location = response
        .headers()
        .get(reqwest::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let final_url = response.url().as_str().to_owned();

    let tag = location
        .as_deref()
        .and_then(extract_tag_from_release_url)
        .or_else(|| extract_tag_from_release_url(&final_url))
        .ok_or_else(|| {
            if !status.is_redirection() && !status.is_success() {
                io::Error::other(format!("版本检测返回异常状态：HTTP {}", status.as_u16()))
            } else {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "未能从最新版本地址解析出版本号（仓库可能尚未发布正式版）",
                )
            }
        })?;

    let latest_version = normalize_version(&tag).to_owned();
    let current_norm = normalize_version(current_version).to_owned();
    if !is_newer_version(&latest_version, &current_norm) {
        return Ok(UpdateCheckResult::UpToDate {
            current: current_norm,
            latest: latest_version,
        });
    }

    let notes = fetch_release_notes(&tag, &ua);
    Ok(UpdateCheckResult::Available(build_release_info(tag, notes)))
}

fn parse_sha256_text(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?.trim();
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

fn fetch_expected_sha256(url: &str, user_agent: &str) -> io::Result<String> {
    let client = build_client(CHECK_TIMEOUT, user_agent, true)?;
    let response = client
        .get(url)
        .send()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?
        .error_for_status()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;
    let mut bytes = Vec::new();
    response
        .take(MAX_SHA256_BYTES as u64)
        .read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    parse_sha256_text(&text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "校验文件格式无效"))
}

fn file_sha256(path: &Path) -> io::Result<(u64, String)> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut size: u64 = 0;
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > MAX_INSTALLER_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "本地缓存安装包体积超出安全限制",
            ));
        }
        hasher.update(&buf[..n]);
    }
    Ok((size, format!("{:x}", hasher.finalize())))
}

/// 下载最新安装包到本地临时目录，带实时字节进度回调并校验 SHA-256。
/// 若本地已存在同版本且 SHA-256 校验通过的安装包，直接复用，避免重复下载。
pub fn download_installer(
    info: &AppReleaseInfo,
    current_version: &str,
    mut on_progress: impl FnMut(u64, u64),
) -> io::Result<PathBuf> {
    if info.installer_url.trim().is_empty() || info.installer_name.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "该版本未附带 Windows 安装包，请前往发布页手动下载",
        ));
    }

    let safe_name = Path::new(&info.installer_name)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty() && s.to_ascii_lowercase().ends_with(".exe"))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "安装包文件名无效"))?;

    let dir = std::env::temp_dir().join("Lumi-Update");
    fs::create_dir_all(&dir)?;
    let part_path = dir.join(format!("{safe_name}.part"));
    let final_path = dir.join(safe_name);

    let ua = format!("Lumi-Updater/{}", normalize_version(current_version));
    let expected_sha = match &info.sha256_url {
        Some(url) if !url.trim().is_empty() => Some(fetch_expected_sha256(url, &ua)?),
        _ => None,
    };

    // 复用已下载且 SHA-256 校验通过的本地安装包，防止重复下载。
    if final_path.is_file()
        && let Some(expected) = expected_sha.as_deref()
        && let Ok((cached_size, cached_sha)) = file_sha256(&final_path)
        && cached_sha.eq_ignore_ascii_case(expected)
    {
        on_progress(cached_size, cached_size);
        return Ok(final_path);
    }

    let client = build_client(DOWNLOAD_TIMEOUT, &ua, true)?;
    let mut response = client
        .get(&info.installer_url)
        .send()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?
        .error_for_status()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;

    let total = response
        .content_length()
        .filter(|&len| len > 0)
        .unwrap_or(info.installer_size);
    on_progress(0, total);

    let mut file = File::create(&part_path)?;
    let mut hasher = Sha256::new();
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let mut last_report = Instant::now();

    let copy_result = (|| -> io::Result<()> {
        loop {
            let n = response.read(&mut buf)?;
            if n == 0 {
                break;
            }
            downloaded += n as u64;
            if downloaded > MAX_INSTALLER_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "安装包体积超出安全限制",
                ));
            }
            file.write_all(&buf[..n])?;
            hasher.update(&buf[..n]);
            if last_report.elapsed() >= Duration::from_millis(80) {
                on_progress(downloaded, total);
                last_report = Instant::now();
            }
        }
        file.sync_all()?;
        Ok(())
    })();

    drop(file);
    if let Err(err) = copy_result {
        let _ = fs::remove_file(&part_path);
        return Err(err);
    }
    on_progress(downloaded, total.max(downloaded));

    if let Some(expected) = expected_sha {
        let actual = format!("{:x}", hasher.finalize());
        if !actual.eq_ignore_ascii_case(&expected) {
            let _ = fs::remove_file(&part_path);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("安装包 SHA-256 校验失败（期望 {expected}，实际 {actual}）"),
            ));
        }
    }

    if final_path.exists() {
        let _ = fs::remove_file(&final_path);
    }
    fs::rename(&part_path, &final_path)?;
    Ok(final_path)
}

/// 启动下载好的 Inno Setup 安装程序进行交互式覆盖升级（用于不可直接静默覆盖的目录回退）。
pub fn launch_installer(installer_path: &Path) -> io::Result<()> {
    let mut cmd = Command::new(installer_path);
    cmd.creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    match cmd.spawn() {
        Ok(_) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::PermissionDenied => {
            Command::new(installer_path).spawn().map(|_| ())
        }
        Err(err) => Err(err),
    }
}

fn is_dir_writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".lumi_update_probe_{}.tmp", std::process::id()));
    match File::create(&probe) {
        Ok(_) => {
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn silent_command(installer: &Path, dir: &Path) -> Command {
    let mut cmd = Command::new(installer);
    let mut dest = std::ffi::OsString::from("/DIR=");
    dest.push(dir);
    cmd.args([
        "/VERYSILENT",
        "/SUPPRESSMSGBOXES",
        "/NORESTART",
        "/SP-",
        "/CLOSEAPPLICATIONS",
        "/FORCECLOSEAPPLICATIONS",
        "/LUMIRESTART=1",
    ])
    .arg(dest)
    .creation_flags(CREATE_BREAKAWAY_FROM_JOB);
    cmd
}

fn start_update(installer: &Path) -> io::Result<Option<std::process::Child>> {
    let exe = std::env::current_exe()?;
    if let Some(dir) = exe.parent().filter(|dir| is_dir_writable(dir)) {
        // 安装器会关闭宿主，必须脱离宿主 Job，否则文件覆盖会中断。
        return silent_command(installer, dir).spawn().map(Some);
    }
    launch_installer(installer)?;
    Ok(None)
}

/// 立即返回启动模式，静默安装成功后由安装器重启 Lumi。
pub fn install_and_restart(installer_path: &Path) -> io::Result<InstallMode> {
    Ok(match start_update(installer_path)? {
        Some(_) => InstallMode::SilentAutoRestart,
        None => InstallMode::InteractiveFallback,
    })
}

/// 仅在下载线程调用。正常安装会先关闭旧进程，旧进程若仍能看到安装器退出就应恢复重试。
pub fn monitor_update(installer: &Path, on_slow: impl FnOnce()) -> io::Result<()> {
    let Some(child) = start_update(installer)? else {
        return Ok(());
    };
    watch_installer(child, Duration::from_secs(30), on_slow)
}

fn watch_installer(
    mut child: std::process::Child,
    timeout: Duration,
    on_slow: impl FnOnce(),
) -> io::Result<()> {
    let deadline = Instant::now() + timeout;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if Instant::now() >= deadline {
            // 仍在安装时保留互斥锁，避免重复覆盖正在使用的安装包。
            on_slow();
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    Err(io::Error::other(format!(
        "安装器已退出（{status}），请重试"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "需要启用本机 Windows HTTP 代理并可访问 GitHub"]
    fn update_client_uses_local_system_proxy() {
        let endpoint = lumi_core::proxy::system_http_proxy().expect("未启用代理");
        let ip: std::net::IpAddr = endpoint.host.parse().unwrap();
        assert!(ip.is_loopback());
        let client = build_client(Duration::from_secs(12), "Lumi-ProxyTest", false).unwrap();
        let response = client.head(APP_RELEASES_PAGE).send().unwrap();
        assert_eq!(response.remote_addr(), Some((ip, endpoint.port).into()));
        assert!(response.status().is_success() || response.status().is_redirection());
    }

    #[test]
    fn version_comparison_handles_v_prefix() {
        assert!(is_newer_version("v1.5.1", "1.5.0"));
        assert!(is_newer_version("2.0.0", "v1.9.9"));
        assert!(!is_newer_version("v1.5.0", "1.5.0"));
        assert!(!is_newer_version("v1.4.4", "1.5.0"));
    }

    #[test]
    fn parses_sha256_checksum_file() {
        let hash = "9fd66a812a0a0bcfdb5fb1736587c15036d70fcf0fd723f0f76329461d9a70f9";
        assert_eq!(
            parse_sha256_text(&format!("{hash}  Lumi-Setup-1.5.1.exe\n")).as_deref(),
            Some(hash)
        );
        assert_eq!(parse_sha256_text("invalid"), None);
    }

    #[test]
    fn extracts_tag_from_github_redirect_url() {
        assert_eq!(
            extract_tag_from_release_url("https://github.com/a1755252380/Lumi/releases/tag/v1.5.0")
                .as_deref(),
            Some("v1.5.0")
        );
        assert_eq!(
            extract_tag_from_release_url("/a1755252380/Lumi/releases/tag/v1.5.1?ref=latest")
                .as_deref(),
            Some("v1.5.1")
        );
        assert_eq!(
            extract_tag_from_release_url("https://github.com/a1755252380/Lumi/releases"),
            None
        );
    }

    #[test]
    fn builds_deterministic_installer_and_sha256_urls() {
        let info = build_release_info("v1.5.1".into(), "### 新增功能".into());
        assert_eq!(info.version, "1.5.1");
        assert_eq!(info.installer_name, "Lumi-Setup-1.5.1.exe");
        assert_eq!(
            info.installer_url,
            "https://github.com/a1755252380/Lumi/releases/download/v1.5.1/Lumi-Setup-1.5.1.exe"
        );
        assert_eq!(
            info.sha256_url.as_deref(),
            Some(
                "https://github.com/a1755252380/Lumi/releases/download/v1.5.1/Lumi-Setup-1.5.1.exe.sha256"
            )
        );
    }

    #[test]
    fn silent_update_passes_directory_as_one_argument() {
        let cmd = silent_command(Path::new("setup.exe"), Path::new(r"C:\张三\O'Neil $ Lumi"));
        let args: Vec<_> = cmd.get_args().collect();
        assert!(args.iter().any(|arg| *arg == "/VERYSILENT"));
        assert!(args.iter().any(|arg| *arg == "/LUMIRESTART=1"));
        assert_eq!(
            args.last().unwrap().to_str(),
            Some(r"/DIR=C:\张三\O'Neil $ Lumi")
        );
    }

    #[test]
    fn installer_exit_without_shutdown_is_retryable() {
        for code in ["0", "7"] {
            let child = Command::new("cmd.exe")
                .args(["/D", "/C", "exit", code])
                .spawn()
                .unwrap();
            assert!(watch_installer(child, Duration::from_secs(5), || panic!()).is_err());
        }
    }

    #[test]
    fn slow_installer_reports_before_returning_failure() {
        let child = Command::new("powershell.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Milliseconds 200"])
            .creation_flags(0x0800_0000)
            .spawn()
            .unwrap();
        let mut notified = false;
        assert!(watch_installer(child, Duration::ZERO, || notified = true).is_err());
        assert!(notified);
    }

    #[test]
    fn computes_file_sha256_for_cached_installer() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("sample.exe");
        fs::write(&path, b"lumi-updater-test").expect("write");
        let (size, digest) = file_sha256(&path).expect("hash");
        assert_eq!(size, 17);
        assert_eq!(digest.len(), 64);
    }
}
