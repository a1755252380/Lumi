use std::{
    path::Path,
    time::{Duration, Instant},
};

use lumi_core::{
    config::{AppConfig, ConfigResult, DesktopWidgets},
    event::LumiEvent,
    settings_ipc::{SETTINGS_TITLE, UPDATE_DIALOG_TITLE},
};
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::KillTimer};

use super::window::{SETTINGS_SAVE_TIMER, set_timer};

pub const SAVE_DELAY: Duration = Duration::from_millis(250);

pub struct ConfigFile {
    pub persisted: AppConfig,
    pub pending: Option<Instant>,
}

impl ConfigFile {
    pub fn reload(&mut self, path: &Path) -> Option<LumiEvent> {
        match AppConfig::load(path) {
            Ok(config) => self.accept_external(config),
            Err(error) => {
                eprintln!("Unable to reload Lumi configuration: {error}");
                None
            }
        }
    }

    pub fn accept_external(&mut self, config: AppConfig) -> Option<LumiEvent> {
        if config == self.persisted {
            return None;
        }
        self.persisted = config.clone();
        self.pending = None;
        Some(LumiEvent::ConfigReloaded(Box::new(config)))
    }

    pub fn schedule(&mut self, host: HWND) -> bool {
        self.pending = Some(Instant::now() + SAVE_DELAY);
        if let Err(error) = set_timer(host, SETTINGS_SAVE_TIMER, SAVE_DELAY.as_millis() as u32) {
            eprintln!("Unable to schedule the settings save: {error}");
            return false;
        }
        true
    }

    pub fn flush(
        &mut self,
        host: HWND,
        path: &Path,
        config: &AppConfig,
    ) -> ConfigResult<Option<LumiEvent>> {
        let _ = unsafe { KillTimer(host, SETTINGS_SAVE_TIMER) };
        if self.pending.is_none() {
            return Ok(None);
        }
        config.save(path)?;
        self.persisted.clone_from(config);
        self.pending = None;
        Ok(None)
    }
}

pub fn open_config_directory(path: &Path) {
    if let Some(directory) = path.parent()
        && let Err(error) = std::process::Command::new("explorer.exe")
            .arg(directory)
            .spawn()
    {
        eprintln!("Unable to open the configuration directory: {error}");
    }
}

pub fn open_settings() {
    super::panels::open_panel(SETTINGS_TITLE, "--settings");
}

pub fn open_update_settings() {
    super::panels::open_panel(SETTINGS_TITLE, "--settings-update");
}

pub fn open_update_dialog() {
    super::panels::open_panel(UPDATE_DIALOG_TITLE, "--update-dialog");
}

// 桌面直接操作只拥有位置、大小和锁定状态，不允许旧的宿主快照覆盖浮窗或其他模块。
fn save_widget_geometry(
    path: &Path,
    old: &DesktopWidgets,
    next: &DesktopWidgets,
) -> ConfigResult<()> {
    let guard = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("widgets.lock"))?;
    guard.lock()?;
    let mut disk = AppConfig::load(path)?;
    let widgets = &mut disk.widgets;
    // 勾选与几何变化分别合并，旧列表变化时拒绝按过期下标写入。
    for i in 0..old.slot_count() {
        if i >= next.slot_count() || i >= widgets.slot_count() || old.kind(i) != widgets.kind(i) {
            return Err("组件列表已变化，请重新操作".into());
        }
        if old.kind(i) == 7 && next.kind(i) == 7 {
            let before = old.projected(i);
            let after = next.projected(i);
            if before.todos != after.todos {
                let current = if i == 7 { &mut widgets.todos } else {
                    &mut widgets.instances[i - lumi_core::desktop_layout::COUNT].todos
                };
                if *current != before.todos && *current != after.todos {
                    return Err("待办已在其他窗口修改".into());
                }
                current.clone_from(&after.todos);
            }
        }
        let (a, b) = (old.card(i), next.card(i));
        let c = widgets.card_mut(i);
        let moving = (a.center, &a.monitor) != (b.center, &b.monitor);
        let scaling = a.scale != b.scale || (i == 0 && old.clock_scale != next.clock_scale);
        if (moving || scaling) && c.locked && !a.locked {
            return Err("组件已被锁定".into());
        }
        if moving {
            if (c.center, &c.monitor) != (a.center, &a.monitor)
                && (c.center, &c.monitor) != (b.center, &b.monitor)
            {
                return Err("组件已在其他窗口移动".into());
            }
            c.center = b.center;
            c.monitor.clone_from(&b.monitor);
        }
        if a.locked != b.locked {
            c.locked = b.locked;
        }
        if scaling {
            let (prior, desired, value) = if i == 0 {
                (old.clock_scale, next.clock_scale, &mut widgets.clock_scale)
            } else {
                (a.scale, b.scale, &mut c.scale)
            };
            if *value != prior && *value != desired {
                return Err("组件大小已在其他窗口更改".into());
            }
            *value = desired;
        }
    }
    disk.save(path)
}

/// 单个后台写入任务，连续操作只保留下一次要写入的最终状态。
#[derive(Default)]
pub(crate) struct WidgetWrites {
    running: Option<std::thread::JoinHandle<bool>>,
    queued: Option<(DesktopWidgets, DesktopWidgets)>,
}

impl WidgetWrites {
    pub(crate) fn submit(
        &mut self,
        path: &Path,
        events: &super::EventSink,
        old: DesktopWidgets,
        next: DesktopWidgets,
    ) {
        if self.running.is_some() {
            if let Some((_, last)) = &mut self.queued {
                *last = next;
            } else {
                self.queued = Some((old, next));
            }
            return;
        }
        let path = path.to_owned();
        let sink = events.clone();
        self.running = Some(std::thread::spawn(move || {
            let saved = save_widget_geometry(&path, &old, &next).is_ok();
            sink.send(LumiEvent::ConfigChanged);
            saved
        }));
    }

    pub(crate) fn ready(&mut self, path: &Path, events: &super::EventSink) -> Result<bool, ()> {
        if self
            .running
            .as_ref()
            .is_some_and(|worker| !worker.is_finished())
        {
            return Ok(false);
        }
        if let Some(worker) = self.running.take()
            && !worker.join().unwrap_or(false)
        {
            self.queued = None;
            return Err(());
        }
        if let Some((old, next)) = self.queued.take() {
            self.submit(path, events, old, next);
            return Ok(false);
        }
        Ok(true)
    }

    pub(crate) fn finish(self, path: &Path) -> ConfigResult<()> {
        if let Some(worker) = self.running
            && !worker.join().unwrap_or(false)
        {
            return Err("组件布局未保存".into());
        }
        if let Some((old, next)) = self.queued {
            save_widget_geometry(path, &old, &next)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // D01 基线：几何写入不会提交待办正文。接入任务存储后另验内容写入路径。
    #[test]
    fn desktop_widgets_geometry_keeps_main_and_copy_todos_on_disk() {
        let dir = std::env::temp_dir().join(format!("lumi-todo-baseline-{}", std::process::id()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut config = AppConfig::default();
        config.widgets.todos = vec![lumi_core::desktop_layout::Todo {
            text: "交稿".into(),
            done: false,
            ..Default::default()
        }];
        let copy = config.widgets.duplicate(7).unwrap();
        config.save(&path).unwrap();
        let old = config.widgets;
        let mut next = old.clone();
        next.todos[0].done = true;
        assert!(!next.projected(copy).todos[0].done);
        save_widget_geometry(&path, &old, &next).unwrap();
        assert!(AppConfig::load(&path).unwrap().widgets.todos[0].done);

        let mut both = next.clone();
        both.instances[copy - lumi_core::desktop_layout::COUNT].todos[0].done = true;
        assert!(both.projected(copy).todos[0].done);
        assert!(both.projected(7).todos[0].done);
        save_widget_geometry(&path, &next, &both).unwrap();
        let reopened = AppConfig::load(&path).unwrap().widgets;
        assert_eq!(reopened.todos, both.todos);
        assert_eq!(reopened.projected(copy).todos, both.todos);
        // 目录由本用例独占创建，配置保存还会生成 Dock 子目录和锁文件。
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn desktop_widgets_save_merges_panel_changes_and_rejects_stale_moves() {
        let dir = std::env::temp_dir().join(format!("lumi-geometry-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        let mut config = AppConfig::default();
        let copy = config.widgets.duplicate(7).unwrap();
        let old = config.widgets.clone();
        let mut next = old.clone();
        next.cards[8].center = Some([500, 400]);
        next.card_mut(copy).center = Some([7654, 3210]);
        next.card_mut(copy).scale = 140;
        next.card_mut(copy).locked = true;
        config.widgets.card_mut(copy).opacity = 44;
        config.widgets.cards[8].opacity = 30;
        config.general.autostart = true;
        config.save(&path).unwrap();
        save_widget_geometry(&path, &old, &next).unwrap();
        let saved = AppConfig::load(&path).unwrap();
        assert_eq!(saved.widgets.card(copy).center, Some([7654, 3210]));
        assert_eq!(saved.widgets.card(copy).scale, 140);
        assert!(saved.widgets.card(copy).locked);
        assert_eq!(saved.widgets.card(copy).opacity, 44);
        assert_eq!(saved.widgets.cards[8].opacity, 30);
        assert_eq!(saved.widgets.cards[8].center, next.cards[8].center);
        assert!(saved.general.autostart);
        next.cards[8].center = Some([20, 20]);
        assert!(save_widget_geometry(&path, &old, &next).is_err());
        assert_eq!(AppConfig::load(&path).unwrap(), saved);
        std::fs::remove_file(path.with_extension("widgets.lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
