use crate::{
    Settings, SettingsCenter, Theme, WelcomeWindow, controller::Controller,
    island_preview::IslandPreview, native,
};
use lumi_core::config::AppConfig;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

pub(crate) fn bind_replay(ui: &SettingsCenter, controller: Weak<Controller>) {
    let weak = ui.as_weak();
    let running = Rc::new(Cell::new(false));
    let timer = Rc::new(Timer::default());
    ui.global::<Settings>().on_replay_welcome(move || {
        if running.replace(true) {
            if let (Some(ui), Some(ctl)) = (weak.upgrade(), controller.upgrade()) {
                ctl.status(&ui, "引导已打开");
            }
            return;
        }
        // 重看不持有首次启动标记。进程创建与等待都在工作线程执行。
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = std::env::current_exe()
                .and_then(|exe| std::process::Command::new(exe).arg("--welcome").status());
            let _ = tx.send(result);
        });
        let weak = weak.clone();
        let ctl = controller.clone();
        let active = running.clone();
        let handle = Rc::downgrade(&timer);
        timer.start(TimerMode::Repeated, Duration::from_millis(400), move || {
            let ok = match rx.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Ok(Ok(status)) => matches!(status.code(), Some(10 | 11)),
                _ => false,
            };
            if let Some(timer) = handle.upgrade() {
                timer.stop();
            }
            active.set(false);
            if let (Some(ui), Some(ctl)) = (weak.upgrade(), ctl.upgrade()) {
                if !ok {
                    ctl.status(&ui, "引导打开失败，请重试");
                }
            }
        });
    });
}

struct Demo {
    config: AppConfig,
    preview: IslandPreview,
}
impl Demo {
    fn new(skin: usize, dark: bool) -> Self {
        let mut config = AppConfig::default();
        config.island.enabled = true;
        config.island.theme_mode = if dark { "dark" } else { "light" }.into();
        config.island.material_skin = ["default", "liquid_glass", "aurora_bar"][skin].into();
        let preview = IslandPreview::tutorial(&config);
        Self { config, preview }
    }
    fn draw(&mut self, ui: &WelcomeWindow) -> bool {
        let settings = ui.global::<Settings>();
        if self.preview.draw(&settings, &self.config).is_err() {
            settings.set_island_preview_error("预览加载失败".into());
            settings.set_island_preview_image(Default::default());
            return false;
        }
        if ui.get_step() == 1 && settings.get_island_preview_open() {
            ui.set_opened(true);
        }
        true
    }
}

// 每页只保留一个定时器。离开预览页时释放离屏绘制资源，不启动插件、设备或网络服务。
#[derive(Default)]
struct Session {
    timer: Timer,
    demo: RefCell<Option<Demo>>,
    choices: Cell<[i32; 6]>,
}
impl Session {
    fn refresh(self: &Rc<Self>, ui: &WelcomeWindow) {
        self.timer.stop();
        self.demo.replace(None);
        let settings = ui.global::<Settings>();
        settings.set_island_preview_image(Default::default());
        settings.set_island_preview_error(Default::default());
        settings.set_island_preview_open(false);
        let weak = ui.as_weak();
        match ui.get_step() {
            0 => {
                ui.set_greeting(true);
                self.timer.start(
                    TimerMode::SingleShot,
                    Duration::from_millis(3800),
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            ui.set_greeting(false);
                        }
                    },
                );
            }
            1 | 3 if ui.get_step() == 1 || ui.get_feature() == 0 => {
                let skin = if ui.get_step() == 1 {
                    0
                } else {
                    ui.get_choice() as usize
                };
                let mut demo = Demo::new(
                    skin,
                    ui.get_feature() == 0 || ui.global::<Theme>().get_dark_mode(),
                );
                // 材质对比直接展示完整岛体，保留教学页的原生待机与悬停展开。
                if ui.get_feature() == 0 {
                    demo.preview.input(&demo.config, "demo", 0., 0.);
                }
                if !demo.draw(ui) {
                    return;
                }
                self.demo.replace(Some(demo));
                let session = Rc::downgrade(self);
                self.timer
                    .start(TimerMode::Repeated, Duration::from_millis(33), move || {
                        if let (Some(ui), Some(s)) = (weak.upgrade(), session.upgrade())
                            && !native::is_minimized(ui.window())
                            && let Some(demo) = s.demo.borrow_mut().as_mut()
                            && !demo.draw(&ui)
                        {
                            s.timer.stop();
                        }
                    });
            }
            2 => {
                ui.set_menu(false);
                ui.set_manual(ui.get_found());
                ui.set_demo_phase(0);
                if ui.get_reduced() || ui.get_found() {
                    return;
                }
                let session = Rc::downgrade(self);
                self.timer.start(
                    TimerMode::Repeated,
                    Duration::from_millis(1250),
                    move || {
                        if let Some(ui) = weak.upgrade() {
                            if ui.get_manual() {
                                if let Some(s) = session.upgrade() {
                                    s.timer.stop();
                                }
                                return;
                            }
                            let phase = (ui.get_demo_phase() + 1) % 3;
                            ui.set_demo_phase(phase);
                            ui.set_menu(phase == 2);
                        }
                    },
                );
            }
            _ => {}
        }
    }
    fn bind(self: &Rc<Self>, ui: &WelcomeWindow) {
        let weak = ui.as_weak();
        ui.on_drag(move || {
            if let Some(ui) = weak.upgrade() {
                native::drag_window(ui.window());
            }
        });
        let weak = ui.as_weak();
        let s = self.clone();
        ui.on_visit(move |step| {
            if let Some(ui) = weak.upgrade() {
                ui.set_step(step.clamp(0, 3));
                ui.set_feature(-1);
                s.refresh(&ui);
            }
        });
        let weak = ui.as_weak();
        let s = self.clone();
        ui.on_explore(move |i| {
            if let Some(ui) = weak.upgrade()
                && (-1..6).contains(&i)
            {
                ui.set_feature(i);
                ui.set_choice(s.choices.get()[i.max(0) as usize]);
                s.refresh(&ui);
            }
        });
        let weak = ui.as_weak();
        let s = self.clone();
        ui.on_pick(move |j| {
            if let Some(ui) = weak.upgrade()
                && (0..3).contains(&j)
                && ui.get_feature() >= 0
            {
                let mut choices = s.choices.get();
                choices[ui.get_feature() as usize] = j;
                s.choices.set(choices);
                ui.set_choice(j);
                if ui.get_feature() == 0 {
                    s.refresh(&ui);
                }
            }
        });
        let weak = ui.as_weak();
        let s = self.clone();
        ui.global::<Settings>()
            .on_island_preview_input(move |e, x, y| {
                let Some(ui) = weak.upgrade() else { return };
                if e == "retry" {
                    s.refresh(&ui);
                    return;
                }
                if let Some(Demo { preview, config }) = s.demo.borrow_mut().as_mut() {
                    let old = preview.current_page();
                    preview.input(config, &e, x, y);
                    if ui.get_step() == 1 && old != preview.current_page() {
                        ui.set_switched(true);
                    }
                }
            });
        self.refresh(ui);
    }
}

pub(crate) fn run() {
    crate::ensure_bundled_font_loaded();
    let _com = crate::UiComApartment::enter();
    let ui = match WelcomeWindow::new() {
        Ok(ui) => ui,
        Err(e) => {
            eprintln!("创建引导失败: {e}");
            return;
        }
    };
    ui.global::<Theme>()
        .set_dark_mode(!lumi_core::theme::is_apps_light_theme());
    ui.set_reduced(!native::animations_enabled());
    let session = Rc::new(Session::default());
    session.bind(&ui);
    let weak = ui.as_weak();
    let result = Rc::new(Cell::new(11));
    let outcome = result.clone();
    ui.on_finish(move |skip| {
        if let Some(ui) = weak.upgrade() {
            session.timer.stop();
            session.demo.replace(None);
            outcome.set(if skip { 11 } else { 10 });
            if skip || ui.get_reduced() {
                let _ = ui.hide();
                return;
            }
            ui.set_feature(-1);
            ui.set_step(4);
            let weak = ui.as_weak();
            session.timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(680),
                move || {
                    if let Some(ui) = weak.upgrade() {
                        let _ = ui.hide();
                    }
                },
            );
        }
    });
    if let Err(e) = ui.show() {
        eprintln!("显示引导失败: {e}");
        return;
    }
    native::apply_rounded_corners(ui.window());
    if let Err(e) = slint::run_event_loop() {
        eprintln!("引导运行失败: {e}");
        return;
    }
    drop(ui);
    // 只有正常结束事件循环才向宿主提交完成或跳过。
    std::process::exit(result.get());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::controller::tests::{capture_persona_frame, test_settings_window};

    #[test]
    fn welcome_flow() {
        let window = test_settings_window();
        let ui = WelcomeWindow::new().unwrap();
        let session = Rc::new(Session::default());
        ui.set_reduced(true);
        session.bind(&ui);
        ui.show().unwrap();
        let frame = |name: &str, w: u32, h: u32| {
            window.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            assert!(pixels.iter().any(|p| p != &pixels[0]));
            capture_persona_frame(name, w, h, &pixels);
        };
        frame("intro", 960, 640);
        ui.invoke_visit(1);
        frame("idle", 960, 640);
        let settings = ui.global::<Settings>();
        assert!(settings.get_island_preview_error().is_empty());
        let advance = || {
            session.demo.borrow_mut().as_mut().unwrap().draw(&ui);
        };
        settings.invoke_island_preview_input("move".into(), 0.5, 0.05);
        advance();
        std::thread::sleep(Duration::from_millis(140));
        advance();
        assert!(ui.get_opened());
        settings.invoke_island_preview_input("demo".into(), 0., 0.);
        assert!(ui.get_switched());
        for _ in 0..12 {
            std::thread::sleep(Duration::from_millis(25));
            advance();
        }
        frame("island", 960, 640);
        ui.invoke_visit(2);
        assert!(session.demo.borrow().is_none());
        ui.set_menu(true);
        frame("tray", 960, 640);
        ui.invoke_visit(3);
        frame("features", 960, 640);
        frame("features", 680, 540);
        for i in 0..6 {
            ui.invoke_explore(i);
            for j in 0..3 {
                ui.invoke_pick(j);
                if i == 0 {
                    for _ in 0..12 {
                        std::thread::sleep(Duration::from_millis(25));
                        advance();
                    }
                }
                assert_eq!(ui.get_choice(), j);
                assert!(settings.get_island_preview_error().is_empty());
                frame(&format!("sample-{i}-{j}"), 960, 640);
            }
            ui.invoke_explore(-1);
            ui.invoke_explore(i);
            assert_eq!(ui.get_choice(), 2);
            ui.invoke_explore(-1);
        }
        ui.global::<Theme>().set_dark_mode(true);
        frame("dark", 860, 610);
        ui.hide().unwrap();
    }
}
