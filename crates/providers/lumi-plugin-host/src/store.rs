use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    time::Duration,
};

use lumi_sdk::{Manifest, PluginIconSpec, PluginKind, invalid, valid_id};
use flate2::read::DeflateDecoder;
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::dev_config::{MAX_MANIFEST_BYTES, random_suffix};

pub const DEFAULT_PRIMARY_REGISTRY: &str =
    "https://raw.githubusercontent.com/a1755252380/Lumi-plugins/main/registry.json";
pub const DEFAULT_FALLBACK_REGISTRY: &str =
    "https://github.com/a1755252380/Lumi-plugins/releases/latest/download/registry.json";
pub const DEFAULT_GITEE_PRIMARY_REGISTRY: &str =
    "https://gitee.com/zhang-xiaonan/Lumi-plugins/raw/main/registry.json";
pub const DEFAULT_GITEE_MASTER_REGISTRY: &str =
    "https://gitee.com/zhang-xiaonan/Lumi-plugins/raw/master/registry.json";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const REGISTRY_TIMEOUT: Duration = Duration::from_secs(20);
const PACKAGE_TIMEOUT: Duration = Duration::from_secs(120);

const MAX_REGISTRY_BYTES: usize = 2 * 1024 * 1024;
const MAX_PACKAGE_BYTES: usize = 64 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 256;

fn default_registry_version() -> u32 {
    1
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct RegistryIndex {
    #[serde(default = "default_registry_version")]
    pub registry_version: u32,
    #[serde(default)]
    pub plugins: Vec<RegistryPlugin>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default)]
pub struct RegistryPlugin {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    #[serde(default)]
    pub runtime: String,
    #[serde(default)]
    pub min_host_version: String,
    #[serde(default)]
    pub icon: PluginIconSpec,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub highlights: Vec<String>,
    #[serde(default)]
    pub latest_change: String,
    #[serde(default)]
    pub size_bytes: u64,
    pub download_url: String,
    #[serde(default)]
    pub fallback_url: String,
    pub sha256: String,
}

#[derive(Deserialize)]
struct RegistrySourcesConfig {
    #[serde(default)]
    urls: Vec<String>,
}

fn default_remote_registry_sources(prefer_gitee: bool) -> [&'static str; 4] {
    if prefer_gitee {
        [
            DEFAULT_GITEE_PRIMARY_REGISTRY,
            DEFAULT_GITEE_MASTER_REGISTRY,
            DEFAULT_PRIMARY_REGISTRY,
            DEFAULT_FALLBACK_REGISTRY,
        ]
    } else {
        [
            DEFAULT_PRIMARY_REGISTRY,
            DEFAULT_FALLBACK_REGISTRY,
            DEFAULT_GITEE_PRIMARY_REGISTRY,
            DEFAULT_GITEE_MASTER_REGISTRY,
        ]
    }
}

pub fn registry_sources(root: &Path, override_source: Option<&str>) -> Vec<String> {
    let mut sources = Vec::new();
    if let Some(url) = override_source.map(str::trim).filter(|s| !s.is_empty()) {
        sources.push(url.to_owned());
    }
    if let Ok(env_url) = std::env::var("LUMI_PLUGIN_REGISTRY") {
        let trimmed = env_url.trim();
        if !trimmed.is_empty() {
            sources.push(trimmed.to_owned());
        }
    }
    if let Ok(bytes) = fs::read(root.join("plugin_registry.json"))
        && let Ok(cfg) = serde_json::from_slice::<RegistrySourcesConfig>(&bytes)
    {
        for url in cfg.urls {
            let trimmed = url.trim();
            if !trimmed.is_empty() {
                sources.push(trimmed.to_owned());
            }
        }
    }
    if sources.is_empty() {
        if let Some(local) = discover_local_registry() {
            sources.push(local.to_string_lossy().into_owned());
        }
        let prefer_gitee =
            crate::app_update::preferred_mirrors()[0] == crate::app_update::UpdateMirror::Gitee;
        for url in default_remote_registry_sources(prefer_gitee) {
            sources.push(url.to_owned());
        }
    }
    sources
}

fn discover_local_registry() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        for ancestor in exe.ancestors().skip(1).take(5) {
            let candidate = ancestor.join("dist").join("plugins").join("registry.json");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        let candidate = cwd.join("dist").join("plugins").join("registry.json");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

pub fn fetch_registry(sources: &[String]) -> io::Result<RegistryIndex> {
    let mut last_error = None;
    for source in sources {
        if let Some(path) = local_path_from_source(source)
            && path.is_dir()
        {
            match scan_local_directory(&path) {
                Ok(index) => return Ok(index),
                Err(err) => {
                    last_error = Some(io::Error::new(
                        err.kind(),
                        format!("{source}: {err}"),
                    ));
                    continue;
                }
            }
        }
        match fetch_bytes(source, MAX_REGISTRY_BYTES, REGISTRY_TIMEOUT) {
            Ok(bytes) => match serde_json::from_slice::<RegistryIndex>(&bytes) {
                Ok(mut index) => {
                    validate_registry(&index)?;
                    if let Some(path) = local_path_from_source(source)
                        && let Some(dir) = path.parent() {
                        for plugin in &mut index.plugins {
                            cache_registry_cover(dir, plugin);
                        }
                    }
                    return Ok(index);
                }
                Err(err) => {
                    last_error = Some(invalid(format!("{source}: invalid registry JSON: {err}")));
                }
            },
            Err(err) => {
                last_error = Some(io::Error::new(
                    err.kind(),
                    format!("{source}: {err}"),
                ));
            }
        }
    }
    Err(last_error.unwrap_or_else(|| invalid("no plugin registry sources configured")))
}

fn validate_registry(index: &RegistryIndex) -> io::Result<()> {
    if index.registry_version != 1 {
        return Err(invalid("unsupported registry_version"));
    }
    for plugin in &index.plugins {
        if !valid_id(&plugin.id) {
            return Err(invalid(format!("invalid plugin id in registry: {}", plugin.id)));
        }
        if plugin.version.trim().is_empty() || !is_valid_sha256(&plugin.sha256) {
            return Err(invalid(format!(
                "invalid version or sha256 for plugin {}",
                plugin.id
            )));
        }
    }
    Ok(())
}

fn is_valid_sha256(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn local_path_from_source(source: &str) -> Option<PathBuf> {
    let trimmed = source.trim();
    let unquoted = trimmed
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .or_else(|| trimmed.strip_prefix('\'').and_then(|s| s.strip_suffix('\'')))
        .unwrap_or(trimmed)
        .trim();
    if let Some(rest) = unquoted.strip_prefix("file:///") {
        let decoded = rest.replace("%20", " ");
        return Some(PathBuf::from(decoded.replace('/', "\\")));
    }
    if let Some(rest) = unquoted.strip_prefix("file://") {
        let decoded = rest.replace("%20", " ");
        return Some(PathBuf::from(decoded.replace('/', "\\")));
    }
    if unquoted.starts_with("http://") || unquoted.starts_with("https://") {
        return None;
    }
    Some(PathBuf::from(unquoted))
}

fn kind_label(kind: PluginKind) -> &'static str {
    match kind {
        PluginKind::Data => "data",
        PluginKind::Window => "window",
        PluginKind::Sidecar => "sidecar",
    }
}

fn is_newer_semver(candidate: &str, current: &str) -> bool {
    match (Version::parse(candidate), Version::parse(current)) {
        (Ok(a), Ok(b)) => a > b,
        _ => candidate > current,
    }
}

fn merge_detected_plugin(plugins: &mut BTreeMap<String, RegistryPlugin>, candidate: RegistryPlugin) {
    match plugins.get(&candidate.id) {
        None => {
            plugins.insert(candidate.id.clone(), candidate);
        }
        Some(existing) => {
            let prefer_candidate = is_newer_semver(&candidate.version, &existing.version)
                || (candidate.version == existing.version
                    && existing.download_url.is_empty()
                    && !candidate.download_url.is_empty());
            if prefer_candidate {
                plugins.insert(candidate.id.clone(), candidate);
            }
        }
    }
}

/// 扫描本地目录以检测插件版本：依次支持目录内的 `registry.json`、`*.zip` 插件包，
/// 以及解压态插件目录（根目录或一级子目录中的 `manifest.json`）。
fn scan_local_directory(dir: &Path) -> io::Result<RegistryIndex> {
    let mut plugins = BTreeMap::new();

    let registry_path = dir.join("registry.json");
    if registry_path.is_file() {
        let mut bytes = Vec::new();
        File::open(&registry_path)?
            .take((MAX_REGISTRY_BYTES + 1) as u64)
            .read_to_end(&mut bytes)?;
        if bytes.len() <= MAX_REGISTRY_BYTES
            && let Ok(index) = serde_json::from_slice::<RegistryIndex>(&bytes)
            && validate_registry(&index).is_ok()
        {
            for mut plugin in index.plugins {
                cache_registry_cover(dir, &mut plugin);
                resolve_sibling_package(dir, &mut plugin);
                merge_detected_plugin(&mut plugins, plugin);
            }
        }
    }

    if dir.join("manifest.json").is_file()
        && let Ok(plugin) = inspect_manifest_dir(dir, dir)
    {
        merge_detected_plugin(&mut plugins, plugin);
    }

    for entry in fs::read_dir(dir)?.flatten().take(128) {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            if let Ok(plugin) = inspect_zip_package(&path) {
                merge_detected_plugin(&mut plugins, plugin);
            }
        } else if path.is_dir() && path.join("manifest.json").is_file()
            && let Ok(plugin) = inspect_manifest_dir(dir, &path) {
                merge_detected_plugin(&mut plugins, plugin);
            }
    }

    if plugins.is_empty() {
        return Err(invalid("目录中未检测到有效插件包（.zip）、registry.json 或 manifest.json"));
    }

    Ok(RegistryIndex {
        registry_version: 1,
        plugins: plugins.into_values().collect(),
    })
}

/// 若 `registry.json` 所在目录中存在对应的本地 `.zip` 包，则优先将其解析为本地路径以支持离线安装。
fn resolve_sibling_package(dir: &Path, plugin: &mut RegistryPlugin) {
    let raw = plugin.download_url.trim();
    if raw.is_empty() {
        return;
    }
    if !raw.starts_with("http://") && !raw.starts_with("https://") && !raw.starts_with("file://") {
        let path = Path::new(raw);
        if !path.is_absolute() {
            let joined = dir.join(path);
            if joined.is_file() {
                plugin.download_url = joined.to_string_lossy().into_owned();
                return;
            }
        }
    }
    if let Some(file_name) = raw.rsplit(['/', '\\']).next().filter(|name| !name.is_empty()) {
        let sibling = dir.join(file_name);
        if sibling.is_file() {
            if plugin.fallback_url.is_empty() && (raw.starts_with("http://") || raw.starts_with("https://")) {
                plugin.fallback_url = raw.to_owned();
            }
            plugin.download_url = sibling.to_string_lossy().into_owned();
        }
    }
}

fn inspect_zip_package(zip_path: &Path) -> io::Result<RegistryPlugin> {
    let mut bytes = Vec::new();
    File::open(zip_path)?
        .take(MAX_PACKAGE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_PACKAGE_BYTES {
        return Err(invalid("plugin package exceeds size limit"));
    }
    let mut manifest = read_zip_manifest(&bytes)?;
    manifest.validate()?;
    if let Some(cover) = declared_cover(&mut manifest)
        && let Ok(data) = read_zip_member(&bytes, "assets/cover.png", COVER_LIMIT) {
        cache_local_cover(cover, &data);
    }
    let file_name = zip_path
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or("plugin.zip");
    Ok(RegistryPlugin {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        kind: kind_label(manifest.kind).to_owned(),
        runtime: manifest.runtime.unwrap_or_default(),
        min_host_version: String::new(),
        icon: manifest.icon.unwrap_or_default(),
        summary: manifest.summary.unwrap_or_default(),
        description: manifest
            .description
            .unwrap_or_else(|| format!("本地插件包：{file_name}")),
        highlights: manifest.highlights,
        latest_change: manifest.latest_change.unwrap_or_default(),
        size_bytes: bytes.len() as u64,
        download_url: zip_path.to_string_lossy().into_owned(),
        fallback_url: String::new(),
        sha256: sha256_hex(&bytes),
    })
}

fn inspect_manifest_dir(root: &Path, plugin_dir: &Path) -> io::Result<RegistryPlugin> {
    let mut bytes = Vec::new();
    File::open(plugin_dir.join("manifest.json"))?
        .take((MAX_MANIFEST_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_MANIFEST_BYTES {
        return Err(invalid("manifest exceeds size limit"));
    }
    let mut manifest: Manifest = serde_json::from_slice(&bytes)?;
    manifest.validate()?;
    if let Some(cover) = declared_cover(&mut manifest)
        && let Some(data) = local_cover_bytes(plugin_dir, Path::new("assets/cover.png")) {
        cache_local_cover(cover, &data);
    }
    let label = plugin_dir
        .strip_prefix(root)
        .ok()
        .filter(|rel| !rel.as_os_str().is_empty())
        .map(|rel| rel.to_string_lossy().into_owned())
        .unwrap_or_else(|| {
            plugin_dir
                .file_name()
                .and_then(OsStr::to_str)
                .unwrap_or("plugin")
                .to_owned()
        });
    Ok(RegistryPlugin {
        id: manifest.id,
        name: manifest.name,
        version: manifest.version,
        kind: kind_label(manifest.kind).to_owned(),
        runtime: manifest.runtime.unwrap_or_default(),
        min_host_version: String::new(),
        icon: manifest.icon.unwrap_or_default(),
        summary: manifest.summary.unwrap_or_default(),
        description: manifest
            .description
            .unwrap_or_else(|| format!("本地目录：{label}（仅版本检测）")),
        highlights: manifest.highlights,
        latest_change: manifest.latest_change.unwrap_or_default(),
        size_bytes: 0,
        download_url: String::new(),
        fallback_url: String::new(),
        sha256: "0".repeat(64),
    })
}

/// 仅从 ZIP 中央目录读取根目录的 `manifest.json`，无需解压到磁盘。
fn read_zip_manifest(data: &[u8]) -> io::Result<Manifest> {
    serde_json::from_slice(&read_zip_member(data, "manifest.json", MAX_MANIFEST_BYTES)?).map_err(io::Error::from)
}

fn read_zip_member(data: &[u8], name: &str, limit: usize) -> io::Result<Vec<u8>> {
    let eocd_pos = find_eocd(data).ok_or_else(|| invalid("invalid zip archive (missing EOCD)"))?;
    if eocd_pos + 22 > data.len() {
        return Err(invalid("truncated zip EOCD"));
    }
    let entry_count = u16::from_le_bytes([data[eocd_pos + 10], data[eocd_pos + 11]]) as usize;
    if entry_count == 0 || entry_count > MAX_ZIP_ENTRIES {
        return Err(invalid("zip archive entry count out of bounds"));
    }
    let cd_size = u32::from_le_bytes(data[eocd_pos + 12..eocd_pos + 16].try_into().unwrap()) as usize;
    let cd_offset = u32::from_le_bytes(data[eocd_pos + 16..eocd_pos + 20].try_into().unwrap()) as usize;
    if cd_offset.checked_add(cd_size).is_none_or(|end| end > data.len()) {
        return Err(invalid("zip central directory out of bounds"));
    }

    let mut pos = cd_offset;
    let cd_end = cd_offset + cd_size;
    for _ in 0..entry_count {
        if pos + 46 > cd_end || &data[pos..pos + 4] != b"PK\x01\x02" {
            return Err(invalid("invalid zip central directory header"));
        }
        let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
        let comp_size = u32::from_le_bytes(data[pos + 20..pos + 24].try_into().unwrap()) as usize;
        let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
        let local_offset = u32::from_le_bytes(data[pos + 42..pos + 46].try_into().unwrap()) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > cd_end {
            return Err(invalid("truncated zip central directory entry"));
        }
        let raw_name = std::str::from_utf8(&data[name_start..name_end])
            .map_err(|_| invalid("non-UTF-8 filename in zip archive"))?;
        pos = name_end + extra_len + comment_len;

        if raw_name.ends_with('/') || raw_name.ends_with('\\') {
            continue;
        }
        if sanitize_zip_path(raw_name)? != Path::new(name) {
            continue;
        }
        if local_offset + 30 > data.len() || &data[local_offset..local_offset + 4] != b"PK\x03\x04" {
            return Err(invalid("invalid zip local file header"));
        }
        let lh_name_len = u16::from_le_bytes([data[local_offset + 26], data[local_offset + 27]]) as usize;
        let lh_extra_len = u16::from_le_bytes([data[local_offset + 28], data[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + lh_name_len + lh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| invalid("zip entry size overflow"))?;
        if data_end > data.len() {
            return Err(invalid("zip entry data out of bounds"));
        }
        let compressed = &data[data_start..data_end];
        let mut member = Vec::new();
        match method {
            0 => {
                if compressed.len() > limit {
                    return Err(invalid("zip member exceeds size limit"));
                }
                member.extend_from_slice(compressed);
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed);
                decoder
                    .by_ref()
                    .take((limit + 1) as u64)
                    .read_to_end(&mut member)?;
                if member.len() > limit {
                    return Err(invalid("zip member exceeds size limit"));
                }
            }
            _ => return Err(invalid(format!("unsupported zip compression method {method}"))),
        }
        return Ok(member);
    }
    Err(invalid(format!("plugin package is missing {name}")))
}

pub(crate) use lumi_core::proxy::http_proxy_url as system_http_proxy;

pub(crate) fn format_reqwest_error(err: &reqwest::Error) -> String {
    use std::error::Error;
    let mut msg = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        msg.push_str(": ");
        msg.push_str(&cause.to_string());
        source = cause.source();
    }
    msg
}

/// 插件安装/更新进度快照，写入 `<root>/temp/install-progress.json` 供设置中心实时展示进度条。
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct InstallProgress {
    pub id: String,
    pub stage: String,
    pub percent: f32,
    pub downloaded: u64,
    pub total: u64,
}

fn temp_download_dir(root: &Path) -> PathBuf {
    let data_dir = lumi_core::config::AppConfig::data_dir();
    if lumi_core::storage_paths::same_directory(root, &data_dir) {
        lumi_core::config::AppConfig::download_dir().join("plugins-temp")
    } else {
        root.join("temp")
    }
}

pub fn install_progress_path(root: &Path) -> PathBuf {
    temp_download_dir(root).join("install-progress.json")
}

pub fn write_install_progress(root: &Path, progress: &InstallProgress) {
    let temp_dir = temp_download_dir(root);
    let _ = fs::create_dir_all(&temp_dir);
    if let Ok(bytes) = serde_json::to_vec(progress) {
        let _ = fs::write(install_progress_path(root), bytes);
    }
}

pub fn clear_install_progress(root: &Path) {
    let _ = fs::remove_file(install_progress_path(root));
}

const COVER_LIMIT: usize = 4 * 1024 * 1024;

fn declared_cover(manifest: &mut Manifest) -> Option<&mut serde_json::Value> {
    manifest.icon.as_mut()?.cover.as_mut().filter(|v| v["file"] == "assets/cover.png")
}

fn local_cover_bytes(dir: &Path, relative: &Path) -> Option<Vec<u8>> {
    let root = dir.canonicalize().ok()?;
    let file = root.join(relative).canonicalize().ok()?;
    if !file.starts_with(root) || !file.is_file() { return None; }
    let mut data = Vec::new();
    File::open(file).ok()?.take((COVER_LIMIT+1) as u64).read_to_end(&mut data).ok()?;
    (data.len() <= COVER_LIMIT).then_some(data)
}

// 本地索引只从同目录下的 icons 取固定文件名，拒绝按索引提供的绝对路径读盘。
fn cache_registry_cover(dir: &Path, plugin: &mut RegistryPlugin) {
    let Some(cover) = plugin.icon.cover.as_mut() else { return };
    let Some(hash) = cover["file"]["sha256"].as_str() else { return };
    if !plugin.version.bytes().all(|b| b.is_ascii_alphanumeric() || b".-+".contains(&b)) { return; }
    let name = format!("icons/{}-{}-cover.png",plugin.id,plugin.version);
    if let Some(bytes) = local_cover_bytes(dir, Path::new(&name))
        && sha256_hex(&bytes).eq_ignore_ascii_case(hash) {
        cache_local_cover(cover, &bytes);
    }
}

fn cache_local_cover(cover: &mut serde_json::Value, data: &[u8]) {
    let hash = sha256_hex(data);
    let cache = lumi_core::config::AppConfig::cache_dir().join("plugin-covers");
    if fs::create_dir_all(&cache).is_ok() && fs::write(cache.join(format!("{hash}.png")),data).is_ok() {
        cover["file"] = serde_json::json!({"url":"cache","sha256":hash});
    }
}

/// 市场封面仅允许 HTTPS，并按内容摘要缓存。索引中的路径不能触发任意本地文件读取。
pub fn fetch_cover(url: &str, digest: &str) -> io::Result<Vec<u8>> {
    const LIMIT: usize = COVER_LIMIT;
    if !is_valid_sha256(digest) {
        return Err(invalid("invalid cover digest"));
    }
    let cache = lumi_core::config::AppConfig::cache_dir().join("plugin-covers");
    let path = cache.join(format!("{digest}.png"));
    if let Ok(file) = std::fs::File::open(&path) {
        let mut bytes = Vec::new();
        if file.take((LIMIT + 1) as u64).read_to_end(&mut bytes).is_ok()
            && bytes.len() <= LIMIT && sha256_hex(&bytes).eq_ignore_ascii_case(digest) {
            return Ok(bytes);
        }
    }
    if !url.starts_with("https://") || url.len() > 2048 {
        return Err(invalid("invalid cover URL"));
    }
    let bytes = fetch_bytes(url, LIMIT, Duration::from_secs(8))?;
    if !sha256_hex(&bytes).eq_ignore_ascii_case(digest) {
        return Err(invalid("cover checksum mismatch"));
    }
    if std::fs::create_dir_all(&cache).is_ok() {
        let _ = std::fs::write(path, &bytes);
    }
    Ok(bytes)
}

fn fetch_bytes(source: &str, max_bytes: usize, timeout: Duration) -> io::Result<Vec<u8>> {
    fetch_bytes_with_progress(source, max_bytes, timeout, |_, _| {})
}

fn fetch_bytes_with_progress(
    source: &str,
    max_bytes: usize,
    timeout: Duration,
    mut on_progress: impl FnMut(u64, u64),
) -> io::Result<Vec<u8>> {
    if let Some(path) = local_path_from_source(source) {
        let file = File::open(&path)?;
        let total = file.metadata().map(|m| m.len()).unwrap_or(0);
        let mut bytes = Vec::new();
        file.take((max_bytes + 1) as u64).read_to_end(&mut bytes)?;
        if bytes.len() > max_bytes {
            return Err(invalid("downloaded file exceeds size limit"));
        }
        on_progress(bytes.len() as u64, total.max(bytes.len() as u64));
        return Ok(bytes);
    }

    let mut builder = reqwest::blocking::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(timeout)
        .user_agent("Lumi-PluginHost/0.1");
    if let Some(proxy_url) = system_http_proxy()
        && let Ok(proxy) = reqwest::Proxy::all(&proxy_url)
    {
        builder = builder.proxy(proxy);
    }
    let client = builder
        .build()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;
    let mut response = client
        .get(source)
        .send()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?
        .error_for_status()
        .map_err(|e| io::Error::other(format_reqwest_error(&e)))?;
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(crate::app_update::is_html_content_type)
    {
        return Err(invalid(format!("{source}: unexpected text/html response")));
    }
    let total = response.content_length().unwrap_or(0);
    on_progress(0, total);
    let mut bytes = Vec::with_capacity((total as usize).min(max_bytes));
    let mut buf = [0u8; 32 * 1024];
    let mut last_report = std::time::Instant::now();
    loop {
        let n = response.read(&mut buf)?;
        if n == 0 {
            break;
        }
        if bytes.len() + n > max_bytes {
            return Err(invalid("downloaded file exceeds size limit"));
        }
        bytes.extend_from_slice(&buf[..n]);
        if last_report.elapsed() >= Duration::from_millis(80) {
            on_progress(bytes.len() as u64, total);
            last_report = std::time::Instant::now();
        }
    }
    on_progress(bytes.len() as u64, total.max(bytes.len() as u64));
    Ok(bytes)
}

/// Downloads the plugin package into `<root>/temp/` with fallback URL support and verifies SHA-256.
pub fn download_and_verify(root: &Path, plugin: &RegistryPlugin) -> io::Result<PathBuf> {
    download_and_verify_with_progress(root, plugin, |_, _| {})
}

fn order_package_urls<'a>(primary: &'a str, fallback: &'a str, prefer_gitee: bool) -> Vec<&'a str> {
    let mut urls = vec![primary];
    if !fallback.trim().is_empty() && fallback != primary {
        let p_lower = primary.to_ascii_lowercase();
        let f_lower = fallback.to_ascii_lowercase();
        let p_is_gitee = p_lower.contains("gitee.com");
        let f_is_gitee = f_lower.contains("gitee.com");
        let p_is_github = p_lower.contains("github.com") || p_lower.contains("githubusercontent.com");
        let f_is_github = f_lower.contains("github.com") || f_lower.contains("githubusercontent.com");
        let swap = (prefer_gitee && p_is_github && f_is_gitee)
            || (!prefer_gitee && p_is_gitee && f_is_github);
        if swap {
            urls = vec![fallback, primary];
        } else {
            urls.push(fallback);
        }
    }
    urls
}

/// Downloads the plugin package with byte-level progress callback and verifies SHA-256.
pub fn download_and_verify_with_progress(
    root: &Path,
    plugin: &RegistryPlugin,
    mut on_progress: impl FnMut(u64, u64),
) -> io::Result<PathBuf> {
    if !valid_id(&plugin.id) || !is_valid_sha256(&plugin.sha256) {
        return Err(invalid("invalid plugin metadata or sha256"));
    }
    if plugin.download_url.trim().is_empty() {
        return Err(invalid(
            "该本地目录仅检测到插件版本信息（manifest.json），未包含可安装的 .zip 插件包",
        ));
    }
    let temp_dir = temp_download_dir(root);
    fs::create_dir_all(&temp_dir)?;
    let zip_path = temp_dir.join(format!("{}-{}.zip", plugin.id, random_suffix()?));

    let prefer_gitee =
        crate::app_update::preferred_mirrors()[0] == crate::app_update::UpdateMirror::Gitee;
    let urls = order_package_urls(&plugin.download_url, &plugin.fallback_url, prefer_gitee);

    let mut last_err = None;
    let mut downloaded = None;
    for url in urls {
        match fetch_bytes_with_progress(url, MAX_PACKAGE_BYTES, PACKAGE_TIMEOUT, &mut on_progress) {
            Ok(bytes) => {
                downloaded = Some(bytes);
                break;
            }
            Err(err) => last_err = Some(err),
        }
    }
    let bytes = downloaded
        .ok_or_else(|| last_err.unwrap_or_else(|| invalid("failed to download plugin package")))?;

    let actual_sha = sha256_hex(&bytes);
    if !actual_sha.eq_ignore_ascii_case(&plugin.sha256) {
        return Err(invalid(format!(
            "SHA-256 校验失败：期望 {}，实际 {}",
            plugin.sha256, actual_sha
        )));
    }

    let mut file = File::create(&zip_path)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    Ok(zip_path)
}

/// Extracts a flat plugin `.zip` into `<root>/plugins/<id>.new/`, rejecting unsafe paths & `config.json`,
/// and validates `manifest.json` + entrypoint executable.
pub fn stage_package(root: &Path, id: &str, zip_path: &Path) -> io::Result<PathBuf> {
    if !valid_id(id) {
        return Err(invalid("invalid plugin ID"));
    }
    let plugins_dir = root.join("plugins");
    fs::create_dir_all(&plugins_dir)?;
    let staging = plugins_dir.join(format!("{id}.new"));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    unpack_package(&staging, Some(id), zip_path)?;
    Ok(staging)
}

pub(crate) fn stage_local_package(root: &Path, zip_path: &Path) -> io::Result<(String, PathBuf)> {
    if !zip_path.is_absolute() {
        return Err(invalid("local plugin package requires an absolute path"));
    }
    let staging = root.join("plugins").join(format!(".local-{}.new", random_suffix()?));
    let id = unpack_package(&staging, None, zip_path)?;
    Ok((id, staging))
}

fn unpack_package(staging: &Path, expected_id: Option<&str>, zip_path: &Path) -> io::Result<String> {
    fs::create_dir_all(staging)?;
    let result = (|| {
        let mut zip_bytes = Vec::new();
        File::open(zip_path)?.take(MAX_PACKAGE_BYTES as u64 + 1).read_to_end(&mut zip_bytes)?;
        if zip_bytes.len() > MAX_PACKAGE_BYTES {
            return Err(invalid("plugin package exceeds size limit"));
        }
        extract_zip_safe(&zip_bytes, staging)?;
        let manifest_path = staging.join("manifest.json");
        let manifest_bytes = fs::read(&manifest_path)
            .map_err(|_| invalid("plugin package is missing manifest.json at archive root"))?;
        let manifest: Manifest = serde_json::from_slice(&manifest_bytes)?;
        manifest.validate()?;
        if let Some(id) = expected_id.filter(|id| *id != manifest.id) {
            return Err(invalid(format!(
                "manifest id '{}' does not match requested '{}'",
                manifest.id, id
            )));
        }
        if manifest.id == "startup" {
            for name in ["startup_queue.json", "pending.json", "backups", "startup_queue.corrupt.json", "startup_history.json", "startup_sound.bin", "startup_background.bin"] {
                if staging.join(name).try_exists()? {
                    return Err(invalid("序曲安装包不能包含用户队列和备份"));
                }
            }
        }
        let expected_exe = format!("plugin-{}.exe", manifest.id);
        if manifest.entry.file_name() != Some(OsStr::new(&expected_exe)) {
            return Err(invalid("manifest entry must be plugin-<id>.exe"));
        }
        let entry_path = staging.join(&manifest.entry);
        if !entry_path.is_file() {
            return Err(invalid(format!(
                "plugin package is missing executable {}",
                manifest.entry.display()
            )));
        }
        Ok(manifest.id)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(staging);
    }
    result
}

/// Atomically installs or updates `<root>/plugins/<id>` from `staging` (`<id>.new`),
/// preserving existing `config.json`, calling `verify_after_swap`, and automatically rolling back
/// from `<id>.bak` on any failure.
pub fn atomic_swap<F>(
    root: &Path,
    id: &str,
    staging: &Path,
    verify_after_swap: F,
) -> io::Result<()>
where
    F: FnOnce() -> io::Result<()>,
{
    let plugins_dir = root.join("plugins");
    let live = plugins_dir.join(id);
    let backup = plugins_dir.join(format!("{id}.bak"));

    // 用户队列和恢复文件随版本保留，不能从安装包注入启动指令。
    if id == "startup" {
        for file in ["startup_queue.json", "pending.json", "startup_queue.corrupt.json", "startup_history.json", "startup_sound.bin", "startup_background.bin"] {
            let from = live.join(file);
            if from.try_exists()? {
                fs::copy(from, staging.join(file))?;
            }
        }
        let backups = live.join("backups");
        if backups.try_exists()? {
            fs::create_dir_all(staging.join("backups"))?;
            for file in fs::read_dir(backups)? {
                let file = file?;
                let name = file.file_name();
                let text = name.to_string_lossy();
                if file.file_type()?.is_file() && (matches!(text.as_ref(), "latest_backup.json" | "emergency_restore.reg")
                    || (text.starts_with("startup_backup_") && text.ends_with(".json"))) {
                    fs::copy(file.path(), staging.join("backups").join(name))?;
                }
            }
        }
    }
    // Preserve user config.json if updating an existing installation.
    let existing_config = live.join("config.json");
    if existing_config.is_file() {
        fs::copy(&existing_config, staging.join("config.json"))?;
    }

    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }

    let had_live = live.exists();
    if had_live {
        fs::rename(&live, &backup)?;
    }

    if let Err(swap_err) = fs::rename(staging, &live) {
        if had_live && backup.exists() {
            let _ = fs::rename(&backup, &live);
        }
        let _ = fs::remove_dir_all(staging);
        return Err(swap_err);
    }

    if let Err(verify_err) = verify_after_swap() {
        let _ = fs::remove_dir_all(&live);
        if had_live && backup.exists() {
            let _ = fs::rename(&backup, &live);
        }
        let _ = fs::remove_dir_all(staging);
        return Err(verify_err);
    }

    if backup.exists() {
        let _ = fs::remove_dir_all(&backup);
    }
    Ok(())
}

pub fn uninstall_plugin_dir(root: &Path, id: &str) -> io::Result<()> {
    if !valid_id(id) {
        return Err(invalid("invalid plugin ID"));
    }
    let live = root.join("plugins").join(id);
    if !live.exists() {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("plugin '{id}' is not installed"),
        ));
    }
    fs::remove_dir_all(&live)
}

/// Pure-Rust safe ZIP extractor supporting Stored (0) and Deflate (8) entries,
/// using the Central Directory to prevent zip-slip, absolute paths, symlinks, and zip bombs.
fn extract_zip_safe(data: &[u8], dest: &Path) -> io::Result<()> {
    let eocd_pos = find_eocd(data).ok_or_else(|| invalid("invalid zip archive (missing EOCD)"))?;
    if eocd_pos + 22 > data.len() {
        return Err(invalid("truncated zip EOCD"));
    }
    let entry_count = u16::from_le_bytes([data[eocd_pos + 10], data[eocd_pos + 11]]) as usize;
    if entry_count == 0 || entry_count > MAX_ZIP_ENTRIES {
        return Err(invalid("zip archive entry count out of bounds"));
    }
    let cd_size = u32::from_le_bytes(data[eocd_pos + 12..eocd_pos + 16].try_into().unwrap()) as usize;
    let cd_offset = u32::from_le_bytes(data[eocd_pos + 16..eocd_pos + 20].try_into().unwrap()) as usize;
    if cd_offset.checked_add(cd_size).is_none_or(|end| end > data.len()) {
        return Err(invalid("zip central directory out of bounds"));
    }

    let mut pos = cd_offset;
    let cd_end = cd_offset + cd_size;
    let mut total_written = 0u64;

    for _ in 0..entry_count {
        if pos + 46 > cd_end || &data[pos..pos + 4] != b"PK\x01\x02" {
            return Err(invalid("invalid zip central directory header"));
        }
        let method = u16::from_le_bytes([data[pos + 10], data[pos + 11]]);
        let comp_size = u32::from_le_bytes(data[pos + 20..pos + 24].try_into().unwrap()) as usize;
        let uncomp_size = u32::from_le_bytes(data[pos + 24..pos + 28].try_into().unwrap()) as u64;
        let name_len = u16::from_le_bytes([data[pos + 28], data[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([data[pos + 30], data[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([data[pos + 32], data[pos + 33]]) as usize;
        let local_offset = u32::from_le_bytes(data[pos + 42..pos + 46].try_into().unwrap()) as usize;

        let name_start = pos + 46;
        let name_end = name_start + name_len;
        if name_end + extra_len + comment_len > cd_end {
            return Err(invalid("truncated zip central directory entry"));
        }
        let raw_name = std::str::from_utf8(&data[name_start..name_end])
            .map_err(|_| invalid("non-UTF-8 filename in zip archive"))?;
        pos = name_end + extra_len + comment_len;

        let is_dir = raw_name.ends_with('/') || raw_name.ends_with('\\');
        let rel = sanitize_zip_path(raw_name)?;
        if rel.as_os_str().is_empty() {
            continue;
        }
        // Never allow an archive to overwrite user config.json.
        if rel == Path::new("config.json") {
            continue;
        }

        let out_path = dest.join(&rel);
        if is_dir {
            fs::create_dir_all(&out_path)?;
            continue;
        }

        if local_offset + 30 > data.len() || &data[local_offset..local_offset + 4] != b"PK\x03\x04" {
            return Err(invalid("invalid zip local file header"));
        }
        let lh_name_len = u16::from_le_bytes([data[local_offset + 26], data[local_offset + 27]]) as usize;
        let lh_extra_len = u16::from_le_bytes([data[local_offset + 28], data[local_offset + 29]]) as usize;
        let data_start = local_offset + 30 + lh_name_len + lh_extra_len;
        let data_end = data_start
            .checked_add(comp_size)
            .ok_or_else(|| invalid("zip entry size overflow"))?;
        if data_end > data.len() {
            return Err(invalid("zip entry data out of bounds"));
        }
        let compressed = &data[data_start..data_end];

        total_written = total_written
            .checked_add(uncomp_size)
            .ok_or_else(|| invalid("zip extracted size overflow"))?;
        if total_written > MAX_EXTRACTED_BYTES {
            return Err(invalid("zip extracted size exceeds safety limit"));
        }

        if let Some(parent) = out_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut out_file = File::create(&out_path)?;
        match method {
            0 => {
                out_file.write_all(compressed)?;
            }
            8 => {
                let mut decoder = DeflateDecoder::new(compressed);
                let mut limited = decoder.by_ref().take(MAX_EXTRACTED_BYTES + 1);
                let copied = io::copy(&mut limited, &mut out_file)?;
                if copied > MAX_EXTRACTED_BYTES {
                    return Err(invalid("zip entry decompressed size exceeds safety limit"));
                }
            }
            _ => return Err(invalid(format!("unsupported zip compression method {method}"))),
        }
        out_file.sync_all()?;
    }

    Ok(())
}

fn find_eocd(data: &[u8]) -> Option<usize> {
    if data.len() < 22 {
        return None;
    }
    let min_start = data.len().saturating_sub(22 + 65_535);
    for i in (min_start..=data.len() - 22).rev() {
        if &data[i..i + 4] == b"PK\x05\x06" {
            return Some(i);
        }
    }
    None
}

fn sanitize_zip_path(raw: &str) -> io::Result<PathBuf> {
    if raw.contains('\0') || raw.starts_with('/') || raw.starts_with('\\') {
        return Err(invalid("unsafe path in zip archive"));
    }
    let normalized = raw.replace('\\', "/");
    let mut clean = PathBuf::new();
    for component in Path::new(&normalized).components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return Err(invalid("path traversal detected in zip archive")),
        }
    }
    Ok(clean)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn build_stored_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, content) in files {
            let offset = out.len() as u32;
            let name_bytes = name.as_bytes();
            let size = content.len() as u32;
            // Local file header
            out.extend_from_slice(b"PK\x03\x04");
            out.extend_from_slice(&20u16.to_le_bytes()); // version
            out.extend_from_slice(&0u16.to_le_bytes()); // flags
            out.extend_from_slice(&0u16.to_le_bytes()); // method = stored
            out.extend_from_slice(&0u16.to_le_bytes()); // mod time
            out.extend_from_slice(&0u16.to_le_bytes()); // mod date
            out.extend_from_slice(&0u32.to_le_bytes()); // crc (not checked by stored reader)
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&size.to_le_bytes());
            out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            out.extend_from_slice(&0u16.to_le_bytes());
            out.extend_from_slice(name_bytes);
            out.extend_from_slice(content);

            // Central directory header
            central.extend_from_slice(b"PK\x01\x02");
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&20u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&size.to_le_bytes());
            central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u16.to_le_bytes());
            central.extend_from_slice(&0u32.to_le_bytes());
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name_bytes);
        }
        let cd_offset = out.len() as u32;
        let cd_size = central.len() as u32;
        out.extend_from_slice(&central);
        // EOCD
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn sample_manifest(id: &str, version: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({
            "manifest_version": 1,
            "id": id,
            "name": "Demo",
            "version": version,
            "kind": "data",
            "entry": format!("plugin-{id}.exe"),
            "protocol": { "min": 1, "max": 1 }
        }))
        .unwrap()
    }

    #[test]
    fn bundled_salary_upgrades_without_resetting_config_or_reinstalling_after_removal() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("user");
        let bundle = temp.path().join("bundled-plugins");
        let active = temp.path().join("config.toml");
        let live = root.join("plugins/salary");
        fs::create_dir_all(&live).unwrap();
        fs::create_dir(&bundle).unwrap();
        fs::write(&active, "[salary]\nmonthly_pay = 10000\n").unwrap();
        let saved = br#"{"schema_version":1,"revision":5,"values":{"enabled":true,"monthly_pay":12000}}"#;
        fs::write(live.join("manifest.json"), sample_manifest("salary", "0.1.0")).unwrap();
        fs::write(live.join("plugin-salary.exe"), b"old").unwrap();
        fs::write(live.join("config.json"), saved).unwrap();
        let pack = |version| {
            let manifest = sample_manifest("salary", version);
            fs::write(bundle.join("salary.manifest.json"), &manifest).unwrap();
            fs::write(bundle.join("salary.zip"), build_stored_zip(&[
                ("manifest.json", &manifest),
                ("plugin-salary.exe", b"bundled"),
            ])).unwrap();
        };
        let apply = || crate::bundled::install_or_upgrade_salary(&root, &bundle, &active).unwrap();

        pack("0.1.1");
        apply();
        assert_eq!(fs::read(live.join("plugin-salary.exe")).unwrap(), b"bundled");
        assert_eq!(fs::read(live.join("config.json")).unwrap(), saved);
        pack("0.1.0");
        apply();
        let current: Manifest = serde_json::from_slice(&fs::read(live.join("manifest.json")).unwrap()).unwrap();
        assert_eq!(current.version, "0.1.1");

        uninstall_plugin_dir(&root, "salary").unwrap();
        apply();
        assert!(!live.exists());
    }

    #[test]
    fn bundled_plugin_installs_once_and_preserves_existing_settings() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("user");
        let bundle = temp.path().join("bundled-plugins");
        fs::create_dir(&bundle).unwrap();
        let active = temp.path().join("config.toml");
        fs::write(&active, "[weather]\ncity = 'Shanghai'\n").unwrap();
        let package = bundle.join("weather.zip");
        let pack = |version| {
            fs::write(&package, build_stored_zip(&[
                ("manifest.json", &sample_manifest("weather", version)),
                ("plugin-weather.exe", b"MZ"),
            ])).unwrap();
        };

        pack("0.1.0");
        crate::bundled::install(&root, &bundle, &active, "weather").unwrap();
        let installed = || crate::dev_config::load_installed_candidates(&root).unwrap();
        let entries = installed();
        let weather = &entries["weather"];
        assert_eq!(weather.manifest.version, "0.1.0");
        assert_eq!(weather.config().unwrap().values["city"], "Shanghai");

        pack("0.2.0");
        crate::bundled::install(&root, &bundle, &active, "weather").unwrap();
        assert_eq!(installed()["weather"].manifest.version, "0.1.0");

        assert_eq!(installed()["weather"].config().unwrap().values["city"], "Shanghai");
    }

    #[test]
    fn cover_member_has_a_separate_size_limit() {
        let zip = build_stored_zip(&[("manifest.json", b"{}"),("assets/cover.png", b"sample")]);
        assert_eq!(read_zip_member(&zip, "assets/cover.png", 6).unwrap(), b"sample");
        assert!(read_zip_member(&zip, "assets/cover.png", 5).is_err());
        assert!(read_zip_member(&zip, "assets/absent.png", 10).is_err());
        assert!(fetch_cover("file:///C:/other.png", "../bad").is_err());
    }

    #[test]
    fn rejects_install_when_sha256_mismatches() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let zip_bytes = build_stored_zip(&[
            ("manifest.json", &sample_manifest("demo", "0.1.0")),
            ("plugin-demo.exe", b"MZ-v1"),
        ]);
        let zip_file = root.join("demo-v0.1.0.zip");
        fs::write(&zip_file, &zip_bytes).unwrap();

        let entry = RegistryPlugin {
            id: "demo".into(),
            name: "Demo".into(),
            version: "0.1.0".into(),
            kind: "data".into(),
            min_host_version: "0.1.0".into(),
            download_url: zip_file.to_string_lossy().into_owned(),
            sha256: "0".repeat(64),
            ..Default::default()
        };
        let err = download_and_verify(root, &entry).unwrap_err();
        assert!(err.to_string().contains("SHA-256"));
    }

    #[test]
    fn startup_upgrade_preserves_recovery_files() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let live = root.join("plugins/startup");
        let staging = root.join("plugins/startup.new");
        fs::create_dir_all(live.join("backups")).unwrap();
        fs::create_dir_all(&staging).unwrap();
        let files = ["startup_queue.json", "startup_history.json", "startup_sound.bin", "startup_background.bin", "pending.json", "backups/latest_backup.json", "backups/emergency_restore.reg", "backups/startup_backup_01.json"];
        for file in files { fs::write(live.join(file), file).unwrap(); }
        atomic_swap(root, "startup", &staging, || Ok(())).unwrap();
        for file in files { assert_eq!(fs::read_to_string(live.join(file)).unwrap(), file); }
    }

    #[test]
    fn update_preserves_existing_config_json() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let live = root.join("plugins/demo");
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("manifest.json"), sample_manifest("demo", "0.1.0")).unwrap();
        fs::write(live.join("plugin-demo.exe"), b"MZ-v1").unwrap();
        fs::write(live.join("config.json"), r#"{"schema_version":1,"revision":3,"values":{"city":"Shanghai"}}"#).unwrap();

        let v2_zip_bytes = build_stored_zip(&[
            ("manifest.json", &sample_manifest("demo", "0.2.0")),
            ("plugin-demo.exe", b"MZ-v2"),
            ("config.json", b"SHOULD_BE_IGNORED"),
        ]);
        let v2_zip = root.join("demo-v0.2.0.zip");
        fs::write(&v2_zip, &v2_zip_bytes).unwrap();
        let entry = RegistryPlugin {
            id: "demo".into(),
            name: "Demo".into(),
            version: "0.2.0".into(),
            kind: "data".into(),
            min_host_version: "0.1.0".into(),
            download_url: v2_zip.to_string_lossy().into_owned(),
            sha256: sha256_hex(&v2_zip_bytes),
            ..Default::default()
        };

        let verified = download_and_verify(root, &entry).unwrap();
        let staging = stage_package(root, "demo", &verified).unwrap();
        atomic_swap(root, "demo", &staging, || Ok(())).unwrap();

        assert_eq!(fs::read(live.join("plugin-demo.exe")).unwrap(), b"MZ-v2");
        let preserved = fs::read_to_string(live.join("config.json")).unwrap();
        assert!(preserved.contains("Shanghai"));
        assert!(!root.join("plugins/demo.bak").exists());
    }

    #[test]
    fn local_package_uses_the_validated_manifest_id() {
        let temp = tempfile::tempdir().unwrap();
        let archive = temp.path().join("renamed-download.zip");
        fs::write(&archive, build_stored_zip(&[
            ("manifest.json", &sample_manifest("demo", "0.1.0")),
            ("plugin-demo.exe", b"MZ-v1"),
        ])).unwrap();
        let (id, staging) = stage_local_package(temp.path(), &archive).unwrap();
        assert_eq!(id, "demo");
        atomic_swap(temp.path(), &id, &staging, || Ok(())).unwrap();
        assert_eq!(fs::read(temp.path().join("plugins/demo/plugin-demo.exe")).unwrap(), b"MZ-v1");
        assert!(archive.is_file());
    }

    #[test]
    fn rollback_restores_previous_version_when_restart_fails() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let live = root.join("plugins/demo");
        fs::create_dir_all(&live).unwrap();
        fs::write(live.join("manifest.json"), sample_manifest("demo", "0.1.0")).unwrap();
        fs::write(live.join("plugin-demo.exe"), b"MZ-v1").unwrap();
        fs::write(live.join("config.json"), r#"{"keep":true}"#).unwrap();

        let v2_zip_bytes = build_stored_zip(&[
            ("manifest.json", &sample_manifest("demo", "0.2.0")),
            ("plugin-demo.exe", b"MZ-v2-broken"),
        ]);
        let v2_zip = root.join("demo-v0.2.0.zip");
        fs::write(&v2_zip, &v2_zip_bytes).unwrap();
        let staging = stage_package(root, "demo", &v2_zip).unwrap();

        let err = atomic_swap(root, "demo", &staging, || {
            Err(io::Error::other("simulated startup failure"))
        })
        .unwrap_err();
        assert!(err.to_string().contains("simulated startup failure"));
        assert_eq!(fs::read(live.join("plugin-demo.exe")).unwrap(), b"MZ-v1");
        assert_eq!(fs::read_to_string(live.join("config.json")).unwrap(), r#"{"keep":true}"#);
        assert!(!root.join("plugins/demo.bak").exists());
        assert!(!root.join("plugins/demo.new").exists());
    }

    #[test]
    fn fetches_local_registry_with_fallback_when_primary_is_missing() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("missing-registry.json");
        let fallback = temp.path().join("registry.json");
        let zip_bytes = b"dummy-zip";
        fs::write(
            &fallback,
            serde_json::to_vec(&json!({
                "registry_version": 1,
                "plugins": [{
                    "id": "weather",
                    "name": "天气",
                    "version": "0.1.0",
                    "kind": "data",
                    "min_host_version": "0.1.0",
                    "description": "Weather",
                    "download_url": "file:///C:/dummy.zip",
                    "fallback_url": "",
                    "sha256": sha256_hex(zip_bytes)
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        let index = fetch_registry(&[
            missing.to_string_lossy().into_owned(),
            format!("file:///{}", fallback.to_string_lossy().replace('\\', "/")),
        ])
        .unwrap();
        assert_eq!(index.plugins.len(), 1);
        assert_eq!(index.plugins[0].id, "weather");
    }

    #[test]
    fn scans_local_directory_for_zips_and_unpacked_manifests_keeping_highest_version() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();

        let salary_v1 = build_stored_zip(&[
            ("manifest.json", &sample_manifest("salary", "0.1.0")),
            ("plugin-salary.exe", b"MZ-v1"),
        ]);
        let salary_v2 = build_stored_zip(&[
            ("manifest.json", &sample_manifest("salary", "0.2.1")),
            ("plugin-salary.exe", b"MZ-v2"),
        ]);
        fs::write(dir.join("plugin-salary-0.1.0.zip"), &salary_v1).unwrap();
        fs::write(dir.join("plugin-salary-0.2.1.zip"), &salary_v2).unwrap();

        let notify_dir = dir.join("plugin-notify");
        fs::create_dir_all(&notify_dir).unwrap();
        fs::write(
            notify_dir.join("manifest.json"),
            sample_manifest("notify", "0.3.0"),
        )
        .unwrap();

        let quoted = format!("\"{}\"", dir.display());
        let index = fetch_registry(&[quoted]).unwrap();
        assert_eq!(index.plugins.len(), 2);

        let salary = index.plugins.iter().find(|p| p.id == "salary").unwrap();
        assert_eq!(salary.version, "0.2.1");
        assert_eq!(salary.sha256, sha256_hex(&salary_v2));
        assert!(salary.download_url.ends_with("plugin-salary-0.2.1.zip"));

        let notify = index.plugins.iter().find(|p| p.id == "notify").unwrap();
        assert_eq!(notify.version, "0.3.0");
        assert!(notify.download_url.is_empty());
    }

    #[test]
    fn orders_registry_and_package_urls_by_region() {
        let cn_sources = default_remote_registry_sources(true);
        assert_eq!(cn_sources[0], DEFAULT_GITEE_PRIMARY_REGISTRY);
        assert_eq!(cn_sources[1], DEFAULT_GITEE_MASTER_REGISTRY);
        assert_eq!(cn_sources[2], DEFAULT_PRIMARY_REGISTRY);
        assert_eq!(cn_sources[3], DEFAULT_FALLBACK_REGISTRY);

        let global_sources = default_remote_registry_sources(false);
        assert_eq!(global_sources[0], DEFAULT_PRIMARY_REGISTRY);
        assert_eq!(global_sources[1], DEFAULT_FALLBACK_REGISTRY);
        assert_eq!(global_sources[2], DEFAULT_GITEE_PRIMARY_REGISTRY);
        assert_eq!(global_sources[3], DEFAULT_GITEE_MASTER_REGISTRY);

        let gh = "https://github.com/a1755252380/Lumi-plugins/releases/latest/download/p.zip";
        let gt = "https://gitee.com/zhang-xiaonan/Lumi-plugins/releases/latest/download/p.zip";
        assert_eq!(order_package_urls(gh, gt, true), vec![gt, gh]);
        assert_eq!(order_package_urls(gh, gt, false), vec![gh, gt]);
        assert_eq!(order_package_urls(gt, gh, false), vec![gh, gt]);
        assert_eq!(order_package_urls(gh, "", true), vec![gh]);
    }
}
