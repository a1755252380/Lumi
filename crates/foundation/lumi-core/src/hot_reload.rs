use std::{path::Path, time::Duration};

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};

use crate::event::LumiEvent;

pub const DEBOUNCE: Duration = Duration::from_millis(200);

/// Watch the parent so an editor can replace the file with an atomic rename.
pub fn watch(
    path: &Path,
    mut send: impl FnMut(LumiEvent) + Send + 'static,
) -> notify::Result<RecommendedWatcher> {
    let path = path.to_owned();
    let parent = path
        .parent()
        .expect("configuration must have a parent directory")
        .to_owned();
    let docks = parent.join("docks");
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && !matches!(event.kind, EventKind::Access(_))
            && (event.need_rescan()
                || event.paths.iter().any(|changed| {
                    changed == &path
                        || changed == &docks
                        || (changed.parent() == Some(docks.as_path())
                            && changed
                                .extension()
                                .is_some_and(|extension| extension == "toml"))
                }))
        {
            send(LumiEvent::ConfigChanged);
        }
    })?;
    watcher.watch(&parent, RecursiveMode::Recursive)?;
    Ok(watcher)
}

#[cfg(test)]
mod tests {
    use std::{fs, sync::mpsc, time::Instant};

    use crate::config::AppConfig;

    use super::*;

    #[test]
    fn watches_atomic_changes_to_dock_files_and_the_config_index() {
        let root =
            std::env::temp_dir().join(format!("lumi-watch-docks-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let result = std::panic::catch_unwind(|| {
            let path = root.join("config.toml");
            let mut config = AppConfig::default();
            config.save(&path).unwrap();
            let (tx, rx) = mpsc::channel();
            let _watcher = watch(&path, move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
            let await_reload = |expected: &AppConfig| {
                let deadline = Instant::now() + Duration::from_secs(5);
                loop {
                    assert!(matches!(
                        rx.recv_timeout(deadline.saturating_duration_since(Instant::now())),
                        Ok(LumiEvent::ConfigChanged)
                    ));
                    if AppConfig::load(&path).is_ok_and(|config| &config == expected) {
                        break;
                    }
                }
            };

            config.dock.bars[0].position = Some([60.0, 90.0]);
            AppConfig::save_dock_bar(&path, &config.dock.bars[0]).unwrap();
            await_reload(&config);

            // Use a fresh watcher to ensure a companion file event from the first
            // atomic rename cannot satisfy the assertion for the root config.
            drop(_watcher);
            let (tx, rx) = mpsc::channel();
            let _watcher = watch(&path, move |event| {
                let _ = tx.send(event);
            })
            .unwrap();
            config.dock.enabled = false;
            config.save(&path).unwrap();
            assert!(matches!(
                rx.recv_timeout(Duration::from_secs(5)),
                Ok(LumiEvent::ConfigChanged)
            ));
            assert_eq!(AppConfig::load(&path).unwrap(), config);
        });
        fs::remove_dir_all(&root).unwrap();
        if let Err(error) = result {
            std::panic::resume_unwind(error);
        }
    }
}
