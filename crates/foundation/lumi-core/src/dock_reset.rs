//! 重置只覆盖默认栏，其他旧栏等主索引提交后再清理。进程中断时由下一次访问恢复。
use super::{AppConfig, ConfigResult, Dock};
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io;
use std::path::Path;

#[derive(Serialize, Deserialize)]
struct Journal {
    previous_main: Option<String>,
    obsolete: Vec<(String, std::time::SystemTime)>,
}

fn open_lock(path: &Path) -> io::Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_added_extension("dock-lock"))
}

/// 共享锁让普通访问沿用原并发方式。只有重置和恢复需要排他锁。
/// 首次只读访问不创建目录或锁文件，兼容已有只读配置。
pub(super) fn access(path: &Path, writing: bool) -> ConfigResult<Option<File>> {
    let lock = if writing {
        open_lock(path)?
    } else {
        match File::open(path.with_added_extension("dock-lock")) {
            Ok(file) => file,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                if !path.with_added_extension("dock-reset").try_exists()? {
                    return Ok(None);
                }
                open_lock(path)?
            }
            Err(e) => return Err(e.into()),
        }
    };
    lock.try_lock_shared()?;
    if path.with_added_extension("dock-reset").try_exists()? {
        lock.unlock()?;
        lock.try_lock()?;
        recover(path)?;
    }
    Ok(Some(lock))
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// pending 文件原子替换主索引是唯一提交点。回滚时先删除日志再删除 pending，
/// 避免回滚中途退出后将旧栏误判为可清理。
fn recover(path: &Path) -> ConfigResult<()> {
    let journal_path = path.with_added_extension("dock-reset");
    let pending = path.with_added_extension("dock-pending");
    let journal: Journal = match fs::read(&journal_path) {
        Ok(data) => serde_json::from_slice(&data)?,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    if pending.try_exists()? {
        let main = AppConfig::dock_bar_path(path, "main");
        match journal.previous_main {
            Some(original) => {
                if fs::read(&main).as_deref().ok() != Some(original.as_bytes()) {
                    AppConfig::atomic_write(&main, original.as_bytes())?;
                }
            }
            None => remove_if_present(&main)?,
        }
        fs::remove_file(journal_path)?;
        remove_if_present(&pending)?;
    } else {
        // 清理可能延迟到下次启动。已重新加入索引的栏必须保留。
        let active = AppConfig::parse(&AppConfig::read_to_string_retry(path)?)?.dock;
        let mut retry = false;
        for (id, modified) in journal.obsolete {
            if active.bar_ids.contains(&id) || active.bars.iter().any(|bar| bar.id == id) {
                continue;
            }
            let file = AppConfig::dock_bar_path(path, &id);
            // 若占用期间路径已被复用或手动改写，保留新内容。
            let cleanup = fs::metadata(&file).and_then(|meta| {
                if meta.modified()? == modified {
                    remove_if_present(&file)?;
                }
                Ok(())
            });
            if let Err(e) = cleanup
                && e.kind() != io::ErrorKind::NotFound
            {
                eprintln!("Dock reset cleanup deferred: {e}");
                retry = true;
            }
        }
        if !retry {
            remove_if_present(&journal_path)?;
        }
    }
    Ok(())
}

impl AppConfig {
    /// 仅重置当前索引拥有的栏。保留同目录其他文件和原有的 main 标识。
    pub fn reset_all_docks(&mut self, path: &Path) -> ConfigResult<()> {
        let lock = open_lock(path)?;
        lock.try_lock()?;
        recover(path)?;
        let journal_path = path.with_added_extension("dock-reset");
        if journal_path.try_exists()? {
            return Err("上次 Dock 重置的文件仍被占用，请稍后重试".into());
        }
        let current = Self::load_unlocked(path)?;
        if current != *self {
            return Err("配置已变更，请刷新后重试".into());
        }
        let main = Self::dock_bar_path(path, "main");
        let previous_main = match fs::read_to_string(&main) {
            Ok(data) if current.dock.bar_ids.iter().any(|id| id == "main") => Some(data),
            Ok(_) => return Err("默认 Dock 文件已被未登记的配置占用".into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
        };
        let mut obsolete = Vec::new();
        for bar in current.dock.bars {
            if bar.id == "main" {
                continue;
            }
            match fs::metadata(Self::dock_bar_path(path, &bar.id)) {
                Ok(meta) => obsolete.push((bar.id, meta.modified()?)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e.into()),
            }
        }
        let journal = Journal {
            previous_main,
            obsolete,
        };
        let mut next = self.clone();
        next.dock = Dock::default();
        let pending = path.with_added_extension("dock-pending");
        next.save_dock_index(&pending)?;
        if let Err(e) = Self::atomic_write(&journal_path, &serde_json::to_vec(&journal)?) {
            let _ = remove_if_present(&pending);
            return Err(e.into());
        }
        let commit = Self::write_dock_bar(path, &next.dock.bars[0])
            .and_then(|()| Ok(fs::rename(&pending, path)?));
        if let Err(e) = commit {
            recover(path)?;
            return Err(e);
        }
        self.dock = next.dock;
        if let Err(e) = recover(path) {
            eprintln!("Dock reset committed, cleanup deferred: {e}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tests::TestConfigDir;

    fn setup(name: &str) -> (TestConfigDir, std::path::PathBuf, AppConfig) {
        let dir = TestConfigDir::new(name);
        let path = dir.0.join("config.toml");
        let mut config = AppConfig::default();
        config.dock.bars[0].icon_size = 58.0;
        config.save(&path).unwrap();
        config.add_dock_bar(&path).unwrap();
        let loaded = AppConfig::load(&path).unwrap();
        (dir, path, loaded)
    }

    #[test]
    fn reset_preserves_unlisted_files_and_is_repeatable() {
        let (_dir, path, mut config) = setup("reset-success");
        let extra = AppConfig::dock_bar_path(&path, "notes");
        fs::write(&extra, "unrelated").unwrap();
        for _ in 0..2 {
            config.reset_all_docks(&path).unwrap();
            assert_eq!(config.dock, Dock::default());
            assert_eq!(AppConfig::load(&path).unwrap(), config);
            assert_eq!(fs::read_to_string(&extra).unwrap(), "unrelated");
            assert!(!AppConfig::dock_bar_path(&path, "dock-2").exists());
        }
    }

    #[test]
    fn interrupted_reset_recovers_on_load() {
        let (_dir, path, config) = setup("reset-recover");
        let main = AppConfig::dock_bar_path(&path, "main");
        let journal = Journal {
            previous_main: Some(fs::read_to_string(&main).unwrap()),
            obsolete: vec![],
        };
        fs::write(path.with_added_extension("dock-pending"), "staged").unwrap();
        fs::write(
            path.with_added_extension("dock-reset"),
            serde_json::to_vec(&journal).unwrap(),
        )
        .unwrap();
        AppConfig::write_dock_bar(&path, &Dock::default().bars[0]).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap(), config);
        assert!(!path.with_added_extension("dock-reset").exists());
    }

    #[test]
    fn reset_rejects_stale_snapshot_or_concurrent_writer() {
        let (_dir, path, mut config) = setup("reset-stale");
        let writer = access(&path, true).unwrap();
        assert!(config.reset_all_docks(&path).is_err());
        drop(writer);
        let mut newer = config.clone();
        newer.dock.enabled = false;
        newer.save(&path).unwrap();
        assert!(config.reset_all_docks(&path).is_err());
        assert_eq!(AppConfig::load(&path).unwrap(), newer);
    }

    #[test]
    fn legacy_inline_docks_can_be_reset() {
        let dir = TestConfigDir::new("reset-legacy");
        let path = dir.0.join("config.toml");
        fs::write(&path, "[[dock.bars]]\nid='legacy'").unwrap();
        let mut config = AppConfig::load(&path).unwrap();
        config.reset_all_docks(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().dock, Dock::default());
    }

    #[cfg(windows)]
    fn deny_replace(path: &Path) -> File {
        use std::os::windows::fs::OpenOptionsExt;
        File::options().read(true).share_mode(1).open(path).unwrap()
    }

    #[cfg(windows)]
    #[test]
    fn locked_index_preserves_every_original_byte() {
        let (_dir, path, mut config) = setup("reset-locked");
        let files = [
            path.clone(),
            AppConfig::dock_bar_path(&path, "main"),
            AppConfig::dock_bar_path(&path, "dock-2"),
        ];
        let before = files.each_ref().map(|file| fs::read(file).unwrap());
        let old = config.clone();
        let lock = deny_replace(&path);
        assert!(config.reset_all_docks(&path).is_err());
        drop(lock);
        assert_eq!(files.each_ref().map(|file| fs::read(file).unwrap()), before);
        assert_eq!(config, old);
        assert_eq!(AppConfig::load(&path).unwrap(), old);
        config.reset_all_docks(&path).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn locked_obsolete_bar_is_cleaned_after_commit() {
        let (_dir, path, mut config) = setup("reset-cleanup");
        let second = AppConfig::dock_bar_path(&path, "dock-2");
        let lock = deny_replace(&second);
        config.reset_all_docks(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().dock, Dock::default());
        assert!(second.exists());
        drop(lock);
        assert_eq!(AppConfig::load(&path).unwrap(), config);
        assert!(!second.exists());
        assert!(!path.with_added_extension("dock-reset").exists());
    }
}
