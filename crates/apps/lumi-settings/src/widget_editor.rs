//! 独立桌面编辑事务。只保留草稿，提交复用设置中心的后台表单队列。
use super::*;
use crate::widget_edit::{self, History};
use crate::{DesktopEditor, DesktopTile, EditorTask};
use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{self as layout, Area, MATERIALS},
    display::monitors,
};
use lumi_render::{offscreen::OffscreenSurface, widgets};
use slint::{Image, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::RECT;

#[path = "widget_layouts.rs"]
mod widget_layouts;
pub(super) struct Session {
    wallpaper_generation: u64,
    trial: Option<DesktopWidgets>,
    editor: DesktopEditor,
    _shell: Option<std::sync::mpsc::Sender<()>>,
    draft: DesktopWidgets,
    history: History,
    view: Option<String>,
    displays: Vec<lumi_core::display::Monitor>,
    original: DesktopWidgets,
    persona_name: String,
    surface: OffscreenSurface,
    screen: [f32; 2],
    work: RECT,
    full: RECT,
    dpi: u32,
    positions: [Area; layout::CAPACITY],
    blocks: Vec<Area>,
    timer: Timer,
    feedback: Timer,
    last_minute: Instant,
}
const PREVIEW_WIDTH: u32 = 492;
const PREVIEW_HEIGHT: u32 = 270;
fn material_index(s: &str) -> i32 {
    MATERIALS.iter().position(|m| *m == s).unwrap_or(0) as i32
}
fn tile(a: Area) -> DesktopTile {
    DesktopTile {
        left: a.x,
        top: a.y,
        wide: a.w,
        tall: a.h,
        ..Default::default()
    }
}
fn reserve_controls(blocks: &mut Vec<Area>, screen: [f32; 2]) {
    let [w, h] = screen;
    // 仅编辑时预留操作区，不把这几个矩形写回布局配置。
    blocks.extend([
        Area {
            x: 0.,
            y: 0.,
            w: 244.,
            h: 54.,
        },
        Area {
            x: w - 180.,
            y: 0.,
            w: 180.,
            h: 54.,
        },
        Area {
            x: (w - 580.) / 2.,
            y: h - 74.,
            w: 580.,
            h: 74.,
        },
    ]);
}
impl Session {
    fn notify(&self, text: &str) {
        self.editor.set_error_message(text.into());
        let weak = self.editor.as_weak();
        self.feedback.stop();
        self.feedback.start(
            TimerMode::SingleShot,
            Duration::from_millis(2600),
            move || {
                if let Some(ed) = weak.upgrade() {
                    ed.set_error_message(Default::default());
                }
            },
        );
    }
    fn monitor(&mut self) -> bool {
        let next = monitors();
        let topology_changed = !next
            .iter()
            .map(|m| (&m.name, m.work, m.dpi, m.primary))
            .eq(self
                .displays
                .iter()
                .map(|m| (&m.name, m.work, m.dpi, m.primary)));
        self.displays = next;
        let displays = &self.displays;
        let secondary = self.draft.monitor == "secondary";
        let Some(m) = self
            .view
            .as_ref()
            .and_then(|name| displays.iter().find(|m| m.matches_name(name)))
            .or_else(|| displays.iter().find(|m| m.primary != secondary))
            .or_else(|| displays.iter().find(|m| m.primary))
        else {
            return false;
        };
        if !topology_changed && self.work == m.work && self.full == m.area && self.dpi == m.dpi {
            return false;
        }
        self.work = m.work;
        self.full = m.area;
        self.dpi = m.dpi;
        let (w, h) = (
            (m.work.right - m.work.left) as u32,
            (m.work.bottom - m.work.top) as u32,
        );
        self.screen = [w as f32 * 96. / m.dpi as f32, h as f32 * 96. / m.dpi as f32];
        let win = self.editor.window();
        win.set_position(PhysicalPosition::new(m.work.left, m.work.top));
        win.set_size(PhysicalSize::new(w, h));
        if self.view.is_none() && secondary && m.primary {
            self.notify("未检测到副屏，暂时在主屏编辑。")
        }
        true
    }
    fn sync_bounds(&mut self) -> bool {
        let moved = self.monitor();
        let blocks = layout::obstacles(self.work, self.dpi);
        if moved || self.blocks != blocks {
            self.blocks = blocks;
            self.editor.set_obstacles(ModelRc::from(
                self.blocks
                    .iter()
                    .copied()
                    .map(tile)
                    .collect::<Vec<_>>()
                    .as_slice(),
            ));
            true
        } else {
            false
        }
    }
    fn refresh(&mut self, redraw: Option<usize>) {
        let ui = &self.editor;
        let cfg = &self.draft;
        let enabled = cfg.slots();
        self.layout_model();
        let mut blocks = self.blocks.clone();
        if !ui.get_clean() {
            reserve_controls(&mut blocks, self.screen);
        }
        let mut visible = enabled;
        if !self.displays.is_empty() {
            for (i, on) in visible.iter_mut().enumerate() {
                *on &= cfg
                    .card_monitor_index(i, &self.displays)
                    .is_some_and(|k| self.displays[k].work == self.work);
            }
        }
        self.positions = layout::layout_slots(cfg, self.screen, &blocks, visible);
        // 编辑工具条只为自动布局预留空间，手动定位在编辑与纯净预览中保持一致。
        if !ui.get_clean() && (0..cfg.slot_count()).any(|k| cfg.card(k).center.is_some()) {
            let manual: [bool; layout::CAPACITY] =
                std::array::from_fn(|i| visible[i] && cfg.card(i).center.is_some());
            let actual = layout::layout_slots(cfg, self.screen, &self.blocks, manual);
            for (i, &placed) in manual.iter().enumerate() {
                if placed {
                    self.positions[i] = actual[i];
                }
            }
        }
        ui.set_can_undo(self.history.can_undo());
        ui.set_can_redo(self.history.can_redo());
        ui.set_screens(widget_edit::screen_labels(&self.displays));
        ui.set_view_screen(
            self.displays
                .iter()
                .position(|m| m.work == self.work)
                .map_or(0, |k| k as i32 + 1),
        );
        let dip_factor = 96.0 / self.dpi.max(1) as f32;
        let (monitor_size, work_offset) = if self.full.right > self.full.left {
            (
                [
                    ((self.full.right - self.full.left) as f32 * dip_factor).max(1.0),
                    ((self.full.bottom - self.full.top) as f32 * dip_factor).max(1.0),
                ],
                [
                    (self.work.left - self.full.left) as f32 * dip_factor,
                    (self.work.top - self.full.top) as f32 * dip_factor,
                ],
            )
        } else {
            (
                [self.screen[0].max(1.0), self.screen[1].max(1.0)],
                [0.0, 0.0],
            )
        };
        let old = ui.get_tiles();
        let live_wallpaper = lumi_render::wallpaper::has_live_wallpaper();
        let mut tiles = Vec::new();
        for (i, a) in self
            .positions
            .iter()
            .take(cfg.slot_count())
            .copied()
            .enumerate()
        {
            let mut item = tile(a);
            item.title = cfg.slot_name(i).into();
            item.kind = cfg.kind(i) as i32;
            item.active = enabled[i];
            item.locked = cfg.card(i).locked;
            item.scale = (cfg.scale(i) * 100.).round() as i32;
            if visible[i] {
                let same_place = old.row_data(i).is_some_and(|prev| {
                    prev.active
                        && (prev.left - a.x).abs() < 0.5
                        && (prev.top - a.y).abs() < 0.5
                        && (prev.wide - a.w).abs() < 0.5
                        && (prev.tall - a.h).abs() < 0.5
                });
                if redraw.is_some_and(|j| i != j)
                    && same_place
                    && let Some(prev) = old.row_data(i)
                {
                    item.image = prev.image;
                } else {
                    let [fw, fh] = cfg.base_size(i);
                    let [w, h] = [fw as u32, fh as u32];
                    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
                    let mut raw = vec![0u8; (PREVIEW_WIDTH * PREVIEW_HEIGHT * 4) as usize];
                    // 编辑器仅预览布局，不另行启动硬件采样。空值由渲染器显示为破折号。
                    let companion_preview = widgets::CompanionWidgetInfo {
                        persona: self.persona_name.clone(),
                        status: "随时在呢".into(),
                        message: "随时都在，想聊什么都可以找我。".into(),
                        hint: "在灵动岛或设置中心随时继续对话".into(),
                    };
                    let data = widgets::Data {
                        cpu: f32::NAN,
                        mem: f32::NAN,
                        companion: Some(&companion_preview),
                        ..Default::default()
                    };
                    let frame_state = widgets::WidgetFrameState {
                        hover: 0.0,
                        wallpaper: (!live_wallpaper).then_some(
                            lumi_render::wallpaper::WallpaperViewport {
                                monitor_size,
                                card_origin: [work_offset[0] + a.x, work_offset[1] + a.y],
                                card_scale: (a.w / fw.max(1.0)).max(0.1),
                            },
                        ),
                    };
                    if self
                        .surface
                        .draw_rgba(96, &mut raw, |c| {
                            widgets::draw_with_state(c, cfg, i, !ui.get_dark(), &data, frame_state)
                        })
                        .is_err()
                    {
                        self.notify("预览渲染失败，请取消后重试。");
                    }
                    for (src, dst) in raw
                        .chunks_exact(PREVIEW_WIDTH as usize * 4)
                        .zip(buf.make_mut_bytes().chunks_exact_mut(w as usize * 4))
                    {
                        dst.copy_from_slice(&src[..w as usize * 4]);
                    }
                    item.image = Image::from_rgba8_premultiplied(buf);
                }
            }
            tiles.push(item);
        }
        // 保持模型对象，避免拖动松手时销毁仍持有指针捕获的 TouchArea。
        if let Some(model) = old.as_any().downcast_ref::<VecModel<DesktopTile>>()
            && model.row_count() == tiles.len()
        {
            for (i, t) in tiles.into_iter().enumerate() {
                model.set_row_data(i, t);
            }
        } else {
            ui.set_tiles(ModelRc::new(VecModel::from(tiles)));
        }
        ui.set_global_material(material_index(&cfg.material));
        ui.set_pause(cfg.fullscreen_pause);
        ui.set_ambient(cfg.ambient);
        ui.set_avoid(cfg.avoid);
        ui.set_secondary(cfg.monitor == "secondary");
        let index = ui.get_selected() as usize;
        if index < cfg.slot_count() {
            let selected = cfg.card(index);
            ui.set_target_screen(widget_edit::screen_choice(
                &self.displays,
                selected.monitor.as_deref(),
            ));
            ui.set_material(material_index(&selected.material));
            ui.set_opacity_value(selected.opacity as i32);
            ui.set_hide_done(selected.hide_done);
        }
        let kind = cfg.kind(index);
        let cfg = cfg.projected(index);
        if kind == 3 {
            if ui.get_event_name().as_str() != cfg.countdown_title {
                ui.set_event_name(cfg.countdown_title.as_str().into())
            }
            if ui.get_event_date().as_str() != cfg.countdown_target_date {
                ui.set_event_date(cfg.countdown_target_date.as_str().into())
            }
        }
        ui.set_seconds(cfg.clock_show_seconds);
        ui.set_date_on(cfg.clock_show_date);
        ui.set_clock_style(match cfg.clock_style.as_str() {
            "flip_card" => 1,
            "glass_pill" => 2,
            "modern" => 3,
            "serif" => 4,
            _ => 0,
        });
        if kind == 7 {
            ui.set_tasks(ModelRc::new(VecModel::from(
                cfg.todos
                    .iter()
                    .map(|t| EditorTask {
                        label: t.text.as_str().into(),
                        done: t.done,
                    })
                    .collect::<Vec<_>>(),
            )));
        }
    }
    fn action(&mut self, action: &str, n: i32) {
        if self.editor.get_busy() {
            return;
        }
        let i = self.editor.get_selected() as usize;
        let j = n as usize;
        if self.trial.is_some() && !matches!(action, "apply-plan" | "discard-plan") {
            return;
        }
        if matches!(
            action,
            "preset"
                | "try-plan"
                | "apply-plan"
                | "discard-plan"
                | "duplicate"
                | "save-plan"
                | "rename-plan"
                | "delete-plan"
                | "adaptive"
        ) {
            if let Err(message) = self.layout_action(action, j) {
                self.notify(message);
            } else {
                self.refresh(None);
            }
            return;
        }
        let old = self.draft.clone();
        let mut content = (i >= layout::COUNT
            && i < self.draft.slot_count()
            && matches!(
                action,
                "clock" | "date" | "seconds" | "event" | "add" | "delete" | "done"
            ))
        .then(|| self.draft.projected(i).into_owned());
        let cfg = content.as_mut().unwrap_or(&mut self.draft);
        let mut redraw = Some(i);
        match action {
            "undo" | "redo" => {
                self.history.step(cfg, action == "redo");
                self.editor
                    .set_event_name(cfg.countdown_title.as_str().into());
                self.editor
                    .set_event_date(cfg.countdown_target_date.as_str().into());
                if i >= cfg.slot_count() && self.editor.get_selected() >= 0 {
                    self.editor.set_selected(-1);
                }
                if let Some(k) = (0..layout::COUNT).find(|&k| old.card(k) != cfg.card(k)) {
                    self.view = cfg.card(k).monitor.clone();
                }
                self.sync_bounds();
                self.refresh(None);
                return;
            }
            "view" if j <= self.displays.len() => {
                self.view = j.checked_sub(1).map(|k| self.displays[k].name.clone());
                self.sync_bounds();
                redraw = None;
            }
            "screen" if i < cfg.slot_count() && !cfg.card(i).locked && j <= self.displays.len() => {
                cfg.card_mut(i).monitor = j.checked_sub(1).map(|k| self.displays[k].name.clone());
                self.view = cfg.card(i).monitor.clone();
                self.sync_bounds();
                redraw = None;
            }
            "preview" => {}
            "select" if (-3..cfg.slot_count() as i32).contains(&n) => self.editor.set_selected(n),
            "monitor" => {
                self.view = None;
                cfg.monitor = if n == 1 { "secondary" } else { "primary" }.into();
                self.sync_bounds();
            }
            "pause" => cfg.fullscreen_pause = n != 0,
            "avoid" => cfg.avoid = n != 0,
            "ambient" => {
                cfg.ambient = n != 0;
                redraw = None;
            }
            "follow-all" => {
                for k in 0..cfg.slot_count() {
                    cfg.card_mut(k).material = "follow".into();
                }
                redraw = None;
            }
            "cycle" if j < cfg.slot_count() && !cfg.card(j).locked => {
                let current = if cfg.card(j).material == "follow" {
                    &cfg.material
                } else {
                    &cfg.card(j).material
                };
                let next = match current.as_str() {
                    "glass" | "liquid" => "mica",
                    "mica" => "metal",
                    "metal" => "paper",
                    "paper" => "borderless",
                    _ => "glass",
                };
                cfg.card_mut(j).material = next.into();
                redraw = Some(j);
            }
            "global" if (1..MATERIALS.len()).contains(&j) => {
                // 只有显式“全部跟随”才清除单独设置的材质。
                cfg.material = MATERIALS[j].into();
                redraw = None;
            }
            "material" if i < cfg.slot_count() && j < MATERIALS.len() => {
                cfg.card_mut(i).material = MATERIALS[j].into()
            }
            "opacity" if i < cfg.slot_count() => cfg.card_mut(i).opacity = n.clamp(10, 100) as u32,
            "toggle" if j < cfg.slot_count() => {
                cfg.set_slot(j, !cfg.slots()[j]);
                if cfg.slots()[j]
                    && let Some(m) = cfg.card_monitor_index(j, &self.displays)
                {
                    self.view = Some(self.displays[m].name.clone());
                    self.sync_bounds();
                }
                if i == j {
                    self.editor.set_selected(-1)
                }
                redraw = Some(j);
            }
            "lock" if j < cfg.slot_count() => cfg.card_mut(j).locked = !cfg.card(j).locked,
            "reset" => {
                for k in 0..cfg.slot_count() {
                    reset_position(cfg, k);
                    cfg.card_mut(k).scale = 100;
                }
                cfg.clock_scale = 100;
                self.view = None;
                self.sync_bounds();
                redraw = None;
            }
            "open-chat" => {
                std::thread::spawn(|| {
                    let _ = native::open_chat();
                });
                return;
            }
            "clock" if j < 5 => {
                cfg.clock_style =
                    ["minimal_typo", "flip_card", "glass_pill", "modern", "serif"][j].into();
                redraw = Some(i);
            }
            "seconds" => cfg.clock_show_seconds = n != 0,
            "date" => cfg.clock_show_date = n != 0,
            "hide" if i < cfg.slot_count() => cfg.card_mut(i).hide_done = n != 0,
            "event" => {
                cfg.countdown_title = self.editor.get_event_name().to_string();
                cfg.countdown_target_date = self.editor.get_event_date().trim().to_string();
                if n == 1
                    && !cfg.countdown_target_date.is_empty()
                    && widgets::days_until(&cfg.countdown_target_date).is_none()
                {
                    self.notify("请输入有效日期，例如 2027-01-01。");
                }
            }
            "add" => {
                let text = self.editor.get_task_text().trim().to_string();
                if text.is_empty() || text.chars().count() > 100 || cfg.todos.len() >= 100 {
                    self.notify("待办限 1–100 字，最多 100 项。");
                    return;
                }
                cfg.todos.push(layout::Todo { text, done: false });
                self.editor.set_task_text(Default::default());
            }
            "done" if j < cfg.todos.len() => cfg.todos[j].done = !cfg.todos[j].done,
            "delete" if j < cfg.todos.len() => {
                cfg.todos.remove(j);
            }
            "anchor" if i < cfg.slot_count() && !cfg.card(i).locked => {
                if n < 0 {
                    reset_position(cfg, i);
                    self.view = None;
                    self.sync_bounds();
                } else if n < 9 {
                    cfg.card_mut(i).center = Some([n % 3 * 5000, n / 3 * 5000]);
                }
            }
            _ => return,
        }
        if matches!(action, "add" | "done" | "delete") || (action == "toggle" && j == 7) {
            redraw = None;
        }

        if let Some(src) = content {
            self.draft.set_content(i, &src);
        }
        self.history.record(old, &self.draft, action, i);
        self.refresh(redraw);
    }
}
fn reset_position(cfg: &mut DesktopWidgets, i: usize) {
    let d = DesktopWidgets::default();
    cfg.card_mut(i).center = None;
    cfg.card_mut(i).monitor = None;
    match i {
        0 => (cfg.clock_x_pct, cfg.clock_y_pct) = (d.clock_x_pct, d.clock_y_pct),
        1 => {
            (cfg.lyric_card_x_pct, cfg.lyric_card_y_pct) = (d.lyric_card_x_pct, d.lyric_card_y_pct)
        }
        2 => {
            (cfg.system_ring_x_pct, cfg.system_ring_y_pct) =
                (d.system_ring_x_pct, d.system_ring_y_pct)
        }
        3 => (cfg.countdown_x_pct, cfg.countdown_y_pct) = (d.countdown_x_pct, d.countdown_y_pct),
        _ => {}
    }
}

impl Controller {
    pub(super) fn bind_desktop(self: &Rc<Self>, ui: &SettingsCenter) {
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>().on_edit_desktop(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            if ctl.desktop.borrow().is_some() || ui.global::<Settings>().get_form_busy() {
                return;
            }
            if ctl.desktop_start.running() {
                return;
            }
            ctl.ipc.preview(PREVIEW_END);
            let (ready, rx) = std::sync::mpsc::channel();
            let (release, wait) = std::sync::mpsc::channel();
            // Explorer 负责收起、还原常规窗口。COM 调用在后台线程完成，编辑器销毁时自动释放。
            std::thread::spawn(move || {
                use windows::Win32::{
                    System::Com::*,
                    UI::Shell::{IShellDispatch, Shell},
                };
                // SAFETY: 在同一个线程上初始化、使用和释放 COM 对象。
                unsafe {
                    if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                        return;
                    }
                    if let Ok(shell) = CoCreateInstance::<_, IShellDispatch>(
                        &Shell,
                        None,
                        CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
                    ) {
                        if shell.MinimizeAll().is_ok() {
                            let _ = ready.send(());
                            let _ = wait.recv();
                            let _ = shell.UndoMinimizeALL();
                        }
                    }
                    CoUninitialize();
                }
            });
            let mut release = Some(release);
            let owner = Rc::downgrade(&ctl);
            let main = ui.as_weak();
            let start = Instant::now();
            ctl.desktop_start
                .start(TimerMode::Repeated, Duration::from_millis(60), move || {
                    let (Some(ctl), Some(ui)) = (owner.upgrade(), main.upgrade()) else {
                        return;
                    };
                    let ok = match rx.try_recv() {
                        Ok(()) => true,
                        Err(std::sync::mpsc::TryRecvError::Empty)
                            if start.elapsed() < Duration::from_secs(5) =>
                        {
                            return;
                        }
                        _ => false,
                    };
                    ctl.desktop_start.stop();
                    ui.window().set_minimized(false);
                    if let Err(e) = ctl.open_desktop(&ui, release.take().filter(|_| ok)) {
                        ctl.status(&ui, &format!("无法启动桌面编辑器：{e}"));
                    } else if !ok && let Some(session) = ctl.desktop.borrow().as_ref() {
                        session.notify("无法自动显示桌面，请手动收起遮挡窗口。");
                    }
                });
        });
    }
    fn open_desktop(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        shell: Option<std::sync::mpsc::Sender<()>>,
    ) -> Result<(), Box<dyn std::error::Error>> {
        let (draft, persona_name) = {
            let state = self.state.borrow();
            let persona_name = state
                .file
                .config
                .personas()
                .current()
                .map_or_else(|| "微光".into(), |p| p.name.clone());
            (state.file.config.widgets.clone(), persona_name)
        };
        let ed = DesktopEditor::new()?;
        let mut history = History::default();
        if let Some((prior, current)) = self.desktop_restore.borrow().as_ref()
            && *current == draft
        {
            history.record(prior.clone(), &draft, "restore", 0);
        }
        ed.set_dark(ui.global::<Theme>().get_dark_mode());
        ed.set_accent(ui.global::<Theme>().get_accent_index());
        ed.set_event_name(draft.countdown_title.as_str().into());
        ed.set_event_date(draft.countdown_target_date.as_str().into());
        let mut session = Session {
            wallpaper_generation: 0,
            trial: None,
            _shell: shell,
            original: draft.clone(),
            history,
            view: None,
            displays: vec![],
            draft,
            persona_name,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(PREVIEW_WIDTH, PREVIEW_HEIGHT)?,
            screen: [1.; 2],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 0,
            positions: Default::default(),
            blocks: vec![],
            timer: Timer::default(),
            feedback: Timer::default(),
            last_minute: Instant::now(),
        };
        let ctl = Rc::downgrade(self);
        ed.on_action(move |action, n| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
            {
                s.action(&action, n);
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_place(move |n, x, y| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && let Some(a) = s.positions.get(n as usize).copied()
            {
                let i = n as usize;
                if s.trial.is_some() || s.editor.get_busy() || a.w <= 0. || s.draft.card(i).locked {
                    return;
                }
                let old = s.draft.clone();
                // 指针捕获允许拖出编辑窗口。用源屏 DPI 换算物理坐标，再映射到目标工作区。
                let px = s.work.left as f32 + (x + a.w / 2.) * s.dpi as f32 / 96.;
                let py = s.work.top as f32 + (y + a.h / 2.) * s.dpi as f32 / 96.;
                if let Some(target) = s.displays.iter().find(|m| {
                    m.work != s.work
                        && (m.area.left..m.area.right).contains(&(px as i32))
                        && (m.area.top..m.area.bottom).contains(&(py as i32))
                }) {
                    let r = target.work;
                    s.view = Some(target.name.clone());
                    s.draft.card_mut(i).monitor = s.view.clone();
                    s.draft.card_mut(i).center = Some([
                        ((px - r.left as f32) * 10000. / (r.right - r.left).max(1) as f32)
                            .round()
                            .clamp(0., 10000.) as i32,
                        ((py - r.top as f32) * 10000. / (r.bottom - r.top).max(1) as f32)
                            .round()
                            .clamp(0., 10000.) as i32,
                    ]);
                    s.history.record(old, &s.draft, "place", i);
                    s.sync_bounds();
                    s.refresh(None);
                    return;
                }
                let peers: Vec<Area> = s
                    .positions
                    .iter()
                    .enumerate()
                    .filter(|(k, r)| *k != i && r.w > 0.0 && r.h > 0.0)
                    .map(|(_, r)| *r)
                    .collect();
                let snapped = layout::snap_area(
                    Area { x, y, ..a },
                    s.screen,
                    &peers,
                    if unsafe {
                        windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x12)
                    } < 0
                    {
                        0.
                    } else {
                        layout::SNAP_THRESHOLD
                    },
                );
                s.draft.card_mut(i).center = Some(snapped.center(s.screen));
                s.history.record(old, &s.draft, "place", i);
                s.refresh(Some(i));
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_resize(move |n, size| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && (n as usize) < s.draft.slot_count()
            {
                if s.trial.is_some() || s.editor.get_busy() || s.draft.card(n as usize).locked {
                    return;
                }
                let old = s.draft.clone();
                let value = if (97..=103).contains(&size) {
                    100
                } else {
                    size.clamp(60, 180) as u32
                };
                if n == 0 {
                    s.draft.clock_scale = value
                } else {
                    s.draft.card_mut(n as usize).scale = value
                }
                s.history.record(old, &s.draft, "resize", n as usize);
                s.refresh(Some(n as usize));
            }
        });
        let ctl = Rc::downgrade(self);
        let main = ui.as_weak();
        ed.on_finish(move |save| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), main.upgrade()) else {
                return;
            };
            if ui.global::<Settings>().get_form_busy() {
                return;
            }
            if !save {
                ctl.end_desktop(&ui, true);
                return;
            }
            let change = {
                let mut active = ctl.desktop.borrow_mut();
                let Some(s) = active.as_mut() else { return };
                if s.trial.is_some() {
                    s.notify("请先应用或返回布局预览");
                    return;
                }
                if let Some(index) = s.draft.instances.iter().position(|x| {
                    x.kind == 3
                        && !x.target.trim().is_empty()
                        && widgets::days_until(x.target.trim()).is_none()
                }) {
                    s.editor.set_selected((layout::COUNT + index) as i32);
                    s.refresh(None);
                    s.notify("请填写有效的倒数日日期");
                    return;
                }
                let date = s.draft.countdown_target_date.trim();
                if !date.is_empty() && widgets::days_until(date).is_none() {
                    s.editor.set_selected(3);
                    s.notify("请输入有效日期，例如 2027-01-01。");
                    return;
                }
                let Ok(merged) = widget_edit::merge(
                    &s.original,
                    &s.draft,
                    &ctl.state.borrow().file.config.widgets,
                ) else {
                    s.notify("同一项已在其他窗口更改，请撤销该项或取消后重试。");
                    return;
                };
                s.editor.set_busy(true);
                Change::DesktopEdit(Box::new(merged))
            };
            ctl.submit_form(&ui, change, super::forms::Form::Desktop);
        });
        let weak = ed.as_weak();
        ed.window().on_close_requested(move || {
            if let Some(ed) = weak.upgrade() {
                ed.invoke_finish(false)
            }
            slint::CloseRequestResponse::KeepWindowShown
        });
        let ctl = Rc::downgrade(self);
        session
            .timer
            .start(TimerMode::Repeated, Duration::from_millis(500), move || {
                let Some(ctl) = ctl.upgrade() else { return };
                let mut active = ctl.desktop.borrow_mut();
                if let Some(s) = active.as_mut() {
                    let moved = s.sync_bounds();
                    if s.draft.adaptive_ink && !lumi_render::wallpaper::has_live_wallpaper() {
                        let current = lumi_render::wallpaper::contrast_generation(s.screen);
                        if current != lumi_render::wallpaper::LOADING_GENERATION
                            && current != s.wallpaper_generation
                        {
                            s.wallpaper_generation = current;
                            s.refresh(None);
                            return;
                        }
                    }
                    if s.last_minute.elapsed()
                        >= Duration::from_secs(if s.draft.seconds_visible() { 1 } else { 30 })
                    {
                        s.last_minute = Instant::now();
                        s.refresh(
                            if s.draft.instances.iter().any(|x| x.enabled && x.kind == 0) {
                                None
                            } else {
                                Some(0)
                            },
                        );
                    } else if moved {
                        s.refresh(Some(8));
                    }
                }
            });
        session.sync_bounds();
        if session.dpi == 0 {
            return Err("未找到显示器".into());
        }
        session.refresh(None);
        ed.show()?;
        session.dpi = 0;
        session.sync_bounds();
        *self.desktop.borrow_mut() = Some(session);
        ui.hide()?;
        Ok(())
    }
    pub(super) fn end_desktop(&self, ui: &SettingsCenter, close: bool) {
        if !close {
            if let Some(s) = self.desktop.borrow().as_ref() {
                s.editor.set_busy(false);
                s.notify("保存失败，草稿已保留，请重试。");
            }
            return;
        }
        if let Some(s) = self.desktop.borrow_mut().take() {
            // 仅成功完成编辑才保留上一版，取消不覆盖已有恢复点。
            if s.editor.get_busy() && s.original != s.draft {
                let saved = self.state.borrow().file.config.widgets.clone();
                if let Ok(prior) = widget_edit::merge(&s.draft, &s.original, &saved) {
                    self.desktop_restore.replace(Some((prior, saved)));
                }
            }
            s.timer.stop();
            s.feedback.stop();
            let _ = ui.show();
            ui.window().set_minimized(false);
            let _ = s.editor.hide();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_editor_cancel_conflict_retry_and_reload() {
        use std::os::windows::fs::OpenOptionsExt;
        let _win = super::super::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let mut cfg = AppConfig::default();
        cfg.widgets.enabled = true;
        cfg.widgets.clock_enabled = false;
        assert!(!cfg.widgets.switches().contains(&true));
        let path = std::env::temp_dir().join(format!(
            "lumi-editor-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        cfg.save(&path).unwrap();
        let ctl = Controller::new(cfg.clone(), path.clone(), MessageHost::new().unwrap());
        ui.show().unwrap();
        let start = || {
            ctl.open_desktop(&ui, None).unwrap();
            ctl.desktop.borrow().as_ref().unwrap().editor.clone_strong()
        };
        let wait = || {
            let start = Instant::now();
            while ui.global::<Settings>().get_form_busy() {
                assert!(start.elapsed() < Duration::from_secs(8));
                std::thread::sleep(Duration::from_millis(20));
                slint::platform::update_timers_and_animations();
            }
        };
        let edit_clock = |ed: &DesktopEditor| {
            ed.invoke_action("toggle".into(), 0);
            ed.invoke_action("select".into(), 0);
            ed.invoke_action("seconds".into(), 1);
            ed.invoke_action("material".into(), 3);
            ed.invoke_place(0, 120., 80.);
            ed.invoke_resize(0, 180);
            ed.invoke_action("lock".into(), 0);
            let card = ctl.desktop.borrow().as_ref().unwrap().draft.card(0).clone();
            ed.invoke_place(0, 420., 320.);
            ed.invoke_resize(0, 60);
            let active = ctl.desktop.borrow();
            let draft = &active.as_ref().unwrap().draft;
            assert_eq!(draft.card(0), &card);
            assert_eq!(draft.clock_scale, 180);
            draft.clone()
        };
        let original = std::fs::read(&path).unwrap();
        let ed = start();
        let edited = edit_clock(&ed);
        ed.invoke_action("undo".into(), 0);
        assert!(!ctl.desktop.borrow().as_ref().unwrap().draft.card(0).locked);
        ed.invoke_action("redo".into(), 0);
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, edited);
        ed.invoke_finish(false);
        assert!(ctl.desktop.borrow().is_none());
        assert_eq!(std::fs::read(&path).unwrap(), original);
        assert_eq!(AppConfig::load(&path).unwrap().widgets, cfg.widgets);
        let ed = start();
        let expected = edit_clock(&ed);
        // 只锁定本次测试文件，允许读取但禁止写入和原子替换。
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&path)
            .unwrap();
        ed.invoke_finish(true);
        wait();
        drop(lock);
        assert!(!ed.get_busy());
        assert_eq!(ctl.desktop.borrow().as_ref().unwrap().draft, expected);
        assert_eq!(std::fs::read(&path).unwrap(), original);
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let mut cfg = AppConfig::load(&path).unwrap();
        assert_eq!(cfg.widgets, expected);
        assert_eq!(cfg.widgets.card(0).material, "clear");
        assert!(cfg.widgets.card(0).center.is_some());
        cfg.widgets.enabled = false;
        cfg.save(&path).unwrap();
        cfg = AppConfig::load(&path).unwrap();
        assert!(cfg.widgets.clock_enabled);
        cfg.widgets.enabled = true;
        cfg.save(&path).unwrap();
        assert_eq!(AppConfig::load(&path).unwrap().widgets, expected);
        let ed = start();
        assert!(ed.get_can_undo());
        ed.invoke_action("undo".into(), 0);
        assert!(!ctl.desktop.borrow().as_ref().unwrap().draft.clock_enabled);
        ed.invoke_action("redo".into(), 0);
        ed.invoke_action("toggle".into(), 7);
        ed.invoke_action("select".into(), 7);
        ed.invoke_place(7, 240., 140.);
        ed.invoke_resize(7, 125);
        ed.invoke_action("lock".into(), 7);
        ed.invoke_resize(7, 150);
        let mut disk = cfg.clone();
        disk.widgets.calendar_enabled = true;
        disk.widgets.card_mut(7).scale = 150;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(!ed.get_busy());
        assert!(ctl.desktop.borrow().is_some());
        assert!(AppConfig::load(&path).unwrap().widgets.calendar_enabled);
        disk.widgets.card_mut(7).scale = cfg.widgets.card(7).scale;
        disk.general.autostart = !disk.general.autostart;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let saved = AppConfig::load(&path).unwrap();
        assert!(saved.widgets.todo_enabled && saved.widgets.calendar_enabled);
        assert_eq!(saved.general.autostart, disk.general.autostart);
        assert!(saved.widgets.card(7).center.is_some());
        assert_eq!(saved.widgets.card(7).scale, 125);
        ui.hide().unwrap();
        std::fs::remove_file(path.with_extension("widgets.lock")).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn desktop_editor_renders_real_cards() {
        let win = super::super::tests::test_settings_window();
        let ed = DesktopEditor::new().unwrap();
        let mut draft = DesktopWidgets {
            enabled: true,
            ..Default::default()
        };
        for i in 0..layout::COUNT {
            draft.toggle(i, true)
        }
        let mut s = Session {
            wallpaper_generation: 0,
            trial: None,
            _shell: None,
            original: draft.clone(),
            history: History::default(),
            view: None,
            displays: vec![],
            draft,
            persona_name: "微光".into(),
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(PREVIEW_WIDTH, PREVIEW_HEIGHT).unwrap(),
            screen: [1260., 760.],
            work: RECT::default(),
            full: RECT::default(),
            dpi: 96,
            positions: Default::default(),
            blocks: vec![
                Area {
                    x: 536.,
                    y: 0.,
                    w: 188.,
                    h: 44.,
                },
                Area {
                    x: 230.,
                    y: 660.,
                    w: 800.,
                    h: 100.,
                },
            ],
            timer: Timer::default(),
            feedback: Timer::default(),
            last_minute: Instant::now(),
        };
        ed.set_dark(true);
        s.refresh(None);
        for expected in ["mica", "metal", "paper", "borderless", "glass"] {
            s.action("cycle", 2);
            assert_eq!(s.draft.card(2).material, expected);
        }
        s.action("global", 7);
        assert_eq!(s.draft.card(2).material, "glass");
        s.action("follow-all", 0);
        assert!(s.draft.cards.iter().all(|c| c.material == "follow"));
        s.action("global", 6);
        assert_eq!(s.draft.material, "metal");
        s.action("ambient", 1);
        assert!(s.draft.ambient);
        s.action("clock", 4);
        assert_eq!(s.draft.clock_style, "serif");
        ed.show().unwrap();
        for (w, h, id) in [
            (1260, 760, -1),
            (860, 610, -3),
            (860, 610, 0),
            (1260, 760, 7),
            (1260, 760, 8),
        ] {
            win.set_size(PhysicalSize::new(w, h));
            s.screen = [w as f32, h as f32];
            s.action("select", id);
            if id == -1 {
                assert!(
                    s.positions
                        .iter()
                        .take(s.draft.slot_count())
                        .all(|r| r.y >= 54. || r.x > 244.)
                );
                ed.set_clean(true);
                s.action("preview", -1);
                assert_eq!(
                    s.positions[..layout::COUNT],
                    layout::layout(&s.draft, s.screen, &s.blocks)
                );
                ed.set_clean(false);
                s.action("preview", -1);
            }
            if id == 7 {
                ed.set_task_text("验证草稿".into());
                s.action("add", 0);
                s.action("done", 0);
                assert!(s.draft.todos[0].done);
            }
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ed.window().request_redraw();
            win.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, w as usize);
            });
            assert!(pixels.iter().any(|p| p.r > 32));
            super::super::tests::capture_persona_frame(&format!("desktop-{id}"), w, h, &pixels);
        }
        // 模拟负坐标副屏。编辑器只显示当前屏幕，在断开和重连时不改变单项绑定。
        let display = |left, primary, name: &str| {
            let work = RECT {
                left,
                top: 0,
                right: left + 1260,
                bottom: 760,
            };
            lumi_core::display::Monitor {
                handle: Default::default(),
                area: work,
                work,
                dpi: if primary { 96 } else { 144 },
                primary,
                name: name.into(),
                physical_displays: vec![],
                shared_seams: vec![],
            }
        };
        s.displays = vec![display(0, true, "A"), display(-1260, false, "B")];
        s.work = s.displays[0].work;
        s.draft.card_mut(8).monitor = Some("B".into());
        s.refresh(None);
        assert_eq!(s.positions[8].w, 0.);
        assert!(s.positions[0].w > 0.);
        let secondary = s.displays.pop().unwrap();
        s.refresh(None);
        assert!(s.positions[8].w > 0.);
        assert_eq!(s.draft.card(8).monitor.as_deref(), Some("B"));
        s.work = secondary.work;
        s.displays.push(secondary);
        s.refresh(None);
        assert!(s.positions[8].w > 0.);
        assert_eq!(s.positions[0].w, 0.);
        assert!(s.original.todos.is_empty());
        let original = s.draft.clone();
        s.action("select", -3);
        s.action("preset", 1);
        assert!(ed.get_trial());
        s.action("discard-plan", 0);
        assert_eq!(s.draft, original);
        s.action("duplicate", 7);
        assert_eq!(ed.get_selected(), layout::COUNT as i32);
        ed.set_task_text("独立清单".into());
        s.action("add", 0);
        assert_eq!(s.draft.todos, original.todos);
        assert_eq!(s.draft.instances[0].todos.len(), original.todos.len() + 1);
        s.action("undo", 0);
        assert_eq!(s.draft.instances[0].todos, original.todos);
        ed.hide().unwrap();
    }
}
