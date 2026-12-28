use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{OnceLock, atomic::{AtomicU64, Ordering}},
};

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static DOWNLOAD_DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static CACHE_DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static MODELS_DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

pub fn initialize(directory: PathBuf) -> io::Result<()> {
    fs::create_dir_all(&directory)?;
    DIRECTORY.set(directory).map_err(|_| io::Error::other("plugin storage already initialized"))
}

/// 同时初始化数据、下载、缓存与模型目录（兼容仅传 `data_dir` 的旧宿主）。
pub fn initialize_paths(
    data_dir: PathBuf,
    download_dir: Option<PathBuf>,
    cache_dir: Option<PathBuf>,
    models_dir: Option<PathBuf>,
) -> io::Result<()> {
    initialize(data_dir)?;
    if let Some(dir) = download_dir {
        let _ = DOWNLOAD_DIRECTORY.set(dir);
    }
    if let Some(dir) = cache_dir {
        let _ = CACHE_DIRECTORY.set(dir);
    }
    if let Some(dir) = models_dir {
        let _ = MODELS_DIRECTORY.set(dir);
    }
    Ok(())
}

pub fn data_dir() -> io::Result<PathBuf> {
    DIRECTORY.get().cloned().ok_or_else(|| io::Error::other("plugin storage not initialized"))
}

pub fn download_dir() -> io::Result<PathBuf> {
    if let Some(dir) = DOWNLOAD_DIRECTORY.get() {
        return Ok(dir.clone());
    }
    Ok(data_dir()?.join("downloads"))
}

pub fn cache_dir() -> io::Result<PathBuf> {
    if let Some(dir) = CACHE_DIRECTORY.get() {
        return Ok(dir.clone());
    }
    Ok(data_dir()?.join("cache"))
}

pub fn models_dir() -> io::Result<PathBuf> {
    if let Some(dir) = MODELS_DIRECTORY.get() {
        return Ok(dir.clone());
    }
    Ok(download_dir()?.join("models"))
}

pub fn path() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("config.json"))
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!(
        "tmp-{}-{}", std::process::id(), NEXT_FILE.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(path.parent().ok_or_else(|| io::Error::other("no storage parent"))?)?;
    let mut file = OpenOptions::new().write(true).create_new(true).open(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    let result = written.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
