//! 主程序在线更新服务：按地区智能匹配 Gitee 国内源 / GitHub 源并自动容灾回退，校验 SHA-256、带进度下载并执行静默自动更新与重启。

use std::{
    fs::{self, File},
    io::{self, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, Instant},
};

use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0},
        Globalization::{GetUserDefaultGeoName, GetUserDefaultLocaleName},
        System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
    core::w,
};

use crate::store::{format_reqwest_error, system_http_proxy};

pub const APP_REPO_BASE: &str = "https://github.com/a1755252380/Lumi";
pub const APP_RELEASES_PAGE: &str = "https://github.com/a1755252380/Lumi/releases/latest";
const APP_RAW_BASE: &str = "https://raw.githubusercontent.com/a1755252380/Lumi";

pub const GITEE_REPO_BASE: &str = "https://gitee.com/zhang-xiaonan/lumi";
pub const GITEE_RELEASES_PAGE: &str = "https://gitee.com/zhang-xiaonan/lumi/releases";
const GITEE_API_LATEST_RELEASE: &str =
    "https://gitee.com/api/v5/repos/zhang-xiaonan/lumi/releases/latest";
const GITEE_RAW_BASE: &str = "https://gitee.com/zhang-xiaonan/lumi/raw";

const CHECK_CONNECT_TIMEOUT: Duration = Duration::from_secs(8);
const CHECK_TIMEOUT: Duration = Duration::from_secs(12);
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

/// 更新源镜像站点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateMirror {
    Gitee,
    GitHub,
}

impl UpdateMirror {
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Gitee => "Gitee 国内源",
            Self::GitHub => "GitHub",
        }
    }
}

/// 判断当前系统地区是否为中国大陆（优先读取系统国家/地区 ISO 代码，失败时回退到默认区域设置）。
pub(crate) fn is_china_mainland() -> bool {
    let mut geo_buf = [0u16; 16];
    let geo_len = unsafe { GetUserDefaultGeoName(&mut geo_buf) };
    if geo_len > 1 {
        let end = geo_buf[..(geo_len as usize).min(geo_buf.len())]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or((geo_len as usize).min(geo_buf.len()));
        let geo = String::from_utf16_lossy(&geo_buf[..end]);
        return geo.trim().eq_ignore_ascii_case("CN");
    }

    let mut locale_buf = [0u16; 85];
    let locale_len = unsafe { GetUserDefaultLocaleName(&mut locale_buf) };
    if locale_len > 1 {
        let end = locale_buf[..(locale_len as usize).min(locale_buf.len())]
            .iter()
            .position(|&c| c == 0)
            .unwrap_or((locale_len as usize).min(locale_buf.len()));
        let locale = String::from_utf16_lossy(&locale_buf[..end]);
        return locale.trim().to_ascii_lowercase().starts_with("zh-cn");
    }

    false
}

fn preferred_mirrors_for_region(is_cn: bool) -> [UpdateMirror; 2] {
    if is_cn {
        [UpdateMirror::Gitee, UpdateMirror::GitHub]
    } else {
        [UpdateMirror::GitHub, UpdateMirror::Gitee]
    }
}

/// 返回按地区（或环境变量 `LUMI_UPDATE_SOURCE`）排序的更新源列表。
pub(crate) fn preferred_mirrors() -> [UpdateMirror; 2] {
    if let Ok(override_src) = std::env::var("LUMI_UPDATE_SOURCE") {
        match override_src.trim().to_ascii_lowercase().as_str() {
            "gitee" | "cn" => return [UpdateMirror::Gitee, UpdateMirror::GitHub],
            "github" | "global" => return [UpdateMirror::GitHub, UpdateMirror::Gitee],
            _ => {}
        }
    }
    preferred_mirrors_for_region(is_china_mainland())
}

/// 返回当前地区首选的发布页地址。
pub fn default_releases_page() -> &'static str {
    match preferred_mirrors()[0] {
        UpdateMirror::Gitee => GITEE_RELEASES_PAGE,
        UpdateMirror::GitHub => APP_RELEASES_PAGE,
    }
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
    pub source: UpdateMirror,
    pub fallback_installer_url: Option<String>,
    pub fallback_sha256_url: Option<String>,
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

fn github_release_urls(tag: &str, installer_name: &str) -> (String, String, String) {
    let installer_url = format!("{APP_REPO_BASE}/releases/download/{tag}/{installer_name}");
    let sha256_url = format!("{installer_url}.sha256");
    let html_url = format!("{APP_REPO_BASE}/releases/tag/{tag}");
    (installer_url, sha256_url, html_url)
}

fn gitee_release_urls(tag: &str, installer_name: &str) -> (String, String, String) {
    let installer_url = format!("{GITEE_REPO_BASE}/releases/download/{tag}/{installer_name}");
    let sha256_url = format!("{installer_url}.sha256");
    let html_url = format!("{GITEE_REPO_BASE}/releases/tag/{tag}");
    (installer_url, sha256_url, html_url)
}

fn build_release_info(tag: String, notes: String, source: UpdateMirror) -> AppReleaseInfo {
    let version = normalize_version(&tag).to_owned();
    let installer_name = format!("Lumi-Setup-{version}.exe");
    let (gh_installer, gh_sha, gh_html) = github_release_urls(&tag, &installer_name);
    let (gt_installer, gt_sha, gt_html) = gitee_release_urls(&tag, &installer_name);
    let (html_url, installer_url, sha256_url, fallback_installer_url, fallback_sha256_url) =
        match source {
            UpdateMirror::GitHub => (
                gh_html,
                gh_installer,
                Some(gh_sha),
                Some(gt_installer),
                Some(gt_sha),
            ),
            UpdateMirror::Gitee => (
                gt_html,
                gt_installer,
                Some(gt_sha),
                Some(gh_installer),
                Some(gh_sha),
            ),
        };
    AppReleaseInfo {
        tag,
        version,
        notes,
        html_url,
        installer_name,
        installer_url,
        installer_size: 0,
        sha256_url,
        source,
        fallback_installer_url,
        fallback_sha256_url,
    }
}

pub(crate) fn is_html_content_type(content_type: &str) -> bool {
    content_type
        .trim()
        .to_ascii_lowercase()
        .starts_with("text/html")
}

fn is_html_response(resp: &reqwest::blocking::Response) -> bool {
    resp.headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(is_html_content_type)
}

fn fetch_text_url(url: &str, user_agent: &str, timeout: Duration) -> Option<String> {
    let client = build_client(timeout, user_agent, true).ok()?;
    let resp = client.get(url).send().ok()?;
    if !resp.status().is_success() || is_html_response(&resp) {
        return None;
    }
    let mut bytes = Vec::new();
    resp.take(MAX_NOTES_BYTES as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    let text = String::from_utf8_lossy(&bytes).trim().to_owned();
    if text.is_empty() { None } else { Some(text) }
}

fn fetch_release_notes(tag: &str, user_agent: &str, source: UpdateMirror, body_fallback: &str) -> String {
    let gitee_url = format!("{GITEE_RAW_BASE}/{tag}/RELEASE_NOTES.md");
    let github_url = format!("{APP_RAW_BASE}/{tag}/RELEASE_NOTES.md");
    let timeout = Duration::from_secs(8);
    let body = body_fallback.trim();
    match source {
        UpdateMirror::Gitee => fetch_text_url(&gitee_url, user_agent, timeout)
            .or_else(|| (!body.is_empty()).then(|| body.to_owned()))
            .or_else(|| fetch_text_url(&github_url, user_agent, timeout))
            .unwrap_or_default(),
        UpdateMirror::GitHub => fetch_text_url(&github_url, user_agent, timeout)
            .or_else(|| fetch_text_url(&gitee_url, user_agent, timeout))
            .unwrap_or_else(|| body.to_owned()),
    }
}

#[derive(Deserialize)]
struct GiteeReleaseAsset {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
}

#[derive(Deserialize)]
struct GiteeRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GiteeReleaseAsset>,
}

fn parse_gitee_release_json(json_bytes: &[u8], current_version: &str) -> io::Result<(UpdateCheckResult, String)> {
    let release: GiteeRelease = serde_json::from_slice(json_bytes)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("Gitee 版本数据解析失败：{e}")))?;
    let tag = release.tag_name.trim().to_owned();
    if tag.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Gitee 未返回有效的版本标签（仓库可能尚未发布正式版）",
        ));
    }

    let latest_version = normalize_version(&tag).to_owned();
    let current_norm = normalize_version(current_version).to_owned();
    if !is_newer_version(&latest_version, &current_norm) {
        return Ok((
            UpdateCheckResult::UpToDate {
                current: current_norm,
                latest: latest_version,
            },
            String::new(),
        ));
    }

    let mut info = build_release_info(tag, String::new(), UpdateMirror::Gitee);
    let expected_sha_name = format!("{}.sha256", info.installer_name);
    for asset in release.assets {
        let name = asset.name.trim();
        let url = asset.browser_download_url.trim();
        if url.is_empty() {
            continue;
        }
        if name.eq_ignore_ascii_case(&info.installer_name) {
            info.installer_url = url.to_owned();
        } else if name.eq_ignore_ascii_case(&expected_sha_name) {
            info.sha256_url = Some(url.to_owned());
        }
    }

    Ok((UpdateCheckResult::Available(info), release.body))
}

fn check_gitee_latest(current_version: &str, ua: &str) -> io::Result<UpdateCheckResult> {
    let client = build_client(CHECK_TIMEOUT, ua, true)?;
    let response = client
        .get(GITEE_API_LATEST_RELEASE)
        .send()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?
        .error_for_status()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;
    if is_html_response(&response) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Gitee 接口返回了网页内容而非版本信息",
        ));
    }
    let mut bytes = Vec::new();
    response
        .take(256 * 1024)
        .read_to_end(&mut bytes)?;
    let (mut result, body) = parse_gitee_release_json(&bytes, current_version)?;
    if let UpdateCheckResult::Available(ref mut info) = result {
        info.notes = fetch_release_notes(&info.tag, ua, UpdateMirror::Gitee, &body);
    }
    Ok(result)
}

/// 通过 `releases/latest` 的 302 重定向获取最新正式版 Tag（不调用 GitHub API，无 60 次/小时限流）。
fn check_github_latest(current_version: &str, ua: &str) -> io::Result<UpdateCheckResult> {
    let client = build_client(CHECK_TIMEOUT, ua, false)?;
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

    let notes = fetch_release_notes(&tag, ua, UpdateMirror::GitHub, "");
    Ok(UpdateCheckResult::Available(build_release_info(
        tag,
        notes,
        UpdateMirror::GitHub,
    )))
}

/// 按地区优先级检测最新正式版，首选源失败时自动回退至备用源。
pub fn check_latest(current_version: &str) -> io::Result<UpdateCheckResult> {
    let ua = format!("Lumi-Updater/{}", normalize_version(current_version));
    let mut errors = Vec::new();
    for mirror in preferred_mirrors() {
        let result = match mirror {
            UpdateMirror::Gitee => check_gitee_latest(current_version, &ua),
            UpdateMirror::GitHub => check_github_latest(current_version, &ua),
        };
        match result {
            Ok(check) => return Ok(check),
            Err(err) => errors.push(format!("{}: {err}", mirror.display_name())),
        }
    }
    Err(io::Error::other(errors.join("；")))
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
    if is_html_response(&response) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "校验地址返回了网页内容而非 SHA-256 文件",
        ));
    }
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

    let dir = lumi_core::config::AppConfig::download_dir().join("updates");
    fs::create_dir_all(&dir)?;
    let part_path = dir.join(format!("{safe_name}.part"));
    let final_path = dir.join(safe_name);

    let ua = format!("Lumi-Updater/{}", normalize_version(current_version));
    let mut sha_urls = Vec::new();
    if let Some(url) = info.sha256_url.as_deref().filter(|s| !s.trim().is_empty()) {
        sha_urls.push(url);
    }
    if let Some(url) = info
        .fallback_sha256_url
        .as_deref()
        .filter(|s| !s.trim().is_empty() && !sha_urls.contains(s))
    {
        sha_urls.push(url);
    }
    let expected_sha = if sha_urls.is_empty() {
        None
    } else {
        let mut last_err = None;
        let mut found = None;
        for url in sha_urls {
            match fetch_expected_sha256(url, &ua) {
                Ok(sha) => {
                    found = Some(sha);
                    break;
                }
                Err(err) => last_err = Some(err),
            }
        }
        Some(found.ok_or_else(|| {
            last_err.unwrap_or_else(|| io::Error::other("无法获取安装包 SHA-256 校验值"))
        })?)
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

    let mut download_urls = vec![info.installer_url.as_str()];
    if let Some(fallback) = info
        .fallback_installer_url
        .as_deref()
        .filter(|s| !s.trim().is_empty() && *s != info.installer_url.as_str())
    {
        download_urls.push(fallback);
    }

    let client = build_client(DOWNLOAD_TIMEOUT, &ua, true)?;
    let mut last_err = None;
    for url in download_urls {
        let attempt = (|| -> io::Result<()> {
            let mut response = client
                .get(url)
                .send()
                .map_err(|e| io::Error::other(format_reqwest_error(&e)))?
                .error_for_status()
                .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;
            if is_html_response(&response) {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "下载地址返回了网页内容而非安装包",
                ));
            }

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

            if let Some(expected) = expected_sha.as_deref() {
                let actual = format!("{:x}", hasher.finalize());
                if !actual.eq_ignore_ascii_case(expected) {
                    let _ = fs::remove_file(&part_path);
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("安装包 SHA-256 校验失败（期望 {expected}，实际 {actual}）"),
                    ));
                }
            }
            Ok(())
        })();

        match attempt {
            Ok(()) => {
                if final_path.exists() {
                    let _ = fs::remove_file(&final_path);
                }
                fs::rename(&part_path, &final_path)?;
                return Ok(final_path);
            }
            Err(err) => {
                let _ = fs::remove_file(&part_path);
                last_err = Some(err);
            }
        }
    }

    Err(last_err.unwrap_or_else(|| io::Error::other("下载安装包失败")))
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
        let info = build_release_info("v1.5.1".into(), "### 新增功能".into(), UpdateMirror::GitHub);
        assert_eq!(info.version, "1.5.1");
        assert_eq!(info.installer_name, "Lumi-Setup-1.5.1.exe");
        assert_eq!(info.source, UpdateMirror::GitHub);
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
        assert_eq!(
            info.fallback_installer_url.as_deref(),
            Some(
                "https://gitee.com/zhang-xiaonan/lumi/releases/download/v1.5.1/Lumi-Setup-1.5.1.exe"
            )
        );
        assert_eq!(
            info.fallback_sha256_url.as_deref(),
            Some(
                "https://gitee.com/zhang-xiaonan/lumi/releases/download/v1.5.1/Lumi-Setup-1.5.1.exe.sha256"
            )
        );
    }

    #[test]
    fn parses_gitee_release_json_with_assets_and_github_fallback() {
        let raw = r#"{
            "tag_name": "v3.2.2",
            "body": "Gitee 更新说明",
            "assets": [
                {
                    "name": "Lumi-Setup-3.2.2.exe",
                    "browser_download_url": "https://gitee.com/zhang-xiaonan/lumi/releases/download/v3.2.2/Lumi-Setup-3.2.2.exe"
                },
                {
                    "name": "Lumi-Setup-3.2.2.exe.sha256",
                    "browser_download_url": "https://gitee.com/zhang-xiaonan/lumi/releases/download/v3.2.2/Lumi-Setup-3.2.2.exe.sha256"
                }
            ]
        }"#;
        let (result, body) = parse_gitee_release_json(raw.as_bytes(), "3.2.1").unwrap();
        assert_eq!(body, "Gitee 更新说明");
        match result {
            UpdateCheckResult::Available(info) => {
                assert_eq!(info.source, UpdateMirror::Gitee);
                assert_eq!(info.tag, "v3.2.2");
                assert_eq!(info.version, "3.2.2");
                assert_eq!(
                    info.html_url,
                    "https://gitee.com/zhang-xiaonan/lumi/releases/tag/v3.2.2"
                );
                assert_eq!(
                    info.installer_url,
                    "https://gitee.com/zhang-xiaonan/lumi/releases/download/v3.2.2/Lumi-Setup-3.2.2.exe"
                );
                assert_eq!(
                    info.fallback_installer_url.as_deref(),
                    Some(
                        "https://github.com/a1755252380/Lumi/releases/download/v3.2.2/Lumi-Setup-3.2.2.exe"
                    )
                );
            }
            _ => panic!("expected Available"),
        }
    }

    #[test]
    fn prefers_gitee_for_cn_and_github_otherwise() {
        assert_eq!(
            preferred_mirrors_for_region(true),
            [UpdateMirror::Gitee, UpdateMirror::GitHub]
        );
        assert_eq!(
            preferred_mirrors_for_region(false),
            [UpdateMirror::GitHub, UpdateMirror::Gitee]
        );
    }

    #[test]
    fn detects_html_content_type() {
        assert!(is_html_content_type("text/html; charset=utf-8"));
        assert!(is_html_content_type("TEXT/HTML"));
        assert!(!is_html_content_type("application/octet-stream"));
        assert!(!is_html_content_type("application/json; charset=utf-8"));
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
