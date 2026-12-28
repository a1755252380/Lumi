//! 离线 CTranslate2 模型管理器 + 活跃离线模型状态持久化
//! 跨盘安全安装事务流：
//!   download_dir()/<id>.zip.part -> SHA-256 校验 -> models_dir()/.staging-<id>/ (防路径穿越)
//!   -> 同卷原子重命名为 models_dir()/<id>/ -> 删除 download_dir() 临时包

use crate::config::OfflineModelId;
use crate::storage_paths::PluginDirs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct OfflineModelSpec {
    pub id: OfflineModelId,
    pub slug: &'static str,
    pub title: &'static str,
    pub size_label: &'static str,
    pub tier_label: &'static str,
    pub archive_bytes: u64,
    pub download_url: &'static str,
    pub sha256: &'static str,
    pub required_files: &'static [&'static str],
}

pub const MODEL_SPECS: &[OfflineModelSpec] = &[
    OfflineModelSpec {
        id: OfflineModelId::OpusMtInt8,
        slug: "opus-mt-ct2-int8",
        title: "Opus-MT (INT8) 轻量双向",
        size_label: "~142 MB",
        tier_label: "省空间 · 极速响应",
        archive_bytes: 149_000_000,
        download_url: "https://github.com/a1755252380/Lumi-plugins/releases/download/models-v1/opus-mt-ct2-int8.zip",
        sha256: "REPLACE_WITH_PUBLISHED_SHA256_OPUS_MT_INT8",
        required_files: &["zh-en/model.bin", "en-zh/model.bin"],
    },
    OfflineModelSpec {
        id: OfflineModelId::Nllb200600mInt8,
        slug: "nllb-200-600m-ct2-int8",
        title: "NLLB-200-600M (INT8) 高精",
        size_label: "~600 MB",
        tier_label: "高准确度 · 长难句推荐",
        archive_bytes: 629_000_000,
        download_url: "https://github.com/a1755252380/Lumi-plugins/releases/download/models-v1/nllb-200-600m-ct2-int8.zip",
        sha256: "REPLACE_WITH_PUBLISHED_SHA256_NLLB_200_600M_INT8",
        required_files: &["model.bin", "config.json"],
    },
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledModelMeta {
    pub slug: String,
    pub sha256: String,
    pub installed_unix_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct OfflineSelectionFile {
    active_model: OfflineModelId,
}

pub fn spec_for(id: OfflineModelId) -> Option<&'static OfflineModelSpec> {
    MODEL_SPECS.iter().find(|s| s.id == id)
}

pub fn model_dir(dirs: &PluginDirs, id: OfflineModelId) -> Option<PathBuf> {
    id.dir_name().map(|name| dirs.models_dir.join(name))
}

pub fn has_digest(spec: &OfflineModelSpec) -> bool {
    spec.sha256.len() == 64 && spec.sha256.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_installed(dirs: &PluginDirs, id: OfflineModelId) -> bool {
    let Some(spec) = spec_for(id) else {
        return false;
    };
    let Some(dir) = model_dir(dirs, id) else {
        return false;
    };
    if !dir.join("installed.json").is_file() {
        return false;
    }
    spec.required_files.iter().all(|rel| dir.join(rel).is_file())
}

/// 读取用户已选中的离线兜底模型；若该模型未下载则强制回落为 None
pub fn load_active_model(dirs: &PluginDirs) -> OfflineModelId {
    let path = dirs.data_dir.join("offline_state.json");
    let chosen = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<OfflineSelectionFile>(&b).ok())
        .map(|s| s.active_model)
        .unwrap_or(OfflineModelId::None);
    if chosen != OfflineModelId::None && is_installed(dirs, chosen) {
        chosen
    } else {
        OfflineModelId::None
    }
}

/// 持久化已选中的离线兜底模型（原子写入 data_dir()/offline_state.json）
pub fn save_active_model(dirs: &PluginDirs, id: OfflineModelId) -> io::Result<()> {
    let effective = if id != OfflineModelId::None && !is_installed(dirs, id) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "该离线模型尚未下载，请先下载后再启用",
        ));
    } else {
        id
    };
    let path = dirs.data_dir.join("offline_state.json");
    let tmp = dirs.data_dir.join("offline_state.json.tmp");
    let payload = serde_json::to_vec_pretty(&OfflineSelectionFile {
        active_model: effective,
    })
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    fs::write(&tmp, payload)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn delete_model(dirs: &PluginDirs, id: OfflineModelId) -> io::Result<()> {
    if let Some(dir) = model_dir(dirs, id) {
        if dir.exists() {
            fs::remove_dir_all(dir)?;
        }
    }
    if load_active_model(dirs) == id {
        let _ = save_active_model(dirs, OfflineModelId::None);
    }
    Ok(())
}

pub fn sanitize_zip_entry(rel: &str) -> io::Result<PathBuf> {
    let path = Path::new(rel);
    if path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "zip entry contains absolute path",
        ));
    }
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(seg) => clean.push(seg),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "zip entry attempts path traversal",
                ));
            }
        }
    }
    if clean.as_os_str().is_empty() {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "empty zip entry"));
    }
    Ok(clean)
}

#[cfg(windows)]
fn check_free_space(target_dir: &Path, required_bytes: u64) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows::core::PCWSTR;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;

    let wide: Vec<u16> = target_dir
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut free_avail: u64 = 0;
    unsafe {
        GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free_avail), None, None)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
    }
    if free_avail < required_bytes {
        return Err(io::Error::new(
            io::ErrorKind::Other,
            format!(
                "目标磁盘剩余空间不足：需要 {} MB，可用 {} MB",
                required_bytes / 1_048_576,
                free_avail / 1_048_576
            ),
        ));
    }
    Ok(())
}

#[cfg(not(windows))]
fn check_free_space(_target_dir: &Path, _required_bytes: u64) -> io::Result<()> {
    Ok(())
}

pub fn download_and_install(
    dirs: &PluginDirs,
    id: OfflineModelId,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(f32),
) -> io::Result<()> {
    let spec = spec_for(id).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "unknown model"))?;
    if !has_digest(spec) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "模型尚未提供校验值，暂不可下载"));
    }
    let required = (spec.archive_bytes as f64 * 1.5) as u64;
    check_free_space(&dirs.models_dir, required)?;

    let part_path = dirs.download_dir.join(format!("{}.zip.part", spec.slug));
    let staging_dir = dirs.models_dir.join(format!(".staging-{}", spec.slug));
    let final_dir = dirs.models_dir.join(spec.slug);

    let _ = fs::remove_file(&part_path);
    let _ = fs::remove_dir_all(&staging_dir);

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(std::time::Duration::from_secs(10))
        .build();

    let resp = agent
        .get(spec.download_url)
        .call()
        .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("下载模型失败: {e}")))?;

    let total = resp
        .header("Content-Length")
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(spec.archive_bytes);

    let mut reader = resp.into_reader();
    let mut out = File::create(&part_path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut downloaded: u64 = 0;

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(&part_path);
            return Err(io::Error::new(io::ErrorKind::Interrupted, "用户已取消下载"));
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        let pct = (downloaded as f32 / total.max(1) as f32).clamp(0.0, 0.92);
        on_progress(pct);
    }
    out.flush()?;
    drop(out);

    let actual_sha = hex::encode(hasher.finalize());
    if !actual_sha.eq_ignore_ascii_case(spec.sha256) {
        let _ = fs::remove_file(&part_path);
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "模型 SHA-256 校验失败，已自动清理临时文件",
        ));
    }

    fs::create_dir_all(&staging_dir)?;
    let zip_file = File::open(&part_path)?;
    let mut archive = zip::ZipArchive::new(zip_file)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("解压失败: {e}")))?;

    let max_uncompressed = spec.archive_bytes.saturating_mul(3);
    let mut total_unpacked: u64 = 0;

    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        if entry.is_symlink() {
            let _ = fs::remove_dir_all(&staging_dir);
            let _ = fs::remove_file(&part_path);
            return Err(io::Error::new(io::ErrorKind::InvalidData, "禁止符号链接条目"));
        }
        let rel = sanitize_zip_entry(entry.name())?;
        let dest = staging_dir.join(rel);
        if entry.is_dir() {
            fs::create_dir_all(&dest)?;
        } else {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut dest_file = File::create(&dest)?;
            let copied = io::copy(&mut entry, &mut dest_file)?;
            total_unpacked = total_unpacked.saturating_add(copied);
            if total_unpacked > max_uncompressed {
                let _ = fs::remove_dir_all(&staging_dir);
                let _ = fs::remove_file(&part_path);
                return Err(io::Error::new(io::ErrorKind::InvalidData, "解压体积超出安全上限"));
            }
        }
    }

    for req in spec.required_files {
        if !staging_dir.join(req).is_file() {
            let _ = fs::remove_dir_all(&staging_dir);
            let _ = fs::remove_file(&part_path);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("模型包缺少必需文件: {req}"),
            ));
        }
    }

    let meta = InstalledModelMeta {
        slug: spec.slug.to_string(),
        sha256: actual_sha,
        installed_unix_secs: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    fs::write(
        staging_dir.join("installed.json"),
        serde_json::to_vec_pretty(&meta).unwrap_or_default(),
    )?;

    if final_dir.exists() {
        fs::remove_dir_all(&final_dir)?;
    }
    fs::rename(&staging_dir, &final_dir)?;
    let _ = fs::remove_file(&part_path);
    on_progress(1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_zip_slip() {
        assert!(sanitize_zip_entry("../evil.dll").is_err());
        assert!(sanitize_zip_entry("/etc/passwd").is_err());
        assert!(sanitize_zip_entry("zh-en/model.bin").is_ok());
    }
}
