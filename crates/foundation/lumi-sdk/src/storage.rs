use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{OnceLock, atomic::{AtomicU64, Ordering}},
};

static DIRECTORY: OnceLock<PathBuf> = OnceLock::new();
static NEXT_FILE: AtomicU64 = AtomicU64::new(0);

pub fn initialize(directory: PathBuf) -> io::Result<()> {
    fs::create_dir_all(&directory)?;
    DIRECTORY.set(directory).map_err(|_| io::Error::other("plugin storage already initialized"))
}

pub fn data_dir() -> io::Result<PathBuf> {
    DIRECTORY.get().cloned().ok_or_else(|| io::Error::other("plugin storage not initialized"))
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
