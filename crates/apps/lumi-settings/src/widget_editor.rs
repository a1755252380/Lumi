//! 独立桌面编辑事务。只保留草稿，提交复用设置中心的后台表单队列。
use super::*;
use crate::{DesktopEditor, DesktopTile, EditorTask};
use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{self as layout, Area, MATERIALS, NAMES},
    display::monitors,
};
use lumi_render::{offscreen::OffscreenSurface, widgets};
use slint::{Image, PhysicalPosition, PhysicalSize, Rgba8Pixel, SharedPixelBuffer};
use windows::Win32::Foundation::RECT;

pub(super) struct Session {
    editor: DesktopEditor,
    _shell: Option<std::sync::mpsc::Sender<()>>,
    draft: DesktopWidgets,
    original: DesktopWidgets,
    surface: OffscreenSurface,
    screen: [f32; 2],
    work: RECT,
    dpi: u32,
    positions: [Area; 8],
    blocks: Vec<Area>,
    timer: Timer,
    feedback: Timer,
    last_minute: Instant,
}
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
            x: (w - 816.) / 2.,
            y: h - 100.,
            w: 816.,
            h: 100.,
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
        let displays = monitors();
        let secondary = self.draft.monitor == "secondary";
        let Some(m) = displays
            .iter()
            .find(|m| m.primary != secondary)
            .or_else(|| displays.iter().find(|m| m.primary))
        else {
            return false;
        };
        if self.work == m.work && self.dpi == m.dpi {
            return false;
        }
        self.work = m.work;
        self.dpi = m.dpi;
        let (w, h) = (
            (m.work.right - m.work.left) as u32,
            (m.work.bottom - m.work.top) as u32,
        );
        self.screen = [w as f32 * 96. / m.dpi as f32, h as f32 * 96. / m.dpi as f32];
        let win = self.editor.window();
        win.set_position(PhysicalPosition::new(m.work.left, m.work.top));
        win.set_size(PhysicalSize::new(w, h));
        if secondary && m.primary {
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
        let enabled = cfg.switches();
        let mut blocks = self.blocks.clone();
        if !ui.get_clean() {
            reserve_controls(&mut blocks, self.screen);
        }
        self.positions = layout::layout(cfg, self.screen, &blocks);
        let old = ui.get_tiles();
        let mut tiles = Vec::new();
        for (i, a) in self.positions.iter().copied().enumerate() {
            let mut item = tile(a);
            item.title = NAMES[i].into();
            item.active = enabled[i];
            item.locked = cfg.cards[i].locked;
            item.scale = (cfg.scale(i) * 100.).round() as i32;
            if item.active {
                if redraw.is_some_and(|j| i != j)
                    && let Some(prev) = old.row_data(i).filter(|v| v.active)
                {
                    item.image = prev.image;
                } else {
                    let [w, h] = cfg.base_size(i).map(|n| n as u32);
                    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
                    let mut raw = vec![0u8; 424 * 224 * 4];
                    // 编辑器仅预览布局，不另行启动硬件采样。空值由渲染器显示为破折号。
                    let data = widgets::Data {
                        cpu: f32::NAN,
                        mem: f32::NAN,
                        ..Default::default()
                    };
                    if self
                        .surface
                        .draw_rgba(96, &mut raw, |c| {
                            widgets::draw(c, cfg, i, !ui.get_dark(), &data)
                        })
                        .is_err()
                    {
                        self.notify("预览渲染失败，请取消后重试。");
                    }
                    for (src, dst) in raw
                        .chunks_exact(424 * 4)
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
        if let Some(model) = old.as_any().downcast_ref::<VecModel<DesktopTile>>() {
            for (i, t) in tiles.into_iter().enumerate() {
                model.set_row_data(i, t);
            }
        } else {
            ui.set_tiles(ModelRc::new(VecModel::from(tiles)));
        }
        ui.set_global_material(material_index(&cfg.material));
        ui.set_pause(cfg.fullscreen_pause);
        ui.set_avoid(cfg.avoid);
        ui.set_secondary(cfg.monitor == "secondary");
        ui.set_seconds(cfg.clock_show_seconds);
        ui.set_date_on(cfg.clock_show_date);
        ui.set_clock_style(match cfg.clock_style.as_str() {
            "flip_card" => 1,
            "glass_pill" => 2,
            _ => 0,
        });
        if let Some(c) = cfg.cards.get(ui.get_selected() as usize) {
            ui.set_material(material_index(&c.material));
            ui.set_opacity_value(c.opacity as i32);
            ui.set_hide_done(c.hide_done);
        }
        if ui.get_selected() == 7 {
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
        let cfg = &mut self.draft;
        let mut redraw = Some(i);
        match action {
            "preview" => {}
            "select" if (-2..8).contains(&n) => self.editor.set_selected(n),
            "monitor" => {
                cfg.monitor = if n == 1 { "secondary" } else { "primary" }.into();
                self.sync_bounds();
            }
            "pause" => cfg.fullscreen_pause = n != 0,
            "avoid" => cfg.avoid = n != 0,
            "global" if (1..5).contains(&n) => {
                cfg.material = MATERIALS[j].into();
                redraw = None;
            }
            "material" if i < 8 && j < 5 => cfg.cards[i].material = MATERIALS[j].into(),
            "opacity" if i < 8 => cfg.cards[i].opacity = n.clamp(10, 100) as u32,
            "toggle" if j < 8 => {
                cfg.toggle(j, !cfg.switches()[j]);
                if i == j {
                    self.editor.set_selected(-1)
                }
                redraw = Some(j);
            }
            "lock" if j < 8 => cfg.cards[j].locked = !cfg.cards[j].locked,
            "reset" => {
                for k in 0..8 {
                    reset_position(cfg, k);
                    cfg.cards[k].scale = 100;
                }
                cfg.clock_scale = 100;
            }
            "clock" if j < 3 => {
                cfg.clock_style = ["minimal_typo", "flip_card", "glass_pill"][j].into()
            }
            "seconds" => cfg.clock_show_seconds = n != 0,
            "date" => cfg.clock_show_date = n != 0,
            "hide" => cfg.cards[7].hide_done = n != 0,
            "event" => {
                cfg.countdown_title = self.editor.get_event_name().to_string();
                cfg.countdown_target_date = self.editor.get_event_date().trim().to_string();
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
            "anchor" if i < 8 && !cfg.cards[i].locked => {
                if n < 0 {
                    reset_position(cfg, i)
                } else if n < 9 {
                    cfg.cards[i].center = Some([n % 3 * 5000, n / 3 * 5000]);
                }
            }
            _ => return,
        }
        self.refresh(redraw);
    }
}
fn reset_position(cfg: &mut DesktopWidgets, i: usize) {
    let d = DesktopWidgets::default();
    cfg.cards[i].center = None;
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
        let draft = self.state.borrow().file.config.widgets.clone();
        let ed = DesktopEditor::new()?;
        ed.set_dark(ui.global::<Theme>().get_dark_mode());
        ed.set_accent(ui.global::<Theme>().get_accent_index());
        ed.set_event_name(draft.countdown_title.as_str().into());
        ed.set_event_date(draft.countdown_target_date.as_str().into());
        let mut session = Session {
            _shell: shell,
            original: draft.clone(),
            draft,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(424, 224)?,
            screen: [1.; 2],
            work: RECT::default(),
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
                && let Some(a) = s.positions.get(n as usize)
            {
                let i = n as usize;
                if s.editor.get_busy() || s.draft.cards[i].locked {
                    return;
                }
                s.draft.cards[i].center = Some(Area { x, y, ..*a }.center(s.screen));
                s.refresh(Some(8));
            }
        });
        let ctl = Rc::downgrade(self);
        ed.on_resize(move |n, size| {
            if let Some(ctl) = ctl.upgrade()
                && let Some(s) = ctl.desktop.borrow_mut().as_mut()
                && let Some(card) = s.draft.cards.get_mut(n as usize)
            {
                if s.editor.get_busy() || card.locked {
                    return;
                }
                let value = if (97..=103).contains(&size) {
                    100
                } else {
                    size.clamp(60, 180) as u32
                };
                if n == 0 {
                    s.draft.clock_scale = value
                } else {
                    card.scale = value
                }
                s.refresh(Some(8));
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
                let date = s.draft.countdown_target_date.trim();
                if !date.is_empty() && widgets::days_until(date).is_none() {
                    s.editor.set_selected(3);
                    s.notify("请输入有效日期，例如 2027-01-01。");
                    return;
                }
                if ctl.state.borrow().file.config.widgets != s.original {
                    s.notify("小组件设置已在其他窗口更改，请取消后重新编辑。");
                    return;
                }
                s.editor.set_busy(true);
                Change::DesktopEdit(Box::new(s.draft.clone()))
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
                    if s.last_minute.elapsed()
                        >= Duration::from_secs(if s.draft.clock_show_seconds { 1 } else { 30 })
                    {
                        s.last_minute = Instant::now();
                        s.refresh(Some(0));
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
        let _win = super::super::tests::test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let cfg = AppConfig::default();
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
        let ed = start();
        ed.invoke_action("toggle".into(), 7);
        ed.invoke_finish(false);
        assert!(ctl.desktop.borrow().is_none());
        assert_eq!(AppConfig::load(&path).unwrap().widgets, cfg.widgets);
        let ed = start();
        ed.invoke_action("toggle".into(), 7);
        ed.invoke_action("select".into(), 7);
        ed.invoke_place(7, 240., 140.);
        ed.invoke_resize(7, 125);
        ed.invoke_action("lock".into(), 7);
        ed.invoke_resize(7, 150);
        let mut disk = cfg.clone();
        disk.widgets.calendar_enabled = true;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(!ed.get_busy());
        assert!(ctl.desktop.borrow().is_some());
        assert!(AppConfig::load(&path).unwrap().widgets.calendar_enabled);
        disk.widgets = cfg.widgets;
        disk.general.autostart = !disk.general.autostart;
        disk.save(&path).unwrap();
        ed.invoke_finish(true);
        wait();
        assert!(ctl.desktop.borrow().is_none());
        let saved = AppConfig::load(&path).unwrap();
        assert!(saved.widgets.todo_enabled);
        assert_eq!(saved.general.autostart, disk.general.autostart);
        assert!(saved.widgets.cards[7].center.is_some());
        assert_eq!(saved.widgets.cards[7].scale, 125);
        ui.hide().unwrap();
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
        for i in 0..8 {
            draft.toggle(i, true)
        }
        let mut s = Session {
            _shell: None,
            original: draft.clone(),
            draft,
            editor: ed.clone_strong(),
            surface: OffscreenSurface::new(424, 224).unwrap(),
            screen: [1260., 760.],
            work: RECT::default(),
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
        ed.show().unwrap();
        for (w, h, id) in [(1260, 760, -1), (860, 610, 0), (1260, 760, 7)] {
            win.set_size(PhysicalSize::new(w, h));
            s.screen = [w as f32, h as f32];
            s.action("select", id);
            if id == -1 {
                assert!(s.positions.iter().all(|r| r.y >= 54. || r.x > 244.));
                ed.set_clean(true);
                s.action("preview", -1);
                assert_eq!(s.positions, layout::layout(&s.draft, s.screen, &s.blocks));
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
        assert!(s.original.todos.is_empty());
        ed.hide().unwrap();
    }
}
