//! 固定模型仓库版本，逐文件验证 SHA-256，在模型目录内完成原子安装。

use crate::config::OfflineModelId;
use crate::storage_paths::PluginDirs;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub struct OfflineModelSpec {
    pub id: OfflineModelId,
    pub slug: &'static str,
    pub title: &'static str,
    pub size_label: &'static str,
    pub tier_label: &'static str,
    pub required_files: &'static [&'static str],
}

pub const MODEL_SPECS: &[OfflineModelSpec] = &[
    OfflineModelSpec {
        id: OfflineModelId::OpusMtInt8,
        slug: "opus-mt-ct2-int8",
        title: "Opus-MT (INT8) 轻量双向",
        size_label: "~156 MB",
        tier_label: "省空间 · 极速响应",
        required_files: &["zh-en/model.bin", "en-zh/model.bin"],
    },
    OfflineModelSpec {
        id: OfflineModelId::Nllb200600mInt8,
        slug: "nllb-200-600m-ct2-int8",
        title: "NLLB-200-600M (INT8) 高精",
        size_label: "~601 MB",
        tier_label: "高准确度 · 长难句推荐",
        required_files: &["model.bin", "config.json"],
    },
];

pub const RAPID_OCR_SLUG: &str = "rapidocr-ppocrv4";
pub const RAPID_OCR_TITLE: &str = "RapidOCR PP-OCRv4 (ONNX) 高精 OCR";
pub const RAPID_OCR_SIZE_LABEL: &str = "~15.6 MB";
pub const RAPID_OCR_TIER_LABEL: &str = "中英混排高精度 · 微信级效果";
pub const RAPID_OCR_REQUIRED_FILES: &[&str] = &[
    "ch_PP-OCRv4_det_infer.onnx",
    "ch_PP-OCRv4_rec_infer.onnx",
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

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct OcrSelectionFile {
    rapid_ocr_enabled: bool,
}

pub fn spec_for(id: OfflineModelId) -> Option<&'static OfflineModelSpec> {
    MODEL_SPECS.iter().find(|s| s.id == id)
}

pub fn model_dir(dirs: &PluginDirs, id: OfflineModelId) -> Option<PathBuf> {
    id.dir_name().map(|name| dirs.models_dir.join(name))
}

pub fn rapid_ocr_dir(dirs: &PluginDirs) -> PathBuf {
    dirs.models_dir.join(RAPID_OCR_SLUG)
}

fn is_slug_installed(dirs: &PluginDirs, slug: &str, required_files: &[&str]) -> bool {
    let dir = dirs.models_dir.join(slug);
    if !dir.join("installed.json").is_file() {
        return false;
    }
    required_files.iter().all(|rel| dir.join(rel).is_file())
}

pub fn is_rapid_ocr_installed(dirs: &PluginDirs) -> bool {
    is_slug_installed(dirs, RAPID_OCR_SLUG, RAPID_OCR_REQUIRED_FILES)
}

pub fn load_rapid_ocr_enabled(dirs: &PluginDirs) -> bool {
    let path = dirs.data_dir.join("ocr_state.json");
    let enabled = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice::<OcrSelectionFile>(&b).ok())
        .map(|s| s.rapid_ocr_enabled)
        .unwrap_or(false);
    enabled && is_rapid_ocr_installed(dirs)
}

pub fn save_rapid_ocr_enabled(dirs: &PluginDirs, enabled: bool) -> io::Result<()> {
    if enabled && !is_rapid_ocr_installed(dirs) {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "RapidOCR 模型尚未下载，请先下载后再启用",
        ));
    }
    let path = dirs.data_dir.join("ocr_state.json");
    let tmp = dirs.data_dir.join("ocr_state.json.tmp");
    let payload = serde_json::to_vec_pretty(&OcrSelectionFile {
        rapid_ocr_enabled: enabled,
    })
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    fs::write(&tmp, payload)?;
    fs::rename(&tmp, &path)?;
    Ok(())
}

pub fn delete_rapid_ocr(dirs: &PluginDirs) -> io::Result<()> {
    let dir = rapid_ocr_dir(dirs);
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    let _ = save_rapid_ocr_enabled(dirs, false);
    Ok(())
}

pub fn is_installed(dirs: &PluginDirs, id: OfflineModelId) -> bool {
    let Some(spec) = spec_for(id) else {
        return false;
    };
    is_slug_installed(dirs, spec.slug, spec.required_files)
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

#[derive(Deserialize)]
struct Repository {
    folder: String,
    base: String,
    files: Vec<ModelFile>,
}

#[derive(Deserialize)]
struct ModelFile {
    name: String,
    size: u64,
    sha256: String,
}

fn repositories_for_slug(slug: &str) -> io::Result<Vec<Repository>> {
    let mut catalog: std::collections::HashMap<String, Vec<Repository>> =
        serde_json::from_str(include_str!("model_files.json"))?;
    catalog
        .remove(slug)
        .ok_or_else(|| io::Error::other("缺少模型文件清单"))
}

fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::new(io::ErrorKind::Interrupted, "用户已取消下载"));
    }
    Ok(())
}

pub fn download_and_install(
    dirs: &PluginDirs,
    id: OfflineModelId,
    cancel: Arc<AtomicBool>,
    on_progress: impl FnMut(f32),
) -> io::Result<()> {
    let spec = spec_for(id).ok_or_else(|| io::Error::other("未知模型"))?;
    download_slug_and_install(dirs, spec.slug, spec.required_files, cancel, on_progress)
}

pub fn download_rapid_ocr(
    dirs: &PluginDirs,
    cancel: Arc<AtomicBool>,
    on_progress: impl FnMut(f32),
) -> io::Result<()> {
    download_slug_and_install(
        dirs,
        RAPID_OCR_SLUG,
        RAPID_OCR_REQUIRED_FILES,
        cancel,
        on_progress,
    )
}

fn download_slug_and_install(
    dirs: &PluginDirs,
    slug: &str,
    required_files: &[&str],
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(f32),
) -> io::Result<()> {
    let repos = repositories_for_slug(slug)?;
    let total: u64 = repos
        .iter()
        .flat_map(|repo| &repo.files)
        .map(|file| file.size)
        .sum();
    let target = dirs.models_dir.join(slug);
    if is_slug_installed(dirs, slug, required_files) {
        return Ok(());
    }
    if target.exists() {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("已有不完整模型，请先移走目录 {}", target.display()),
        ));
    }
    check_free_space(&dirs.models_dir, total + 6 * 1024 * 1024)?;
    let client = reqwest::blocking::Client::builder()
        .https_only(true)
        .connect_timeout(std::time::Duration::from_secs(15))
        .timeout(std::time::Duration::from_secs(1800))
        .build()
        .map_err(io::Error::other)?;
    // 临时目录和模型在同一卷，取消或校验失败时仅清理本次写入。
    let stage = tempfile::Builder::new()
        .prefix(".snap-")
        .tempdir_in(&dirs.models_dir)?;
    let mut downloaded = 0u64;
    let mut digest = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    for repo in repos {
        let folder = stage.path().join(repo.folder);
        fs::create_dir_all(&folder)?;
        for file in repo.files {
            check_cancel(&cancel)?;
            let mut response = client
                .get(format!("{}{}", repo.base, file.name))
                .send()
                .and_then(|r| r.error_for_status())
                .map_err(|e| {
                    io::Error::other(format!("{} 下载失败：{}", file.name, e.without_url()))
                })?;
            let mut output = File::create(folder.join(&file.name))?;
            let mut hash = Sha256::new();
            let mut size = 0u64;
            loop {
                check_cancel(&cancel)?;
                let n = response.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                size += n as u64;
                if size > file.size {
                    return Err(io::Error::other(format!("{} 超出清单大小", file.name)));
                }
                output.write_all(&buf[..n])?;
                hash.update(&buf[..n]);
                downloaded += n as u64;
                on_progress(0.99 * downloaded as f32 / total as f32);
            }
            let actual = hash.finalize();
            if size != file.size || hex::encode(actual) != file.sha256 {
                return Err(io::Error::other(format!(
                    "{} 文件长度或 SHA-256 校验失败",
                    file.name
                )));
            }
            digest.update(actual);
            // NLLB 共用一份分词表，ct2rs 按源语言和目标语言分别查找。
            if file.name == "sentencepiece.bpe.model" {
                drop(output);
                fs::rename(folder.join(file.name), folder.join("source.spm"))?;
                fs::copy(folder.join("source.spm"), folder.join("target.spm"))?;
            }
        }
    }
    let meta = InstalledModelMeta {
        slug: slug.to_string(),
        sha256: hex::encode(digest.finalize()),
        installed_unix_secs: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    fs::write(
        stage.path().join("installed.json"),
        serde_json::to_vec_pretty(&meta)?,
    )?;
    check_cancel(&cancel)?;
    fs::rename(stage.path(), target)?;
    on_progress(1.0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancellation_discards_staging() {
        let root = tempfile::tempdir().unwrap();
        let dirs = PluginDirs {
            data_dir: root.path().into(),
            cache_dir: root.path().into(),
            models_dir: root.path().into(),
        };
        let result = download_and_install(
            &dirs,
            OfflineModelId::OpusMtInt8,
            Arc::new(AtomicBool::new(true)),
            |_| {},
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::Interrupted);
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 0);
    }

    #[test]
    #[ignore = "联网下载两套完整模型，仅在手动验收时运行"]
    fn install_from_pinned_repositories() {
        let root = tempfile::tempdir().unwrap();
        let dirs = PluginDirs {
            data_dir: root.path().into(),
            cache_dir: root.path().into(),
            models_dir: root.path().into(),
        };
        for spec in MODEL_SPECS {
            download_and_install(&dirs, spec.id, Arc::new(AtomicBool::new(false)), |_| {}).unwrap();
            assert!(is_installed(&dirs, spec.id));
            eprintln!("{} installed", spec.slug);
        }
    }

    #[test]
    fn catalog_covers_both_translation_directions() {
        for spec in MODEL_SPECS {
            let repos = repositories_for_slug(spec.slug).unwrap();
            let folders: Vec<_> = repos.iter().map(|r| r.folder.as_str()).collect();
            if spec.id == OfflineModelId::OpusMtInt8 {
                assert_eq!(folders, ["en-zh", "zh-en"]);
            } else {
                assert_eq!(folders, [""]);
            }
            for repo in repos {
                assert!(repo.files.iter().any(|f| f.name == "model.bin"));
                for file in repo.files {
                    assert_eq!(hex::decode(file.sha256).unwrap().len(), 32);
                    assert!(file.size > 0);
                }
            }
        }
    }

    #[test]
    fn rapid_ocr_catalog_entry_is_valid() {
        let repos = repositories_for_slug(RAPID_OCR_SLUG).unwrap();
        assert_eq!(repos.len(), 1);
        for req in RAPID_OCR_REQUIRED_FILES {
            assert!(repos[0].files.iter().any(|f| f.name == *req));
        }
        for file in &repos[0].files {
            assert_eq!(hex::decode(&file.sha256).unwrap().len(), 32);
            assert!(file.size > 0);
        }
    }
}
