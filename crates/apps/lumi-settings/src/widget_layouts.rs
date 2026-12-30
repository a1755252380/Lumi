//! 布局只存显示器、实例引用和外观。切换时始终读取当前实例内容，不回滚待办或倒数日。
use super::{
    DesktopWidgets, Session,
    layout::{Placement, SavedLayout},
};
use slint::{ModelRc, VecModel};

fn capture(cfg: &DesktopWidgets, display: &str, name: String, local: &[usize]) -> SavedLayout {
    let flags = cfg.slots();
    let items = local
        .iter()
        .copied()
        .filter(|&i| flags[i])
        .map(|slot| {
            let mut card = cfg.card(slot).clone();
            if slot == 0 {
                card.scale = cfg.clock_scale
            }
            Placement { slot, card }
        })
        .collect();
    SavedLayout {
        name,
        display: display.into(),
        items,
    }
}
fn arrange(
    cfg: &mut DesktopWidgets,
    display: &str,
    local: &[usize],
    plan: &SavedLayout,
) -> Result<(), &'static str> {
    if plan.display != display || plan.items.iter().any(|item| !local.contains(&item.slot)) {
        return Err("布局中的组件已移至其他屏幕，请先移回或另存布局");
    }
    let items = plan.items.clone();
    for &i in local {
        cfg.set_slot(i, false)
    }
    for Placement { slot, mut card } in items {
        card.hide_done = cfg.card(slot).hide_done;
        if slot == 0 {
            cfg.clock_scale = card.scale;
        }
        *cfg.card_mut(slot) = card;
        cfg.set_slot(slot, true);
    }
    Ok(())
}
impl Session {
    fn current_display(&self) -> Option<&str> {
        self.displays
            .iter()
            .find(|m| self.view.as_ref().map_or(m.work == self.work, |name| m.matches_name(name)))
            .map(|m| m.name.as_str())
    }
    pub(super) fn layout_model(&self) {
        let display = self.current_display().unwrap_or_default();
        let names = self
            .draft
            .layouts
            .iter()
            .filter(|p| p.display == display)
            .map(|p| p.name.as_str().into())
            .collect::<Vec<_>>();
        self.editor.set_plans(ModelRc::new(VecModel::from(names)));
        self.editor.set_trial(self.trial.is_some());
        self.editor.set_adaptive(self.draft.adaptive_ink);
    }
    pub(super) fn layout_action(&mut self, action: &str, j: usize) -> Result<(), &'static str> {
        let ui = &self.editor;
        if action == "discard-plan" || action == "apply-plan" {
            if let Some(before) = self.trial.take() {
                if action == "discard-plan" {
                    self.draft = before
                } else {
                    // 应用布局后，本轮编辑中未显式锁定过的组件继续保持解锁态。
                    for i in 0..self.draft.slot_count() {
                        if !self.lock_overridden.get(i).copied().unwrap_or(false) {
                            self.draft.card_mut(i).locked = false;
                        }
                    }
                    let locks = self.lock_overridden.clone();
                    self.history
                        .record_state(
                            (before, locks, Some(self.draft_extras.clone())),
                            (&self.draft, &self.lock_overridden, Some(&self.draft_extras)),
                            "layout", 0,
                        )
                }
                ui.set_selected(-3);
            }
            return Ok(());
        }
        let display = self.current_display().ok_or("显示器不可用")?.to_owned();
        let cfg = &mut self.draft;
        let local = (0..cfg.slot_count())
            .filter(|&i| {
                // 断开的屏幕可能临时回退到本屏，不将这种临时位置收入方案。
                if let Some(name) = cfg.card(i).monitor.as_ref() {
                    return self
                        .displays
                        .iter()
                        .any(|m| m.name == display && m.matches_name(name));
                }
                cfg.card_monitor_index(i, &self.displays)
                    .is_some_and(|k| self.displays[k].name == display)
            })
            .collect::<Vec<_>>();
        let index = cfg
            .layouts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.display == display)
            .nth(j)
            .map(|(i, _)| i);
        let old = cfg.clone();
        match action {
            "try-plan" => {
                let plan = old
                    .layouts
                    .get(index.ok_or("未找到布局")?)
                    .ok_or("未找到布局")?;
                let mut next = old.clone();
                arrange(&mut next, &display, &local, plan)?;
                self.trial = Some(old);
                *cfg = next;
                ui.set_selected(-1);
                return Ok(());
            }
            "save-plan" | "rename-plan" => {
                let name = ui.get_plan_name().trim().to_owned();
                if name.is_empty() || name.chars().count() > 24 {
                    return Err("请填写 1–24 字的布局名称");
                }
                if cfg
                    .layouts
                    .iter()
                    .any(|p| p.display == display && p.name == name)
                {
                    return Err("此屏幕已有同名布局");
                }
                if action == "save-plan" {
                    cfg.layouts.push(capture(cfg, &display, name, &local));
                } else {
                    cfg.layouts[index.ok_or("未找到布局")?].name = name
                }
                ui.set_plan_name(Default::default());
            }
            "delete-plan" => {
                cfg.layouts.remove(index.ok_or("未找到布局")?);
            }
            "adaptive" => {
                if matches!(cfg.theme_mode.as_str(), "" | "follow") {
                    let source = crate::widget_edit::global_theme_index(cfg, self.draft_extras.auto_day_night_theme);
                    cfg.theme_mode = crate::widget_edit::global_theme_key(source).into();
                }
                cfg.adaptive_ink = j != 0;
            }
            "duplicate" => {
                if j >= cfg.slot_count() {
                    return Err("组件不存在");
                }
                let k = cfg
                    .duplicate(j)
                    .ok_or("最多可添加 18 个副本，请在桌面布局中恢复已有副本")?;
                ui.set_selected(k as i32);
            }
            _ => return Err("无法执行布局操作"),
        }
        self.history.record_state(
            (old, self.lock_overridden.clone(), Some(self.draft_extras.clone())),
            (cfg, &self.lock_overridden, Some(&self.draft_extras)),
            action, j,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::desktop_layout::{COUNT, Todo};
    #[test]
    fn widget_layouts_restore_appearance_keep_content_and_other_screen() {
        let mut cfg = DesktopWidgets {
            clock_enabled: true,
            todo_enabled: true,
            ..Default::default()
        };
        cfg.cards[0].monitor = Some("other".into());
        cfg.todos.push(Todo {
            text: "保留".into(),
            done: false,
            ..Default::default()
        });
        let local = (1..COUNT).collect::<Vec<_>>();
        let plan = capture(&cfg, "screen", "日常".into(), &local);
        let other = cfg.cards[0].clone();
        let mut trial = cfg.clone();
        trial.todo_enabled = false;
        trial.calendar_enabled = true;
        trial.todos[0].done = true;
        let current = (1..trial.slot_count()).collect::<Vec<_>>();
        arrange(&mut trial, "screen", &current, &plan).unwrap();
        assert_eq!(trial.cards[0], other);
        assert!(trial.clock_enabled);
        assert_eq!(trial.switches(), cfg.switches());
        assert!(trial.todos[0].done);
        assert!(trial.instances.iter().all(|x| !x.enabled));
        let before = trial.clone();
        assert!(arrange(&mut trial, "other", &current, &plan).is_err());
        assert_eq!(trial, before);
    }
}
