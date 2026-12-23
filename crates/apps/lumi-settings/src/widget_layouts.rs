//! 布局只存显示器、实例引用和外观。切换时始终读取当前实例内容，不回滚待办或倒数日。
use super::{
    DesktopWidgets, Session,
    layout::{Placement, SavedLayout},
};
use slint::{ModelRc, VecModel};

const PRESETS: &[&[(usize, i32, i32, u32)]] = &[
    &[(0, 5000, 2600, 115), (5, 5000, 7400, 85)],
    &[
        (0, 2400, 2300, 90),
        (4, 7600, 2300, 95),
        (3, 2400, 7400, 90),
        (7, 7600, 7400, 100),
    ],
    &[(0, 5000, 2300, 85), (1, 5000, 6700, 140)],
    &[(2, 2600, 2800, 90), (6, 7800, 2800, 85)],
    &[(0, 5000, 2400, 100), (7, 5000, 7400, 120)],
    &[(5, 2300, 2500, 90), (8, 7600, 7400, 110)],
];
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
    preset: Option<usize>,
    plan: Option<&SavedLayout>,
) -> Result<(), &'static str> {
    let mut items = Vec::new();
    if let Some(index) = preset {
        for &(kind, x, y, scale) in *PRESETS.get(index).ok_or("方案不存在")? {
            // 已放在另一屏的原件保持不动，优先复用当前屏的副本。
            let slot = match local.iter().copied().find(|&i| cfg.kind(i) == kind) {
                Some(i) => i,
                None => cfg
                    .duplicate(kind)
                    .ok_or("副本已达上限，无法跨屏创建组件")?,
            };
            let mut card = cfg.card(slot).clone();
            card.center = Some([x, y]);
            card.scale = scale;
            card.material = if kind == 0 { "borderless" } else { "glass" }.into();
            card.opacity = 80;
            card.monitor = Some(display.to_owned());
            items.push(Placement { slot, card });
        }
    } else if let Some(p) = plan {
        if p.display != display || p.items.iter().any(|item| !local.contains(&item.slot)) {
            return Err("布局中的组件已移至其他屏幕，请先移回或另存布局");
        }
        items.clone_from(&p.items);
    } else {
        return Err("未找到布局");
    }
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
            .find(|m| m.work == self.work)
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
                    self.history.record(before, &self.draft, "layout", 0)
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
            "preset" | "try-plan" => {
                let plan = if action == "try-plan" {
                    Some(
                        old.layouts
                            .get(index.ok_or("未找到布局")?)
                            .ok_or("未找到布局")?,
                    )
                } else {
                    None
                };
                let mut next = old.clone();
                arrange(
                    &mut next,
                    &display,
                    &local,
                    (action == "preset").then_some(j),
                    plan,
                )?;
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
            "adaptive" => cfg.adaptive_ink = j != 0,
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
        self.history.record(old, cfg, action, j);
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
        });
        let local = (1..COUNT).collect::<Vec<_>>();
        let plan = capture(&cfg, "screen", "日常".into(), &local);
        let other = cfg.cards[0].clone();
        for i in 0..PRESETS.len() {
            let mut trial = cfg.clone();
            arrange(&mut trial, "screen", &local, Some(i), None).unwrap();
            assert_eq!(trial.cards[0], other);
            assert!(trial.clock_enabled);
            trial.todos[0].done = true;
            let current = (1..trial.slot_count()).collect::<Vec<_>>();
            arrange(&mut trial, "screen", &current, None, Some(&plan)).unwrap();
            assert_eq!(trial.switches(), cfg.switches());
            assert!(trial.todos[0].done);
            assert!(trial.instances.iter().all(|x| !x.enabled));
            let before = trial.clone();
            assert!(arrange(&mut trial, "other", &current, None, Some(&plan)).is_err());
            assert_eq!(trial, before);
        }
    }
}
