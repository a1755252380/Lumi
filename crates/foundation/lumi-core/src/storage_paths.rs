//! 统一存储路径解析与安全目录迁移。
//!
//! 将数据目录、下载目录、缓存目录和模型目录收口到同一套规则：
//! - 数据目录：固定由 `AppConfig::data_dir()` 决定（支持 `LUMI_DATA_DIR` 覆盖）。
//! - 下载目录：留空默认 `<data_dir>/downloads`。
//! - 缓存目录：留空默认 `<data_dir>/cache`。
//! - 模型目录：留空默认 `<download_dir>/models`（跟随下载目录迁移）。

use std::{
    fs,
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Deserialize;

use crate::config::{AppConfig, Storage};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageKind {
    Data,
    Download,
    Cache,
    Models,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedStoragePaths {
    pub data: PathBuf,
    pub download: PathBuf,
    pub cache: PathBuf,
    pub models: PathBuf,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DirStats {
    pub bytes: u64,
    pub files: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MigrateReport {
    pub copied_files: u64,
    pub copied_bytes: u64,
    pub skipped_files: u64,
    pub failed_files: u64,
    pub first_error: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct StorageOnly {
    #[serde(default)]
    storage: Storage,
}

#[derive(Debug)]
struct CachedStorage {
    config_path: PathBuf,
    modified: Option<SystemTime>,
    len: u64,
    storage: Storage,
}

static STORAGE_CACHE: Mutex<Option<CachedStorage>> = Mutex::new(None);

pub fn default_download_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("downloads")
}

pub fn default_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache")
}

pub fn default_models_dir(download_dir: &Path) -> PathBuf {
    download_dir.join("models")
}

fn normalize_custom_dir(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = PathBuf::from(trimmed);
    path.is_absolute().then_some(path)
}

pub fn resolve_storage_paths(data_dir: &Path, storage: &Storage) -> ResolvedStoragePaths {
    let download = normalize_custom_dir(&storage.download_dir)
        .unwrap_or_else(|| default_download_dir(data_dir));
    let cache =
        normalize_custom_dir(&storage.cache_dir).unwrap_or_else(|| default_cache_dir(data_dir));
    let models =
        normalize_custom_dir(&storage.models_dir).unwrap_or_else(|| default_models_dir(&download));
    ResolvedStoragePaths {
        data: data_dir.to_path_buf(),
        download,
        cache,
        models,
    }
}

/// 读取当前 `config.toml` 的 `[storage]` 节；按 `(路径, mtime, len)` 做轻量缓存，
/// 避免各模块频繁解析整份配置，同时保证多进程修改配置后即时生效。
pub fn current_storage_config() -> Storage {
    let data_dir = AppConfig::data_dir();
    let config_path = data_dir.join("config.toml");
    let meta = fs::metadata(&config_path).ok();
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);

    if let Ok(guard) = STORAGE_CACHE.lock()
        && let Some(cached) = guard.as_ref()
        && cached.config_path == config_path
        && cached.modified == modified
        && cached.len == len
    {
        return cached.storage.clone();
    }

    let storage = fs::read_to_string(&config_path)
        .ok()
        .and_then(|text| toml::from_str::<StorageOnly>(&text).ok())
        .map(|parsed| parsed.storage)
        .unwrap_or_default();

    if let Ok(mut guard) = STORAGE_CACHE.lock() {
        *guard = Some(CachedStorage {
            config_path,
            modified,
            len,
            storage: storage.clone(),
        });
    }
    storage
}

/// 主动失效存储路径缓存（保存配置后可调用）。
pub fn invalidate_storage_cache() {
    if let Ok(mut guard) = STORAGE_CACHE.lock() {
        *guard = None;
    }
}

pub fn resolved_current_paths() -> ResolvedStoragePaths {
    let data_dir = AppConfig::data_dir();
    let storage = current_storage_config();
    resolve_storage_paths(&data_dir, &storage)
}

/// 验证目录是否可创建且可写入。
pub fn probe_writable(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let probe = dir.join(format!(".lumi_write_probe_{}_{nanos}", std::process::id()));
    fs::write(&probe, b"ok")?;
    let _ = fs::remove_file(&probe);
    Ok(())
}

/// 递归统计目录占用字节数与文件数；目录不存在或不可读时返回已统计部分。
pub fn dir_stats(dir: &Path) -> DirStats {
    let mut stats = DirStats::default();
    if !dir.is_dir() {
        return stats;
    }
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                continue;
            }
            if file_type.is_dir() {
                stack.push(entry.path());
            } else if file_type.is_file()
                && let Ok(meta) = entry.metadata()
            {
                stats.files = stats.files.saturating_add(1);
                stats.bytes = stats.bytes.saturating_add(meta.len());
            }
        }
    }
    stats
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GB", b / GB)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MB", b / MB)
    } else if bytes >= 1024 {
        format!("{:.1} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

fn canonical_or_raw(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub fn same_directory(a: &Path, b: &Path) -> bool {
    let ca = canonical_or_raw(a);
    let cb = canonical_or_raw(b);
    #[cfg(windows)]
    {
        ca.to_string_lossy()
            .eq_ignore_ascii_case(&cb.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        ca == cb
    }
}

/// 安全的跨盘符目录迁移：复制 -> 校验文件大小 -> 成功后删除源文件。
/// 拒绝将目录迁移到自身或其子目录内；遇到占用/权限失败的文件会跳过并记录。
pub fn migrate_directory(src: &Path, dst: &Path) -> io::Result<MigrateReport> {
    if same_directory(src, dst) {
        return Ok(MigrateReport::default());
    }
    probe_writable(dst)?;

    let src_canon = canonical_or_raw(src);
    let dst_canon = canonical_or_raw(dst);
    #[cfg(windows)]
    let is_nested = dst_canon
        .to_string_lossy()
        .to_ascii_lowercase()
        .starts_with(&format!(
            "{}\\",
            src_canon
                .to_string_lossy()
                .to_ascii_lowercase()
                .trim_end_matches('\\')
        ));
    #[cfg(not(windows))]
    let is_nested = dst_canon.starts_with(&src_canon);
    if is_nested {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "目标目录不能位于原目录内部",
        ));
    }

    let mut report = MigrateReport::default();
    if !src.is_dir() {
        return Ok(report);
    }

    let mut dirs_to_visit = vec![src.to_path_buf()];
    let mut dirs_created_order = Vec::new();
    while let Some(current) = dirs_to_visit.pop() {
        dirs_created_order.push(current.clone());
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_symlink() {
                report.skipped_files = report.skipped_files.saturating_add(1);
                continue;
            }
            let entry_path = entry.path();
            let Ok(rel) = entry_path.strip_prefix(src) else {
                report.skipped_files = report.skipped_files.saturating_add(1);
                continue;
            };
            let target_path = dst.join(rel);
            if file_type.is_dir() {
                if let Err(err) = fs::create_dir_all(&target_path) {
                    report.failed_files = report.failed_files.saturating_add(1);
                    if report.first_error.is_none() {
                        report.first_error = Some(err.to_string());
                    }
                    continue;
                }
                dirs_to_visit.push(entry_path);
            } else if file_type.is_file() {
                if let Some(parent) = target_path.parent()
                    && let Err(err) = fs::create_dir_all(parent)
                {
                    report.failed_files = report.failed_files.saturating_add(1);
                    if report.first_error.is_none() {
                        report.first_error = Some(err.to_string());
                    }
                    continue;
                }
                let src_len = entry.metadata().map(|m| m.len()).unwrap_or(0);
                match fs::copy(&entry_path, &target_path) {
                    Ok(copied_len) => {
                        let dst_len = fs::metadata(&target_path).map(|m| m.len()).unwrap_or(0);
                        if dst_len == src_len && copied_len == src_len {
                            let _ = fs::remove_file(&entry_path);
                            report.copied_files = report.copied_files.saturating_add(1);
                            report.copied_bytes = report.copied_bytes.saturating_add(copied_len);
                        } else {
                            report.failed_files = report.failed_files.saturating_add(1);
                            if report.first_error.is_none() {
                                report.first_error = Some(format!(
                                    "校验失败: {} ({dst_len}/{src_len} bytes)",
                                    entry_path.display()
                                ));
                            }
                        }
                    }
                    Err(err) => {
                        report.failed_files = report.failed_files.saturating_add(1);
                        if report.first_error.is_none() {
                            report.first_error = Some(err.to_string());
                        }
                    }
                }
            }
        }
    }

    // 自底向上尝试清理已经为空的旧子目录；不强行删除根目录本身。
    for dir in dirs_created_order.into_iter().rev() {
        if dir != src {
            let _ = fs::remove_dir(&dir);
        }
    }

    Ok(report)
}

/// 清空目录内所有文件与子目录（保留目录本身），返回释放的字节数。
pub fn clear_directory_contents(dir: &Path) -> io::Result<u64> {
    if !dir.is_dir() {
        return Ok(0);
    }
    let mut freed = 0u64;
    for entry in fs::read_dir(dir)? {
        let Ok(entry) = entry else {
            continue;
        };
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            let stats = dir_stats(&path);
            if fs::remove_dir_all(&path).is_ok() {
                freed = freed.saturating_add(stats.bytes);
            }
        } else if ft.is_file() {
            let len = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if fs::remove_file(&path).is_ok() {
                freed = freed.saturating_add(len);
            }
        }
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_and_custom_paths() {
        let base = PathBuf::from(if cfg!(windows) {
            "C:\\lumi-test-data"
        } else {
            "/tmp/lumi-test-data"
        });
        let resolved = resolve_storage_paths(&base, &Storage::default());
        assert_eq!(resolved.data, base);
        assert_eq!(resolved.download, base.join("downloads"));
        assert_eq!(resolved.cache, base.join("cache"));
        assert_eq!(resolved.models, base.join("downloads").join("models"));

        let custom_dl = PathBuf::from(if cfg!(windows) {
            "D:\\LumiDownloads"
        } else {
            "/tmp/lumi-dl"
        });
        let storage = Storage {
            download_dir: custom_dl.to_string_lossy().into_owned(),
            cache_dir: String::new(),
            models_dir: String::new(),
        };
        let resolved = resolve_storage_paths(&base, &storage);
        assert_eq!(resolved.download, custom_dl);
        assert_eq!(resolved.models, custom_dl.join("models"));
        assert_eq!(resolved.cache, base.join("cache"));
    }

    #[test]
    fn migrates_files_and_rejects_nested_destination() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-storage-test-{}-{nanos}", std::process::id()));
        let src = root.join("src");
        let dst = root.join("dst");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("a.bin"), b"hello world").unwrap();
        fs::write(src.join("sub").join("b.json"), b"{}").unwrap();

        let err = migrate_directory(&src, &src.join("nested")).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);

        let report = migrate_directory(&src, &dst).unwrap();
        assert_eq!(report.copied_files, 2);
        assert_eq!(report.failed_files, 0);
        assert_eq!(fs::read(dst.join("a.bin")).unwrap(), b"hello world");
        assert_eq!(fs::read(dst.join("sub").join("b.json")).unwrap(), b"{}");
        assert!(!src.join("a.bin").exists());
        assert!(!src.join("sub").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn formats_byte_sizes_cleanly() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(2 * 1024 * 1024), "2.0 MB");
    }
}
