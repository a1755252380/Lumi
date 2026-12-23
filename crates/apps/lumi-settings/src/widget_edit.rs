//! 两个编辑入口共用的局部撤销与磁盘合并。历史只驻留内存，不把待办写入额外文件。
use lumi_core::{
    config::{AppConfig, ConfigResult, DesktopWidgets},
    display::Monitor,
};
use std::{
    fs::File,
    io,
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn write_guard(path: &Path) -> io::Result<File> {
    // 主文件会原子替换，锁必须落在独立且稳定的文件上。仅在工作线程持有。
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path.with_extension("widgets.lock"))?;
    file.lock()?;
    Ok(file)
}

pub(crate) fn save(
    path: &Path,
    base: &DesktopWidgets,
    draft: &DesktopWidgets,
) -> ConfigResult<AppConfig> {
    let _guard = write_guard(path)?;
    let mut disk = AppConfig::load(path)?;
    let merged = merge(base, draft, &disk.widgets)?;
    if merged != disk.widgets {
        disk.widgets = merged;
        disk.save(path)?;
    }
    Ok(disk)
}

// 位置与屏幕共同描述一次移动，待办没有稳定 ID，整组比较以防误删另一项。
pub(crate) fn merge(
    base: &DesktopWidgets,
    draft: &DesktopWidgets,
    latest: &DesktopWidgets,
) -> io::Result<DesktopWidgets> {
    let mut out = latest.clone();
    fn field<T: PartialEq + Clone>(base: &T, draft: &T, out: &mut T) -> io::Result<()> {
        if draft != base {
            if out != base && out != draft {
                return Err(io::Error::other("同一项已在其他窗口修改"));
            }
            out.clone_from(draft);
        }
        Ok(())
    }
    macro_rules! fields {
        ($a:ident,$b:ident,$c:ident,$($key:ident),+) => {
            $(field(&$a.$key, &$b.$key, &mut $c.$key)?;)+
        };
    }
    fields!(
        base,
        draft,
        out,
        enabled,
        monitor,
        fullscreen_pause,
        clock_enabled,
        clock_style,
        clock_x_pct,
        clock_y_pct,
        clock_scale,
        clock_show_seconds,
        clock_show_date,
        lyric_card_enabled,
        lyric_card_x_pct,
        lyric_card_y_pct,
        system_ring_enabled,
        system_ring_x_pct,
        system_ring_y_pct,
        countdown_enabled,
        countdown_title,
        countdown_target_date,
        countdown_x_pct,
        countdown_y_pct,
        calendar_enabled,
        weather_enabled,
        battery_enabled,
        todo_enabled,
        companion_enabled,
        material,
        ambient,
        avoid,
        layouts,
        adaptive_ink,
        todos
    );
    // 追加实例会改变可引用的索引集合。并发追加拒绝合并，既有独立实例按槽位检测冲突。
    if base.instances.len() == draft.instances.len() && out.instances.len() >= base.instances.len()
    {
        for ((a, b), c) in base
            .instances
            .iter()
            .zip(&draft.instances)
            .zip(&mut out.instances)
        {
            field(a, b, c)?;
        }
    } else {
        field(&base.instances, &draft.instances, &mut out.instances)?;
    }
    for (i, c) in out.cards.iter_mut().enumerate() {
        let a = &base.cards[i];
        let b = &draft.cards[i];
        if c.locked
            && !a.locked
            && (a.center != b.center
                || a.monitor != b.monitor
                || a.scale != b.scale
                || (i == 0 && base.clock_scale != draft.clock_scale))
        {
            return Err(io::Error::other("组件已在其他窗口锁定"));
        }
        let mut position = (c.center, c.monitor.clone());
        field(
            &(a.center, a.monitor.clone()),
            &(b.center, b.monitor.clone()),
            &mut position,
        )?;
        (c.center, c.monitor) = position;
        fields!(a, b, c, locked, scale, material, opacity, hide_done);
    }
    Ok(out)
}

#[derive(Default)]
pub(crate) struct History {
    past: Vec<DesktopWidgets>,
    future: Vec<DesktopWidgets>,
    group: Option<(String, usize, Instant)>,
}

impl History {
    pub(crate) fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }
    pub(crate) fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub(crate) fn record(
        &mut self,
        old: DesktopWidgets,
        new: &DesktopWidgets,
        key: &str,
        index: usize,
    ) {
        if old == *new {
            return;
        }
        let continuous = matches!(key, "opacity" | "resize" | "event");
        let join = continuous
            && self.group.as_ref().is_some_and(|(k, i, t)| {
                k == key && *i == index && t.elapsed() < Duration::from_millis(550)
            });
        if !join {
            if self.past.len() == 40 {
                self.past.remove(0);
            }
            self.past.push(old);
        }
        self.future.clear();
        self.group = continuous.then(|| (key.into(), index, Instant::now()));
    }

    pub(crate) fn step(&mut self, current: &mut DesktopWidgets, redo: bool) {
        self.group = None;
        let (from, to) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        if let Some(next) = from.pop() {
            to.push(std::mem::replace(current, next));
        }
    }
}

pub(crate) fn screen_labels(monitors: &[Monitor]) -> slint::ModelRc<slint::SharedString> {
    let mut names = vec![slint::SharedString::from("跟随默认屏幕")];
    names.extend(monitors.iter().enumerate().map(|(i, m)| {
        format!(
            "{} · {} × {}{}",
            i + 1,
            m.work.right - m.work.left,
            m.work.bottom - m.work.top,
            if m.primary { " 主屏" } else { "" }
        )
        .into()
    }));
    slint::ModelRc::new(slint::VecModel::from(names))
}

pub(crate) fn screen_choice(monitors: &[Monitor], name: Option<&str>) -> i32 {
    match name {
        None => 0,
        Some(name) => monitors
            .iter()
            .position(|m| m.matches_name(name))
            .map_or(-1, |i| i as i32 + 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_merge_preserves_external_fields_and_detects_conflicts() {
        let base = DesktopWidgets::default();
        let mut draft = base.clone();
        draft.cards[8].opacity = 57;
        let mut disk = base.clone();
        disk.cards[8].center = Some([345, 456]);
        let merged = merge(&base, &draft, &disk).unwrap();
        assert_eq!(merged.cards[8].center, disk.cards[8].center);
        assert_eq!(merged.cards[8].opacity, 57);
        disk.cards[8].opacity = 90;
        assert!(merge(&base, &draft, &disk).is_err());
        draft = base.clone();
        draft.cards[8].monitor = Some("B".into());
        assert!(merge(&base, &draft, &disk).is_err());
    }

    #[test]
    fn widget_history_groups_drag_and_invalidates_redo() {
        let mut h = History::default();
        let mut cfg = DesktopWidgets::default();
        let initial = cfg.clone();
        for opacity in [62, 55, 30] {
            let old = cfg.clone();
            cfg.cards[7].opacity = opacity;
            h.record(old, &cfg, "opacity", 7);
        }
        h.step(&mut cfg, false);
        assert_eq!(cfg, initial);
        h.step(&mut cfg, true);
        assert_eq!(cfg.cards[7].opacity, 30);
        h.step(&mut cfg, false);
        cfg.cards[7].locked = true;
        h.record(initial, &cfg, "lock", 7);
        assert!(!h.can_redo());
    }
}
