//! 一屏一窗。辅助窗只持有屏幕几何和 Slint 视图，全部编辑意图回到同一事务。
use super::*;
use lumi_core::display::Monitor;

pub(super) struct Canvas {
    pub editor: DesktopEditor,
    pub work: RECT,
    pub full: RECT,
    pub dpi: u32,
    pub screen: [f32; 2],
    pub blocks: Vec<Area>,
}

pub(super) struct Satellite {
    pub(super) editor: DesktopEditor,
    monitor: Monitor,
    blocks: Vec<Area>,
}

pub(super) fn size(r: RECT, dpi: u32, fallback: [f32; 2]) -> [f32; 2] {
    let k = 96. / dpi.max(1) as f32;
    if r.right <= r.left || r.bottom <= r.top {
        return fallback;
    }
    [(r.right - r.left) as f32 * k, (r.bottom - r.top) as f32 * k]
}

impl Drop for Satellite {
    fn drop(&mut self) {
        let _ = self.editor.hide();
    }
}

impl Satellite {
    pub(super) fn canvas(&self) -> Canvas {
        let m = &self.monitor;
        Canvas {
            editor: self.editor.clone_strong(),
            work: m.work,
            full: m.area,
            dpi: m.dpi,
            screen: size(m.work, m.dpi, [1.; 2]),
            blocks: self.blocks.clone(),
        }
    }

    fn new(owner: &DesktopEditor, m: &Monitor) -> Result<Self, slint::PlatformError> {
        let ed = DesktopEditor::new()?;
        ed.set_satellite(true);
        ed.set_dark(owner.get_dark());
        ed.set_accent(owner.get_accent());
        ed.set_busy(owner.get_busy());
        let weak = owner.as_weak();
        let source = ed.as_weak();
        ed.on_action(move |a, n| {
            if let Some(root) = weak.upgrade() {
                let Some(view) = source.upgrade() else { return };
                if a == "event" {
                    root.set_event_name(view.get_event_name());
                    root.set_event_date(view.get_event_date());
                }
                if a == "add" {
                    root.set_task_text(view.get_task_text());
                }
                let add = a == "add";
                root.invoke_action(a, n);
                if add {
                    view.set_task_text(root.get_task_text());
                }
            }
        });
        let weak = owner.as_weak();
        ed.on_resize(move |n, v| {
            if let Some(root) = weak.upgrade() {
                root.invoke_resize(n, v)
            }
        });
        let weak = owner.as_weak();
        ed.on_place(move |i, x, y, gx, gy| {
            if let Some(root) = weak.upgrade() {
                root.invoke_place(i, x, y, gx, gy)
            }
        });
        let weak = owner.as_weak();
        ed.on_drag_preview(move |i, x, y, gx, gy| {
            if let Some(root) = weak.upgrade() {
                root.invoke_drag_preview(i, x, y, gx, gy)
            }
        });
        let weak = owner.as_weak();
        ed.on_finish(move |save| {
            if let Some(root) = weak.upgrade() {
                root.invoke_finish(save)
            }
        });
        let weak = owner.as_weak();
        ed.window().on_close_requested(move || {
            if let Some(root) = weak.upgrade() {
                root.invoke_action("request-close".into(), 0)
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        let mut view = Self {
            editor: ed,
            monitor: m.clone(),
            blocks: vec![],
        };
        view.update(m, true);
        view.editor.show()?;
        view.update(m, true);
        Ok(view)
    }

    fn update(&mut self, m: &Monitor, moved: bool) -> bool {
        if moved {
            self.monitor = m.clone();
            let r = m.work;
            let win = self.editor.window();
            win.set_position(PhysicalPosition::new(r.left, r.top));
            win.set_size(PhysicalSize::new(
                (r.right - r.left).max(1) as u32,
                (r.bottom - r.top).max(1) as u32,
            ));
        }
        let blocks = layout::obstacles(m.work, m.dpi);
        if self.blocks == blocks {
            return moved;
        }
        self.blocks = blocks;
        self.editor.set_obstacles(ModelRc::new(VecModel::from(
            self.blocks.iter().copied().map(tile).collect::<Vec<_>>(),
        )));
        true
    }
}

// 抓取点以源屏 DIP 表示，经虚拟桌面物理坐标映射到目标屏。不能用卡片中心判断归属。
fn project(src: &Monitor, dst: &Monitor, origin: [f32; 2], grab: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let mut physical = [0.; 2];
    let mut local = [0.; 2];
    for (i, (a, b)) in [(src.work.left, dst.work.left), (src.work.top, dst.work.top)]
        .into_iter()
        .enumerate()
    {
        physical[i] = a as f32 + (origin[i] + grab[i]) * src.dpi as f32 / 96.;
        local[i] = (physical[i] - b as f32) * 96. / dst.dpi.max(1) as f32 - grab[i];
    }
    (physical, local)
}

// 与 layout::place_cards 的单卡边界相同。源屏可能临时缩小过卡片，
// 目标屏按用户设置恢复尺寸，同时保持指针在卡片上的相对位置。
fn projected_tile(
    cfg: &DesktopWidgets,
    i: usize,
    mut item: DesktopTile,
    screen: [f32; 2],
    local: [f32; 2],
    grab: [f32; 2],
) -> DesktopTile {
    let [w, h] = cfg.base_size(i);
    let scale = cfg
        .scale(i)
        .min((screen[0] - 12.).max(0.) / w)
        .min((screen[1] - 12.).max(0.) / h);
    let ratio = w * scale / item.wide.max(0.01);
    item.left = local[0] + grab[0] * (1. - ratio);
    item.top = local[1] + grab[1] * (1. - ratio);
    item.wide = w * scale;
    item.tall = h * scale;
    item.pad_x *= ratio;
    item.pad_top *= ratio;
    item.pad_bottom *= ratio;
    item
}

impl Session {
    pub(super) fn set_busy(&self, busy: bool) {
        self.editor.set_busy(busy);
        for v in &self.satellites {
            v.editor.set_busy(busy)
        }
    }

    pub(super) fn sync_satellites(&mut self, moved: bool) -> bool {
        let mut changed = moved;
        let wanted = |m: &Monitor| m.work != self.work;
        self.satellites.retain(|v| {
            self.displays
                .iter()
                .any(|m| wanted(m) && m.name == v.monitor.name)
        });
        for m in self.displays.iter().filter(|m| wanted(m)) {
            if let Some(v) = self
                .satellites
                .iter_mut()
                .find(|v| v.monitor.name == m.name)
            {
                changed |= v.update(m, moved);
            } else {
                match Satellite::new(&self.editor, m) {
                    Ok(v) => {
                        self.satellites.push(v);
                        changed = true;
                    }
                    Err(_) => {
                        if moved {
                            self.notify("部分屏幕无法打开编辑窗口，正在重试。")
                        }
                    }
                }
            }
        }
        changed
    }

    pub(super) fn window_for(&self, m: &Monitor) -> Option<&DesktopEditor> {
        if m.work == self.work {
            Some(&self.editor)
        } else {
            self.satellites
                .iter()
                .find(|v| v.monitor.name == m.name)
                .map(|v| &v.editor)
        }
    }

    pub(super) fn cancel_gesture(&self) {
        for ed in std::iter::once(&self.editor).chain(self.satellites.iter().map(|v| &v.editor)) {
            ed.set_gesture(-1);
            ed.set_ghost(Default::default());
        }
    }

    pub(super) fn preview_drag(&self, i: usize, origin: [f32; 2], grab: [f32; 2]) {
        if self.satellites.is_empty() {
            return;
        }
        let Some(src) = self
            .draft
            .card_monitor_index(i, &self.displays)
            .filter(|_| i < self.draft.slot_count())
            .map(|k| &self.displays[k])
        else {
            self.editor.set_ghost(Default::default());
            for v in &self.satellites {
                v.editor.set_ghost(Default::default())
            }
            return;
        };
        let Some(item) = self.window_for(src).and_then(|e| e.get_tiles().row_data(i)) else {
            return;
        };
        for dst in &self.displays {
            if dst.work == src.work {
                continue;
            }
            let Some(ed) = self.window_for(dst) else {
                continue;
            };
            let (_, local) = project(src, dst, origin, grab);
            let screen = size(dst.work, dst.dpi, [1.; 2]);
            let preview = projected_tile(&self.draft, i, item.clone(), screen, local, grab);
            if preview.left < screen[0]
                && preview.top < screen[1]
                && preview.left + preview.wide > 0.
                && preview.top + preview.tall > 0.
            {
                ed.set_ghost(preview);
            } else if ed.get_ghost().active {
                ed.set_ghost(Default::default())
            }
        }
    }

    pub(super) fn place(&mut self, i: usize, origin: [f32; 2], grab: [f32; 2]) {
        self.cancel_gesture();
        if i >= self.draft.slot_count()
            || self.trial.is_some()
            || self.editor.get_busy()
            || self.editor.get_prompt() != 0
            || self.draft.card(i).locked
        {
            return;
        }
        // 松手时重新核对拓扑，覆盖两次轮询之间拔屏的情况。
        let current = monitors();
        if current.is_empty() {
            return;
        }
        if !same_topology(&current, &self.displays) {
            self.sync_bounds();
            self.refresh(None);
            return;
        }
        self.drop_on_screen(i, origin, grab);
    }

    pub(super) fn drop_on_screen(&mut self, i: usize, origin: [f32; 2], grab: [f32; 2]) {
        let Some(k) = self.draft.card_monitor_index(i, &self.displays) else {
            return;
        };
        let src = &self.displays[k];
        let ([px, py], _) = project(src, src, origin, grab);
        let Some(dst) = self.displays.iter().find(|m| {
            (m.area.left as f32..m.area.right as f32).contains(&px)
                && (m.area.top as f32..m.area.bottom as f32).contains(&py)
        }) else {
            return;
        };
        let Some(tile) = self.window_for(src).and_then(|e| e.get_tiles().row_data(i)) else {
            return;
        };
        if !tile.active || tile.wide <= 0. {
            return;
        }
        let Some(target) = self.window_for(dst) else {
            return;
        };
        let (_, local) = project(src, dst, origin, grab);
        let screen = size(dst.work, dst.dpi, [1.; 2]);
        let tile = projected_tile(&self.draft, i, tile, screen, local, grab);
        let peers = target
            .get_tiles()
            .iter()
            .enumerate()
            .filter(|(j, t)| *j != i && t.active && t.wide > 0.)
            .map(|(_, t)| Area {
                x: t.left,
                y: t.top,
                w: t.wide,
                h: t.tall,
            })
            .collect::<Vec<_>>();
        // SAFETY: 只读取 Alt 键当前状态，不保留系统资源。
        let alt =
            unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x12) } < 0;
        let area = layout::snap_area(
            Area {
                x: tile.left,
                y: tile.top,
                w: tile.wide,
                h: tile.tall,
            },
            screen,
            &peers,
            if alt { 0. } else { layout::SNAP_THRESHOLD },
        );
        let old = self.draft.clone();
        let c = self.draft.card_mut(i);
        if src.work != dst.work
            || c.monitor
                .as_ref()
                .is_some_and(|name| !src.matches_name(name))
        {
            c.monitor = Some(dst.name.clone());
        }
        c.center = Some(area.center(screen));
        self.history.record_state(
            (
                old,
                self.lock_overridden.clone(),
                Some(self.draft_extras.clone()),
            ),
            (&self.draft, &self.lock_overridden, Some(&self.draft_extras)),
            "place",
            i,
        );
        self.refresh(Some(i));
    }
}

pub(super) fn same_topology(a: &[Monitor], b: &[Monitor]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(l, r)| {
            l.name == r.name
                && l.area == r.area
                && l.work == r.work
                && l.dpi == r.dpi
                && l.primary == r.primary
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn display(x: i32, y: i32, w: i32, h: i32, dpi: u32) -> Monitor {
        let area = RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        Monitor {
            area,
            work: area,
            dpi,
            primary: x == 0 && y == 0,
            name: format!("{x}/{y}"),
            handle: Default::default(),
            physical_displays: vec![],
            shared_seams: vec![],
        }
    }

    #[test]
    fn desktop_editor_projection_roundtrips_mixed_dpi_and_taskbars() {
        let a = display(0, 0, 1920, 1080, 96);
        let grab = [136., 24.];
        for mut b in [
            display(-1080, 0, 1080, 1920, 144),
            display(1920, 0, 1920, 1080, 120),
            display(0, -1080, 1920, 1080, 120),
            display(0, 1080, 1920, 1080, 144),
        ] {
            b.work.left += 48;
            b.work.top += 32;
            let (physical, local) = project(&b, &a, [60., 210.], grab);
            let (again, back) = project(&a, &b, local, grab);
            assert_eq!(physical, again);
            assert_eq!(back, [60., 210.]);
            assert_eq!(physical[0], b.work.left as f32 + 196. * b.dpi as f32 / 96.);
            let mut changed = b.clone();
            changed.primary = true;
            assert!(!same_topology(&[b], &[changed]));
        }
    }

    #[test]
    fn desktop_editor_restores_size_around_grab_point() {
        let cfg = DesktopWidgets::default();
        let [w, h] = cfg.base_size(0).map(|v| v * cfg.scale(0));
        let item = DesktopTile {
            wide: w / 2.,
            tall: h / 2.,
            ..Default::default()
        };
        let projected = projected_tile(&cfg, 0, item, [1920., 1080.], [120., 60.], [30., 10.]);
        assert_eq!([projected.wide, projected.tall], [w, h]);
        assert_eq!([projected.left, projected.top], [90., 50.]);
    }
}
