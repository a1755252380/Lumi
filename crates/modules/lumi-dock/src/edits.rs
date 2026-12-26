//! 右键编辑复用 Dock 容器和单栏配置文件。跨栏先写目标，确保意外退出时仍有副本。
use super::*;
use lumi_core::config::DockPlacement;
use std::sync::mpsc;

pub(super) const EDIT_READY: u32 = WM_APP + 137;
pub(super) type Pending = mpsc::Receiver<std::result::Result<Vec<DockBarConfig>, String>>;

fn save(
    path: &Path,
    changes: &[(DockBarConfig, DockBarConfig)],
) -> std::result::Result<(), String> {
    let disk = AppConfig::load(path).map_err(|e| e.to_string())?;
    if changes
        .iter()
        .any(|(before, _)| !disk.dock.bars.contains(before))
    {
        return Err("Dock 配置已更新，已取消本次编辑".into());
    }
    for (index, (_, after)) in changes.iter().enumerate() {
        if let Err(error) = AppConfig::save_dock_bar(path, after) {
            for (before, written) in changes[..index].iter().rev() {
                let current = AppConfig::load(path).map_err(|e| e.to_string())?;
                if current.dock.bars.contains(written) {
                    AppConfig::save_dock_bar(path, before).map_err(|e| e.to_string())?;
                }
            }
            return Err(error.to_string());
        }
    }
    Ok(())
}

fn transfer(
    source: &DockBarConfig,
    from: usize,
    index: usize,
    target: &DockBarConfig,
    to: usize,
    slot: usize,
) -> Option<Vec<DockBarConfig>> {
    if source.locked || target.locked || source.id == target.id {
        return None;
    }
    let mut dst = target.clone();
    let mut src = source.clone();
    let DockItemConfig::App { target, label } = src.containers.get(from)?.items.get(index)? else {
        return None;
    };
    let group = dst.containers.get_mut(to)?;
    if !group.pin_with_label(target.clone(), label.clone()) {
        return None;
    }
    let item = group.items.pop()?;
    group.items.insert(slot.min(group.items.len()), item);
    src.containers[from].items.remove(index);
    prune_empty_group(&mut src, from);
    Some(vec![dst, src])
}

/// 将桌面联动等非固定来源的应用直接固定到目标 Dock 的指定分组槽位，不删除桌面原文件。
fn pin_to_bar(
    target: &DockBarConfig,
    to: usize,
    slot: usize,
    app_target: String,
) -> Option<Vec<DockBarConfig>> {
    if target.locked {
        return None;
    }
    let mut dst = target.clone();
    let group = dst.containers.get_mut(to)?;
    if !group.pin(app_target) {
        return None;
    }
    let item = group.items.pop()?;
    group.items.insert(slot.min(group.items.len()), item);
    Some(vec![dst])
}

fn group_item(bar: &mut DockBarConfig, from: usize, item: usize, to: usize) {
    if to == bar.containers.len() {
        let mut group = bar.containers[from].clone();
        let mut n = 1;
        while bar.containers.iter().any(|c| c.id == format!("group-{n}")) {
            n += 1;
        }
        group.id = format!("group-{n}");
        group.items.clear();
        group.columns = None;
        group.slot_count = None;
        group.rows = 1;
        bar.containers.push(group);
    }
    let end = bar.containers[to].items.len();
    move_item(bar, from, item, to, end);
    prune_empty_group(bar, from);
}

fn prune_empty_group(bar: &mut DockBarConfig, from: usize) {
    if bar.containers.len() > 1
        && bar.containers[from].items.is_empty()
        && bar.containers[from].id.starts_with("group-")
    {
        bar.containers.remove(from);
    }
}

fn restore(bar: &mut DockBarConfig, slot: usize) {
    let placement = &bar.placements[slot];
    bar.edge = placement.edge;
    bar.edge_align = placement.align;
    bar.position = placement.position;
    bar.offset = placement.offset;
    bar.icon_size = placement.icon_size;
}

impl Runtime {
    pub(super) fn submit(&mut self, path: &Path, updates: Vec<DockBarConfig>) {
        if self.pending_edit.is_some() || self.bars.iter().any(|b| b.drag.is_some()) {
            return;
        }
        let mut changes = Vec::new();
        for updated in &updates {
            let Some(bar) = self.bars.iter().find(|b| b.config.id == updated.id) else {
                return;
            };
            if &bar.config != updated {
                changes.push((bar.config.clone(), updated.clone()));
            }
        }
        if changes.is_empty() {
            return;
        }
        let path = path.to_owned();
        let host = self.host.0 as usize;
        let (tx, rx) = mpsc::channel();
        match std::thread::Builder::new()
            .name("dock-save".into())
            .spawn(move || {
                let result = save(&path, &changes).map(|_| updates);
                if tx.send(result).is_ok() {
                    // SAFETY: 消息不携带指针，宿主销毁时接收端随 Runtime 释放。
                    unsafe {
                        let _ =
                            PostMessageW(HWND(host as *mut _), EDIT_READY, WPARAM(0), LPARAM(0));
                    }
                }
            }) {
            Ok(_) => self.pending_edit = Some(rx),
            Err(e) => eprintln!("Dock 编辑线程启动失败：{e}"),
        }
    }

    pub(super) fn complete_edit(&mut self) -> Result<()> {
        let Some(rx) = &self.pending_edit else {
            return Ok(());
        };
        let result = match rx.try_recv() {
            Ok(value) => value,
            Err(mpsc::TryRecvError::Empty) => return Ok(()),
            Err(_) => Err("编辑线程已停止".into()),
        };
        self.pending_edit = None;
        match result {
            Ok(updates) => {
                let removed = updates.len() == 1
                    && self.bars.iter().any(|bar| {
                        let count = |b: &DockBarConfig| {
                            b.containers.iter().map(|c| c.items.len()).sum::<usize>()
                        };
                        bar.config.id == updates[0].id && count(&bar.config) > count(&updates[0])
                    });
                for bar in &mut self.bars {
                    if let Some(updated) = updates.iter().find(|u| u.id == bar.config.id) {
                        let layout_unchanged = bar.config.edge == updated.edge
                            && bar.config.monitor == updated.monitor
                            && bar.config.monitor_device_id == updated.monitor_device_id
                            && (bar.config.icon_size - updated.icon_size).abs() < f32::EPSILON;
                        if layout_unchanged {
                            bar.apply_items_update(updated.clone())?;
                        } else {
                            if let Some(monitor) = choose_monitor(&self.displays, updated) {
                                bar.monitor = monitor.clone();
                            }
                            bar.reset_edge_reveal();
                            bar.config.clone_from(updated);
                            bar.rebuild();
                            bar.reposition()?;
                        }
                    }
                }
                if removed {
                    crate::sounds::removed();
                }
                self.saved_bars.extend(updates);
                self.refresh_pin_services()?;
                self.update_visibility()?;
            }
            Err(e) => eprintln!("Dock 编辑失败：{e}"),
        }
        Ok(())
    }

    pub(super) fn cross_drop(&mut self, path: &Path, hwnd: HWND, screen: POINT) -> Result<bool> {
        let Some(source) = self.bar(hwnd) else {
            return Ok(false);
        };
        let Some(Drag {
            kind: DragKind::Item {
                container, index, ..
            },
            active: true,
            ..
        }) = &source.drag
        else {
            return Ok(false);
        };
        let Some((dest, slot)) = self
            .bars
            .iter()
            .filter(|b| b.window.hwnd() != hwnd)
            .find_map(|b| Some((b, b.insertion_at(screen)?)))
        else {
            return Ok(false);
        };
        let changes = if let Some(synced_target) = source.synced_item_target(*container, *index) {
            pin_to_bar(
                &dest.config,
                slot.container,
                slot.index,
                synced_target.to_owned(),
            )
        } else {
            transfer(
                &source.config,
                *container,
                *index,
                &dest.config,
                slot.container,
                slot.index,
            )
        };
        if let Some(changes) = changes {
            if let Some(source) = self.bar_mut(hwnd) {
                source.drag = None;
                source.dirty = true;
            }
            self.clear_cross_drag();
            self.submit(path, changes);
        } else {
            if let Some(source) = self.bar_mut(hwnd) {
                source.cancel_drag()?;
            }
            self.clear_cross_drag();
        }
        self.update_visibility()?;
        Ok(true)
    }

    pub(super) fn edit_menu(
        &mut self,
        path: &Path,
        hwnd: HWND,
        screen: POINT,
        container: usize,
        item: Option<usize>,
    ) -> Result<()> {
        let bar = self.bar(hwnd).unwrap();
        if let Some(index) = item
            && let Some(synced_target) = bar.synced_item_target(container, index).map(str::to_owned)
        {
            let bar_id = bar.config.id.clone();
            let pin_dest = self
                .bars
                .iter()
                .find(|other| {
                    other.config.id != bar_id
                        && !other.config.locked
                        && !other.has_desktop_sync()
                        && !other.config.containers.is_empty()
                })
                .map(|other| other.config.clone());
            let mut entries = vec![
                (201usize, "打开".to_owned()),
                (202, "打开所在位置".to_owned()),
            ];
            if pin_dest.is_some() && self.pending_edit.is_none() {
                entries.push((203, "固定到主 Dock".to_owned()));
            }
            entries.push((204, "从 Dock 隐藏".to_owned()));
            entries.push((205, "移入回收站".to_owned()));
            let action = shell::menu(
                hwnd,
                screen,
                &entries
                    .iter()
                    .map(|(i, v)| (*i, v.as_str()))
                    .collect::<Vec<_>>(),
            ) as usize;
            match action {
                201 => {
                    self.bar_mut(hwnd)
                        .unwrap()
                        .animate_launch(screen, container, index);
                    shell::launch_app(&synced_target);
                }
                202 => shell::open_location(hwnd, &synced_target),
                203 => {
                    if let Some(mut dest) = pin_dest
                        && dest.containers[0].pin(synced_target)
                    {
                        self.submit(path, vec![dest]);
                    }
                }
                204 => {
                    self.hide_desktop_synced_item(path, &bar_id, &synced_target)?;
                }
                205 => {
                    if desktop_sync::move_to_recycle_bin(&synced_target)
                        && let Some(watcher) = &self.desktop_watcher
                    {
                        watcher.trigger_refresh();
                    }
                }
                _ => {}
            }
            return Ok(());
        }
        let is_desktop_sync_bar = bar.has_desktop_sync();
        let mut updated = bar.config.clone();
        let mut entries = Vec::<(usize, String)>::new();
        let mut windows = Vec::new();
        if let Some(index) = item {
            let app = &bar.layout.containers[container].items[index];
            if let Some(id) = &app.identity {
                for window in self.windows.iter().filter(|w| id.matches(w)) {
                    if let Some(label) = window.menu_title(windows.len()) {
                        entries.push((1000 + windows.len(), label));
                        windows.push(window);
                    }
                }
            }
            entries.extend([(2, "打开文件位置".into()), (3, "启动新实例".into())]);
            if !updated.locked && self.pending_edit.is_none() {
                entries.push((1, "取消固定".into()));
                if updated.containers[container].items.len() > 1 {
                    entries.push((5, "移至新分组".into()));
                }
                if self
                    .bars
                    .iter()
                    .any(|b| b.config.id != updated.id && !b.config.locked)
                {
                    entries.push((15, "移至其他 Dock…".into()));
                }
                if updated.containers.len() > 1 {
                    entries.push((6, "移至已有分组…".into()));
                }
            }
        } else if !updated.locked && self.pending_edit.is_none() {
            entries.extend([(7, "添加「我的电脑」".into()), (8, "添加「回收站」".into())]);
            if updated.containers.len() > 1 {
                entries.push((9, "合并到其他分组…".into()));
            }
        }
        if item.is_none() && is_desktop_sync_bar {
            entries.extend([
                (210, "立即刷新桌面".into()),
                (211, "恢复已隐藏的桌面项".into()),
                (212, "将当前桌面设为新基线".into()),
            ]);
        }
        if self.pending_edit.is_none() {
            if !updated.locked {
                entries.push((4, "按名称排序".into()));
                if choose_monitor(
                    &self.displays,
                    &DockBarConfig {
                        fallback_primary: false,
                        ..updated.clone()
                    },
                )
                .is_some()
                {
                    entries.push((11, "布局场景…".into()));
                    if updated.edge == DockEdge::Floating {
                        entries.push((14, "贴靠最近边缘".into()));
                    }
                }
                if !self.undo.is_empty() && self.undo.iter().any(|b| b.id == updated.id) {
                    entries.push((12, "撤销上次编辑".into()));
                }
            }
            entries.push((
                10,
                if updated.locked {
                    "解锁布局"
                } else {
                    "锁定布局"
                }
                .into(),
            ));
            if updated.monitor_device_id.is_some() {
                entries.push((
                    13,
                    if updated.fallback_primary {
                        "断屏时暂停显示"
                    } else {
                        "断屏时临时移至主屏"
                    }
                    .into(),
                ));
            }
        }
        let select = |rows: &[(usize, String)]| {
            shell::menu(
                hwnd,
                screen,
                &rows
                    .iter()
                    .map(|(i, v)| (*i, v.as_str()))
                    .collect::<Vec<_>>(),
            ) as usize
        };
        let action = select(&entries);
        if action >= 1000 {
            if let Some(window) = windows.get(action - 1000) {
                window.focus(false);
            }
            return Ok(());
        }
        let target = item.and_then(|i| match &updated.containers[container].items[i] {
            DockItemConfig::App { target, .. } => Some(target.clone()),
            _ => None,
        });
        if action == 2 || action == 3 {
            if let Some(target) = target {
                if action == 2 {
                    shell::open_location(hwnd, &target)
                } else {
                    self.bar_mut(hwnd)
                        .unwrap()
                        .animate_launch(screen, container, item.unwrap());
                    shell::launch_app(&target);
                }
            }
            return Ok(());
        }
        if self.pending_edit.is_some() {
            return Ok(());
        }
        match action {
            1 => {
                updated.containers[container].items.remove(item.unwrap());
                prune_empty_group(&mut updated, container);
            }
            4 => return self.sort_pins(path, hwnd, container),
            5 => {
                let end = updated.containers.len();
                group_item(&mut updated, container, item.unwrap(), end);
            }
            6 | 9 => {
                let choices = updated
                    .containers
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != container)
                    .map(|(i, g)| (i + 1, format!("分组 {}（{} 项）", i + 1, g.items.len())))
                    .collect::<Vec<_>>();
                let Some(to) = select(&choices).checked_sub(1) else {
                    return Ok(());
                };
                if let Some(i) = item {
                    group_item(&mut updated, container, i, to);
                } else {
                    let items = updated.containers[container].items.clone();
                    for entry in items {
                        if let DockItemConfig::App { target, label } = entry {
                            if !updated.containers[to].pin_with_label(target, label) {
                                return Ok(());
                            }
                        } else {
                            updated.containers[to].items.push(entry);
                        }
                    }
                    updated.containers.remove(container);
                }
            }
            7 | 8 => {
                updated.containers[container].pin(
                    if action == 7 {
                        "shell:MyComputerFolder"
                    } else {
                        "shell:RecycleBinFolder"
                    }
                    .into(),
                );
            }
            10 => updated.locked = !updated.locked,
            11 => {
                let mut choices = vec![];
                for (i, place) in updated.placements.iter().enumerate() {
                    choices.push((
                        i + 1,
                        format!("应用布局 {}（{} 像素）", i + 1, place.icon_size),
                    ));
                    choices.push((i + 11, format!("用当前位置和大小更新布局 {}", i + 1)));
                    choices.push((i + 21, format!("删除布局 {}", i + 1)));
                }
                if updated.placements.len() < 3 {
                    choices.push((20, "保存当前布局".into()));
                }
                match select(&choices) {
                    i @ 1..=3 => restore(&mut updated, i - 1),
                    i @ 11..=13 => updated.placements[i - 11] = DockPlacement::from(&updated),
                    i @ 21..=23 => {
                        updated.placements.remove(i - 21);
                    }
                    20 => updated.placements.push(DockPlacement::from(&updated)),
                    _ => return Ok(()),
                }
            }
            12 => {
                self.submit(path, self.undo.clone());
                return Ok(());
            }
            15 => {
                let mut choices = Vec::new();
                let mut destinations = Vec::new();
                for other in &self.bars {
                    if other.config.id == updated.id || other.config.locked {
                        continue;
                    }
                    for (i, group) in other.config.containers.iter().enumerate() {
                        if group.items.iter().any(|entry| {
                            matches!(entry, DockItemConfig::App {target: existing, ..}
                            if target.as_ref().is_some_and(|t| existing.eq_ignore_ascii_case(t)))
                        }) {
                            continue;
                        }
                        destinations.push((&other.config, i, group.items.len()));
                        choices.push((
                            destinations.len(),
                            format!(
                                "{} · 分组 {}（{} 项）",
                                other.config.id.replace('&', "&&"),
                                i + 1,
                                group.items.len()
                            ),
                        ));
                    }
                }
                if choices.is_empty() {
                    return Ok(());
                }
                let Some(i) = select(&choices).checked_sub(1) else {
                    return Ok(());
                };
                let (dest, group, end) = destinations[i];
                if let Some(changes) =
                    transfer(&updated, container, item.unwrap(), dest, group, end)
                {
                    self.submit(path, changes);
                }
                return Ok(());
            }
            13 => updated.fallback_primary = !updated.fallback_primary,
            14 => {
                updated.edge = nearest_edge(bar.bounds, bar.monitor.work, i32::MAX);
                updated.edge_align = edge_alignment(updated.edge, bar.bounds, bar.monitor.work);
            }
            210 => {
                if let Some(watcher) = &self.desktop_watcher {
                    watcher.trigger_refresh();
                }
                return Ok(());
            }
            211 => {
                let bar_id = updated.id.clone();
                return self.restore_desktop_synced_ignored(path, &bar_id);
            }
            212 => {
                let bar_id = updated.id.clone();
                return self.reset_desktop_synced_baseline(path, &bar_id);
            }
            _ => return Ok(()),
        }
        self.submit(path, vec![updated]);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (DockBarConfig, DockBarConfig) {
        let mut first = DockBarConfig::default();
        first.containers[0].pin_with_label("a.exe".into(), "Alpha".into());
        first.containers[0].pin("b.exe".into());
        let second = DockBarConfig {
            id: "second".into(),
            ..Default::default()
        };
        (first, second)
    }

    #[test]
    fn effective_config_keeps_persisted_config_clean() {
        let (persisted, _) = fixture();
        let synced = vec![DockItemConfig::App {
            target: r"C:\Users\Demo\Desktop\Fresh.lnk".into(),
            label: String::new(),
        }];
        let effective = merge_effective_config(&persisted, &synced);
        assert_eq!(persisted.containers[0].items.len(), 2);
        assert_eq!(effective.containers[0].items.len(), 3);
        assert!(matches!(
            &effective.containers[0].items[2],
            DockItemConfig::App { target, .. } if target.ends_with("Fresh.lnk")
        ));
    }

    #[test]
    fn hiding_synced_item_updates_ignored_without_deleting_file() {
        let root = std::env::temp_dir().join(format!(
            "lumi-dock-hide-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let desktop = root.join("Desktop");
        std::fs::create_dir_all(&desktop).unwrap();
        let sample = desktop.join("NewApp.lnk");
        std::fs::write(&sample, b"lnk").unwrap();

        let state_path = root.join("cache").join("desktop-sync.json");
        let snapshot = desktop_sync::scan_directories(Some(&desktop), None);
        let mut state = desktop_sync::DesktopSyncState::default();
        state.ignored.insert(desktop_sync::normalize_path_key(&sample));
        desktop_sync::save_state(&state_path, &state).unwrap();

        let reloaded = desktop_sync::load_or_init_state(&state_path, &snapshot);
        assert!(reloaded.ignored.contains(&desktop_sync::normalize_path_key(&sample)));
        assert!(sample.is_file(), "从 Dock 隐藏不得删除桌面原文件");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn groups_preserve_labels_and_order() {
        let (mut bar, _) = fixture();
        let original = bar.containers[0].items[0].clone();
        group_item(&mut bar, 0, 0, 1);
        assert_eq!(bar.containers.len(), 2);
        assert_eq!(bar.containers[1].items[0], original);
        group_item(&mut bar, 1, 0, 0);
        assert_eq!(bar.containers.len(), 1);
        assert_eq!(bar.containers[0].items[1], original);
    }

    #[test]
    fn locked_and_duplicate_destinations_reject_transfers() {
        let (mut a, mut b) = fixture();
        b.locked = true;
        assert!(transfer(&a, 0, 0, &b, 0, 0).is_none());
        b.locked = false;
        a.locked = true;
        assert!(transfer(&a, 0, 0, &b, 0, 0).is_none());
        a.locked = false;
        b.containers[0].pin("A.EXE".into());
        assert!(transfer(&a, 0, 0, &b, 0, 0).is_none());
        assert_eq!(a.containers[0].items.len(), 2);
    }

    #[test]
    fn pin_to_bar_inserts_synced_item_and_rejects_locked_or_duplicate() {
        let (_, mut dest) = fixture();
        dest.containers[0].pin("first.exe".into());
        dest.locked = true;
        assert!(pin_to_bar(&dest, 0, 0, "synced.lnk".into()).is_none());
        dest.locked = false;
        let updated = pin_to_bar(&dest, 0, 0, "synced.lnk".into()).unwrap();
        assert_eq!(updated.len(), 1);
        assert_eq!(updated[0].containers[0].items.len(), 2);
        assert!(matches!(
            &updated[0].containers[0].items[0],
            DockItemConfig::App { target, .. } if target == "synced.lnk"
        ));
        assert!(pin_to_bar(&updated[0], 0, 0, "SYNCED.LNK".into()).is_none());
    }

    #[test]
    fn placement_keeps_new_pins_and_monitor_binding() {
        let (mut bar, _) = fixture();
        bar.position = Some([20.0, 32.0]);
        bar.placements.push(DockPlacement::from(&bar));
        bar.position = None;
        bar.icon_size = 72.0;
        bar.edge = DockEdge::Left;
        bar.monitor_device_id = Some("display".into());
        bar.containers[0].pin("c.exe".into());
        restore(&mut bar, 0);
        assert_eq!(bar.position, Some([20.0, 32.0]));
        assert_eq!(bar.icon_size, 40.0);
        assert_eq!(bar.monitor_device_id.as_deref(), Some("display"));
        assert_eq!(bar.containers[0].items.len(), 3);
    }

    #[test]
    fn cross_bar_persistence_undo_conflict_and_rollback() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-edits-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        let (a, b) = fixture();
        let mut config = AppConfig::default();
        config.dock.bars = vec![a.clone(), b.clone()];
        config.save(&path).unwrap();
        let changes = transfer(&a, 0, 0, &b, 0, 0).unwrap();
        let moved = vec![
            (b.clone(), changes[0].clone()),
            (a.clone(), changes[1].clone()),
        ];
        save(&path, &moved).unwrap();
        assert_eq!(
            AppConfig::load(&path).unwrap().dock.bars,
            vec![changes[1].clone(), changes[0].clone()]
        );
        assert!(save(&path, &moved).is_err());
        let undo = moved
            .iter()
            .rev()
            .map(|(old, new)| (new.clone(), old.clone()))
            .collect::<Vec<_>>();
        save(&path, &undo).unwrap();
        let mut invalid = moved;
        invalid[1].1.icon_size = 0.0;
        assert!(save(&path, &invalid).is_err());
        assert_eq!(AppConfig::load(&path).unwrap().dock.bars, config.dock.bars);
        let mut modified = a.clone();
        modified.locked = true;
        modified.fallback_primary = true;
        modified.placements.push(DockPlacement::from(&modified));
        save(&path, &[(a, modified.clone())]).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().dock.bars[0], modified);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
