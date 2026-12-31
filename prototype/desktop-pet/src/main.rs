#![windows_subsystem = "windows"]
mod art;
mod desktop;
mod life;
mod motion;
mod scenes;
use desktop::{Desktop, Mode};
mod behavior;
#[cfg(test)]
mod event_catalog;
mod native;
mod storage;
mod swing;
include!("../ui/panel.rs");
use behavior::*;
use native::*;
use slint::ComponentHandle;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};
use storage::*;
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

struct Scene {
    // 飞行只移动显示窗口，保存、停靠和自动巡游始终使用原来的落点。
    flight: (i32, i32),
    b: Body,
    x: i32,
    y: i32,
    n: i32,
    accent: u32,
}
impl Scene {
    fn bound(&mut self) -> i32 {
        let r = area(self.x + self.n / 2, self.y + self.n / 2);
        self.x = self.x.clamp(r.left, (r.right - self.n).max(r.left));
        self.orient(r);
        let floor = (r.bottom - self.n).max(r.top);
        self.y = self.y.clamp(r.top, floor);
        floor
    }
    fn orient(&mut self, r: RECT) -> bool {
        let offset = (self.x - r.left) * 2 + self.n - (r.right - r.left);
        let old = self.b.face_left;
        if offset.abs() > self.n / 4 {
            self.b.face_left = offset > 0;
        }
        old != self.b.face_left
    }
    fn displayed(&self) -> (i32, i32) {
        (self.x + self.flight.0, self.y + self.flight.1)
    }
    fn head(&self, x: i32, y: i32) -> bool {
        let (left, top) = self.displayed();
        let k = 160. / self.n as f32;
        art::head(&self.b, (x - left) as f32 * k, (y - top) as f32 * k)
    }
    fn zoom(&mut self, d: i32) {
        let old = self.n;
        self.n = (old + d * 16).clamp(96, 288);
        self.x += (old - self.n) / 2;
        self.y += old - self.n;
        self.bound();
        self.b.reset_motion(self.y);
    }
    fn frame(&mut self, dt: f32, pass: bool) {
        let p = cursor();
        let k = self.n as f32;
        let (left, top) = self.displayed();
        let m = [
            (p.x - left) as f32 / k - 0.5,
            (p.y - top) as f32 / k - 0.55,
        ];
        self.b.near = !pass && m[0].hypot(m[1]) < 1.4;
        let falling = self.b.pose == Pose::Fall && !self.b.preview;
        self.b.tick(dt, m, !pass && self.head(p.x, p.y));
        if falling {
            self.y = self.b.y.round() as i32;
            self.bound();
        }
    }
    fn paint(&self, win: &PetWindow, panel: &Panel) -> std::io::Result<()> {
        let p =
            art::draw(&self.b, self.n as _, self.accent).ok_or(std::io::ErrorKind::OutOfMemory)?;
        if panel.window().is_visible() {
            let pixels = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                p.data(),
                p.width(),
                p.height(),
            );
            panel.set_portrait(slint::Image::from_rgba8_premultiplied(pixels));
        }
        let (left, top) = self.displayed();
        win.paint(&p, left, top)
    }
}
fn home(n: i32) -> Position {
    let r = area(0, 0);
    (r.right - n - 44, r.bottom - n - 48, n)
}
fn action_icons(future: bool) -> Result<slint::ModelRc<slint::Image>, String> {
    let mut icons = Vec::new();
    for (i, pose) in POSES.into_iter().chain([Pose::Held]).enumerate() {
        let mut b = Body {
            future,
            dangle: i != 5,
            ..Body::default()
        };
        b.sample(pose);
        b.tick(pose.duration().min(2.2) * 0.5, [0.; 2], false);
        let p = art::draw(&b, 96, 0xf7ad36).ok_or("动作缩略图生成失败")?;
        icons.push(slint::Image::from_rgba8_premultiplied(
            slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(p.data(), 96, 96),
        ));
    }
    Ok(slint::ModelRc::new(slint::VecModel::from(icons)))
}

fn main() {
    if let Err(e) = start() {
        if std::env::args().any(|a| a == "--smoke" || a == "--measure") {
            std::process::exit(1)
        }
        let msg: Vec<u16> = format!("{e}\0").encode_utf16().collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                msg.as_ptr(),
                windows_sys::w!("LumiPet"),
                MB_ICONERROR,
            );
        }
    }
}
fn start() -> Result<(), Box<dyn std::error::Error>> {
    let measure = std::env::args().any(|a| a == "--measure");
    let smoke = measure || std::env::args().any(|a| a == "--smoke");
    let dir = if smoke {
        std::env::temp_dir().join(format!(
            "LumiPet-smoke-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ))
    } else {
        PathBuf::from(std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA 缺失")?)
            .join("LumiPet-Prototype")
    };
    // 单实例持有独占文件句柄，进程退出自动解锁。调试验证使用单独目录。
    fs::create_dir_all(&dir)?;
    use std::os::windows::fs::OpenOptionsExt;
    let _guard = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .share_mode(0)
        .open(dir.join("instance.lock"))
        .map_err(|e| format!("请确认桌宠未运行且目录可写。{e}"))?;
    let mut locked = false;
    let (x, y, n) = match load(&dir.join("position.txt")) {
        Ok(p) => p,
        Err(e) => {
            locked = e.kind() != std::io::ErrorKind::NotFound;
            home(160)
        }
    };
    let file = dir.join("sprout.txt");
    if !file.exists() {
        fs::write(file, "ffbf55 1.0")?;
    }
    let mut life = life::Life::new();
    let saved_habit = habit(&dir.join("habit.txt"));
    let bad_habit = saved_habit.is_err();
    let mut stored = saved_habit.unwrap_or_default();
    if let Some(n) = stored {
        life.learn = true;
        life.likes = n;
    }
    art::prepare()?;
    let panel = Panel::new()?;
    let icons = [action_icons(false)?, action_icons(true)?];
    let future = std::env::args().any(|arg| arg == "--future");
    panel.set_future(future);
    panel.set_icons(icons[future as usize].clone());
    let win = PetWindow::new()?;
    let mut s = Scene {
        flight: (0, 0),
        b: Body {
            future,
            ..Body::default()
        },
        x,
        y,
        n,
        accent: 0xffbf55,
    };
    s.bound();
    let active = unsafe { GetForegroundWindow() };
    s.paint(&win, &panel)?;
    win.show();
    let tray = win.tray(true);
    let (tx, rx, worker) = worker(dir.clone(), locked);
    tx.send(Job::Reload)?;
    panel
        .window()
        .on_close_requested(|| slint::CloseRequestResponse::HideWindow);
    panel.on_action(|i| native::command(i as usize));
    if !tray || locked || bad_habit {
        panel.show()?;
    }
    let timer = std::rc::Rc::new(slint::Timer::default());
    let clock = std::rc::Rc::downgrade(&timer);
    let mut fast = false;
    let mut last = Instant::now();
    let mut frame = 0u64;
    let epoch = Instant::now();
    let mut phase: usize = 0;
    let timings = std::rc::Rc::new(std::cell::RefCell::new([const { Vec::<f32>::new() }; 4]));
    let samples = timings.clone();
    let mut idle_key = None;
    let mut desktop = Desktop::default();
    let mut smoke_anchor = (0, 0);
    let mut scenes = scenes::Scenes::default();
    let mut seq = 0;
    let mut hidden = false;
    let mut pass = false;
    let mut tray_ok = tray;

    let mut idle = 0.;
    let mut dirty = None;
    let mut feedback = String::new();
    let mut clear_at = None;
    let mut reloading = false;
    let mut err = false;
    let result = std::rc::Rc::new(std::cell::Cell::new(false));
    let passed = result.clone();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(32),
        move || {
            let elapsed = last.elapsed().as_secs_f32();
            let dt = elapsed.min(0.08);
            last = Instant::now();
            frame += 1;
            let mut redraw = false;
            if clear_at.is_some_and(|end| last >= end) {
                feedback.clear();
                clear_at = None;
            }
            for reply in rx.try_iter() {
                clear_at = Some(last + Duration::from_millis(2400));
                match reply {
                    Reply::HabitSaved => feedback = "习惯设置已保存".into(),
                    Reply::Profile(c, f) => {
                        s.accent = c;
                        s.b.breath = f;
                        redraw = true;
                        if reloading {
                            feedback = "已重载角色参数".into();
                            reloading = false;
                        }
                    }
                    Reply::Error(e) => {
                        clear_at = None;
                        reloading = false;
                        feedback = e;
                        let _ = panel.show();
                    }
                    Reply::Saved => feedback = "位置和大小已保存".into(),
                }
            }
            if bad_habit {
                feedback = "habit.txt 无法读取，习惯仅本次生效，请备份原件后重启".into()
            }
            if locked {
                feedback = "position.txt 异常，已保留原件并暂停保存".into()
            }
            // 非激活窗口在指针越界时可能收不到完整移动序列。只在按下期间补采位置。
            let origin = s.displayed();
            let mut queue = events();
            if measure && phase == 4 {
                // 测试窗口自行处理拖动轨迹，不触碰真实鼠标或其他窗口。
                let t = epoch.elapsed().as_secs_f32() - 36.;
                if s.b.press.is_none() {
                    queue.push(Event::Down(x + 80, y + 80));
                }
                queue.push(Event::Move(
                    x + 80 - (60. * (1. - (t * 3.).cos())) as i32,
                    y + 80 - (25. * (1. - (t * 6.).cos())) as i32,
                ));
            }
            if !smoke
                && s.b.press.is_some()
                && !queue
                    .iter()
                    .any(|e| matches!(e, Event::Lost | Event::Up(..) | Event::Down(..)))
            {
                let p = cursor();
                queue.push(Event::Move(p.x, p.y));
                if !native::left_pressed() {
                    queue.push(Event::Up(p.x, p.y));
                }
            }
            for event in queue {
                redraw = true;
                match event {
                    Event::Tray => {
                        tray_ok = win.tray(true);
                        if !tray_ok {
                            pass = win.pass_through(false);
                            hidden = false;
                            win.show();
                            let _ = panel.show();
                        }
                    }
                    Event::Down(x, y) => {
                        let (left, top) = s.displayed();
                        s.b.down(x, y, left, top);
                    }
                    Event::Move(x, y) => {
                        if let Some((left, top)) = s.b.drag(x, y, s.n) {
                            desktop.detach();
                            let delta = (s.displayed().0 - left) as f32;
                            s.flight = (0, 0);
                            if delta.abs() > 0.5 {
                                s.b.tilt =
                                    (s.b.tilt * 0.55 + delta / (s.n as f32 * 0.16)).clamp(-1., 1.);
                            }
                            s.x = left;
                            s.y = top;
                            s.bound();
                        }
                    }
                    Event::Lost => {
                        if s.b.press.is_some() {
                            s.b.reset_motion(s.y);
                            dirty = Some(last)
                        }
                    }
                    Event::Up(x, y) => {
                        if s.b.press.is_some() {
                            let floor = s.bound();
                            let head = s.head(x, y);
                            let dragged = s.b.dragging;
                            s.b.release(s.y, floor, s.n, head);
                            if dragged && !smoke {
                                desktop.try_attach(&mut s, win.0);
                            }
                            life.respond(head && !dragged);
                            dirty = Some(last)
                        }
                    }
                    Event::Zoom(d) => {
                        desktop.detach();
                        s.zoom(d);
                        dirty = Some(last)
                    }
                    Event::Action(i) => {
                        if matches!(i, 2 | 10..=17 | 23 | 40..=49 | 56 | 57 | 59 | 60 | 61 | 80..=108) {
                            scenes.active = None;
                        }
                        match i {
                            1 => {
                                let _ = panel.show();
                            }
                            2 => {
                                pass = win.pass_through(false);
                                hidden = false;
                                win.show();
                                desktop.detach();
                                (s.x, s.y, s.n) = home(s.n);
                                s.b.reset_motion(s.y);
                                s.b.reset();
                                s.bound();
                                dirty = Some(last)
                            }
                            3 => {
                                if dirty.is_some() {
                                    let _ = tx.send(Job::Save((s.x, s.y, s.n)));
                                }
                                let _ = slint::quit_event_loop();
                                return;
                            }
                            10..=17 => {
                                s.b.reset_motion(s.y);
                                if i == 15 {
                                    s.b.dangle = false;
                                }
                                s.b.sample(POSES[i - 10]);
                            }
                            80..=83 => {
                                s.b.reset_motion(s.y);
                                s.b.sample(POSES[i - 61]);
                            }
                            84 => {
                                s.b.reset_motion(s.y);
                                s.b.dangle = true;
                                s.b.sample(Pose::Held);
                            }
                            85..=108 => {
                                s.b.reset_motion(s.y);
                                s.b.sample(POSES[i - 62]);
                            }
                            20 => s.b.paused = !s.b.paused,
                            21 => {
                                s.b.paused = true;
                                s.frame(1. / 30., pass);
                            }
                            22 => s.b.repeat = !s.b.repeat,
                            23 => s.b.reset(),
                            24..=27 => s.b.speed = [0.25, 0.5, 1., 2.][i - 24],
                            28 | 29 => {
                                desktop.detach();
                                s.zoom(if i == 28 { -1 } else { 1 });
                                dirty = Some(last)
                            }
                            30 => s.b.zones = !s.b.zones,
                            31 => {
                                reloading = true;
                                let _ = tx.send(Job::Reload);
                            }
                            40..=49 => {
                                s.b.reset_motion(s.y);
                                s.b.sample(POSES[i - 32]);
                            }
                            50..=52 => {
                                desktop
                                    .select([Mode::Fixed, Mode::Edge, Mode::Local][i - 50], &mut s);
                                dirty = Some(last);
                            }
                            58 => desktop.select(Mode::Full, &mut s),
                            53 => life.quiet = !life.quiet,
                            54 => {
                                life.learn = !life.learn;
                                life.reset();
                            }
                            55 => {
                                life.reset();
                                if !bad_habit && stored == life.learn.then_some(0) {
                                    let _ = tx.send(Job::Habit(stored));
                                }
                            }
                            56 => s.b.sample(Pose::Think),

                            57 => {
                                s.b.reset();
                                s.b.touch();
                                life.respond(true);
                            }
                            59 => {
                                s.b.future = !s.b.future;
                                s.b.reset_motion(s.y);
                                s.b.reset();
                                panel.set_future(s.b.future);
                                panel.set_icons(icons[s.b.future as usize].clone());
                                if feedback.is_empty() || clear_at.is_some() {
                                    feedback = if s.b.future { "已切换到未来" } else { "已切换到鲸鱼娘" }.into();
                                    clear_at = Some(last + Duration::from_millis(2400));
                                }
                            }
                            60 if tray_ok => {
                                hidden = !hidden;
                                s.b.reset_motion(s.y);
                                s.b.reset();
                                if hidden {
                                    win.hide();
                                } else {
                                    win.show();
                                }
                            }
                            61 if tray_ok => {
                                pass = win.pass_through(!pass);
                                s.b.reset_motion(s.y);
                                s.b.reset();
                            }
                            60 | 61 => {
                                feedback = "托盘不可用，已保持桌宠可操作".into();
                            }
                            62 => {
                                s.b.reduced = !s.b.reduced;
                                s.b.swing = Default::default();
                            }
                            70..=77 if !hidden => {
                                seq += 1;
                                scenes.accept(&mut s.b, seq, i - 70, life.quiet);
                            }
                            32 => {
                                let _ = panel.hide();
                            }
                            _ => {}
                        }
                    }
                }
            }
            if !smoke && (frame == 1 || frame.is_multiple_of(8)) {
                idle = life::idle_seconds().unwrap_or(0.);
            }
            if hidden && !panel.window().is_visible() && !redraw && dirty.is_none() && !smoke {
                return;
            }
            let animate = (s.b.dangle || s.b.future)
                && !s.b.reduced
                && !hidden
                && !s.b.paused
                && matches!(s.b.pose, Pose::Held | Pose::Fall | Pose::Land);
            if animate != fast {
                fast = animate;
                if let Some(timer) = clock.upgrade() {
                    timer.set_interval(Duration::from_millis(if fast { 16 } else { 32 }));
                }
            }
            if s.b.dragging && animate {
                // 合并本次事件循环中的移动消息，按真实窗口位移和物理尺寸采样。
                let n = s.n as f32;
                s.b.swing.advance(
                    [(s.x - origin.0) as f32 / n, (s.y - origin.1) as f32 / n],
                    elapsed,
                );
            }
            let linked = scenes.holds(&mut s.b, life.quiet);
            if !s.b.paused && (!hidden || s.b.preview) {
                let before = s.b.pose;
                if !linked {
                    life.update(&mut s.b, elapsed.min(1.), idle);
                }
                let prev = s.b.pose;
                s.frame(
                    if s.b.preview { dt * s.b.speed } else { dt },
                    pass || measure,
                );
                if prev != Pose::Pet && s.b.pose == Pose::Pet && s.b.reason == "头部互动" {
                    life.respond(true);
                }

                redraw |= before != s.b.pose
                    || match s.b.pose {
                        Pose::Idle | Pose::Watch if s.b.walk == 0. => {
                            idle_key != Some(art::idle_key(&s.b))
                                || art::needs_continuous_redraw(&s.b)
                                || (!s.b.reduced && frame.is_multiple_of(2))
                        }
                        Pose::Sleep => !s.b.reduced && frame.is_multiple_of(5),
                        _ => true,
                    };
            }
            let current = life.learn.then_some(life.likes);
            if !bad_habit && current != stored {
                let _ = tx.send(Job::Habit(current));
                stored = current;
            }
            if !hidden {
                redraw |= desktop.tick(&mut s, dt, life.busy() || linked);
            }
            idle_key = if matches!(s.b.pose, Pose::Idle | Pose::Watch) && s.b.walk == 0. {
                Some(art::idle_key(&s.b))
            } else {
                None
            };
            if dirty.is_some_and(|t: Instant| t.elapsed() > Duration::from_millis(400))
                && !s.b.dragging
                && s.b.pose != Pose::Fall
            {
                dirty = None;
                let _ = tx.send(Job::Save((s.x, s.y, s.n)));
            }
            if redraw
                && (!hidden || panel.window().is_visible())
                && let Err(e) = s.paint(&win, &panel)
                && !err
            {
                clear_at = None;
                feedback = format!("绘制失败 {e}");
                let _ = panel.show();
                err = true;
            }
            if panel.window().is_visible() {
                panel.set_pose(
                    if s.b.pose == Pose::Held {
                        if s.b.dangle {
                            "倒 U 拎起"
                        } else {
                            "腰侧拎起"
                        }
                    } else {
                        NAMES[s.b.pose as usize]
                    }
                    .into(),
                );
                panel.set_dangle(s.b.dangle);
                panel.set_manual(s.b.preview || linked);
                panel.set_progress(if s.b.preview {
                    (s.b.age / s.b.pose.duration()).clamp(0., 1.)
                } else {
                    0.
                });
                panel.set_linked(scenes.active.map_or(-1, |i| i as i32));
                panel.set_absent(hidden);
                panel.set_pass(pass);
                panel.set_reduced(s.b.reduced);
                panel.set_size_label(format!("{} px", s.n).into());
                panel.set_mode(desktop.mode as i32);
                panel.set_rate(
                    [0.25, 0.5, 1., 2.]
                        .iter()
                        .position(|&r| r == s.b.speed)
                        .unwrap_or(2) as i32,
                );
                panel.set_state_text(
                    format!(
                        "{}  {:.2} s  ·  {}×  ·  {}\n空闲 {:.0} 秒　摸头 {} 次　未回应 {} 次",
                        NAMES[s.b.pose as usize],
                        s.b.age,
                        s.b.speed,
                        s.b.reason,
                        idle,
                        life.likes,
                        life.missed
                    )
                    .into(),
                );
                panel.set_activity(format!("{} · {}", desktop.label(), life.label(&s.b)).into());
                panel.set_quiet(life.quiet);
                panel.set_learn(life.learn);
                panel.set_feedback(feedback.clone().into());
                panel.set_stopped(s.b.paused);
                panel.set_looping(s.b.repeat);
                panel.set_zones(s.b.zones);
            }
            if measure {
                let seconds = epoch.elapsed().as_secs();
                if phase > 0 {
                    samples.borrow_mut()[phase - 1].push(elapsed * 1000.);
                }
                if seconds >= 48 {
                    native::command(3);
                } else if seconds >= 36 && phase == 3 {
                    native::command(60);
                    phase = 4;
                } else if seconds >= 24 && phase == 2 {
                    native::command(60);
                    phase = 3;
                } else if seconds >= 12 && phase == 1 {
                    native::command(45);
                    phase = 2;
                } else if phase == 0 {
                    native::command(22);
                    native::command(10);
                    phase = 1;
                }
            } else if smoke {
                if frame == 3 {
                    // SAFETY: 只在自测进程查询对应窗口的可见命中，不注入系统输入。
                    let ok = unsafe {
                        WindowFromPoint(POINT {
                            x: s.x + 80,
                            y: s.y + 80,
                        }) == win.0
                            && WindowFromPoint(POINT {
                                x: s.x + 1,
                                y: s.y + 1,
                            }) != win.0
                            && GetForegroundWindow() == active
                    };
                    passed.set(ok && tray);
                    native::command(1);
                }
                if (6..=9).contains(&frame)
                    && let Some(path) = std::env::var_os("LUMIPET_PANEL")
                {
                    let shot = panel.window().take_snapshot().unwrap();
                    let mut image = tiny_skia::Pixmap::new(shot.width(), shot.height()).unwrap();
                    image.data_mut().copy_from_slice(shot.as_bytes());
                    image
                        .save_png(PathBuf::from(path).join(format!("panel-{}.png", frame - 6)))
                        .unwrap();
                    if frame == 7 {
                        for page in [1, 2] {
                            panel.set_page(page);
                            let image = panel.window().take_snapshot().unwrap();
                            let mut out =
                                tiny_skia::Pixmap::new(image.width(), image.height()).unwrap();
                            out.data_mut().copy_from_slice(image.as_bytes());
                            out.save_png(
                                PathBuf::from(std::env::var_os("LUMIPET_PANEL").unwrap())
                                    .join(format!("action-{page}.png")),
                            )
                            .unwrap();
                        }
                        panel.set_page(0);
                    }
                    panel.set_tab(((frame - 5) % 4) as i32);
                }
                if frame == 7 {
                    passed.set(passed.get() && panel.window().is_visible());
                    panel.invoke_action(12);
                    panel.invoke_action(20);
                    panel.invoke_action(21);
                }
                if frame == 10 {
                    passed.set(passed.get() && s.b.pose == Pose::Pet && s.b.paused && s.b.age > 0.);
                    native::command(32);
                    native::command(23);
                }
                if frame == 15 {
                    passed.set(passed.get() && !panel.window().is_visible() && !err);
                    // SAFETY: 自测仅向本进程的桌宠 HWND 同步发送客户区坐标。
                    unsafe {
                        SendMessageW(win.0, WM_LBUTTONDOWN, 1, (65 << 16) | 80);
                        SendMessageW(win.0, WM_LBUTTONUP, 0, (65 << 16) | 80);
                    }
                }
                if frame == 17 {
                    passed.set(passed.get() && s.b.pose == Pose::Pet);
                    unsafe {
                        SendMessageW(win.0, WM_LBUTTONDOWN, 1, (80 << 16) | 80);
                        SendMessageW(win.0, WM_MOUSEMOVE, 1, (45 << 16) | 50);
                        SendMessageW(win.0, WM_LBUTTONUP, 0, (45 << 16) | 50);
                    }
                }
                if frame == 19 {
                    passed.set(passed.get() && matches!(s.b.pose, Pose::Fall | Pose::Land));
                }
                if frame == 45 {
                    native::command(54);
                    native::command(53);
                    native::command(23);
                    idle = 31.;
                }
                if frame == 48 {
                    passed.set(passed.get() && life.learn && life.quiet && s.b.pose == Pose::Doze);
                    s.b.age = 2.;
                    idle = 91.;
                }
                if frame == 50 {
                    passed.set(passed.get() && s.b.pose == Pose::Sleep);
                    idle = 0.;
                }
                if frame == 53 {
                    passed.set(passed.get() && s.b.pose == Pose::Wake);
                    native::command(53);
                    native::command(54);
                }
                if frame == 56 {
                    panel.invoke_action(43);
                }
                if frame == 59 {
                    passed.set(passed.get() && s.b.pose == Pose::Eat);
                    panel.invoke_action(47);
                }
                if frame == 62 {
                    passed.set(passed.get() && s.b.pose == Pose::Hearts && !err);
                    passed.set(passed.get() && s.b.press.is_none() && !s.b.dragging && !err);
                    native::command(72);
                }
                if frame == 65 {
                    passed.set(passed.get() && s.b.pose == Pose::Music);
                    native::command(73);
                    native::command(61);
                }
                if frame == 68 {
                    // SAFETY: 只查询测试实例自己的命中和可见性。
                    passed.set(
                        passed.get()
                            && pass
                            && unsafe {
                                WindowFromPoint(POINT {
                                    x: s.x + 80,
                                    y: s.y + 80,
                                }) != win.0
                            },
                    );
                    native::command(60);
                }
                if frame == 71 {
                    passed.set(passed.get() && hidden && unsafe { IsWindowVisible(win.0) == 0 });
                    native::command(60);
                    native::command(61);
                }
                if frame == 74 {
                    passed.set(
                        passed.get() && !pass && !hidden && unsafe { IsWindowVisible(win.0) != 0 },
                    );
                    panel.invoke_action(15);
                }
                if frame == 77 {
                    passed.set(passed.get() && s.b.pose == Pose::Held && !s.b.dangle);
                    panel.invoke_action(84);
                }
                if frame == 80 {
                    passed.set(passed.get() && s.b.pose == Pose::Held && s.b.dangle);
                    panel.invoke_action(83);
                }
                if frame == 83 {
                    passed.set(passed.get() && s.b.pose == Pose::Gift);
                    panel.invoke_action(59);
                }
                if frame == 86 {
                    passed.set(passed.get() && s.b.future != future && panel.get_future() == s.b.future);
                    panel.invoke_action(59);
                }
                if frame == 89 {
                    passed.set(passed.get() && s.b.future == future && panel.get_future() == future);
                    let r = area(s.x + s.n / 2, s.y + s.n / 2);
                    smoke_anchor = ((r.left + r.right - s.n) / 2, r.bottom - s.n);
                    (s.x, s.y) = smoke_anchor;
                    // 临时测试落点不触发保存，保留前面实际拖放的持久化断言。
                    desktop.select(Mode::Local, &mut s);
                    panel.invoke_action(107);
                }
                if frame == 90 {
                    s.b.age = 2.2;
                }
                if matches!(frame, 91 | 92 | 94) {
                    let mut rect = RECT::default();
                    // SAFETY: 仅读取本次自测创建的桌宠窗口。
                    let found = unsafe { GetWindowRect(win.0, &mut rect) } != 0;
                    let pos = (rect.left, rect.top);
                    let moved = match frame {
                        91 => pos.1 < smoke_anchor.1 && (s.x, s.y) == smoke_anchor,
                        92 => pos == smoke_anchor,
                        _ => pos.1 == smoke_anchor.1 && (pos.0 - smoke_anchor.0).abs() == s.n,
                    };
                    passed.set(passed.get() && found && pos == s.displayed() && moved);
                }
                if frame == 91 {
                    s.b.age = 4.6;
                }
                if frame == 92 {
                    panel.invoke_action(101);
                }
                if frame == 93 {
                    s.b.age = 2.6;
                }
                if frame == 94 {
                    native::command(3);
                }
            }
        },
    );
    slint::run_event_loop_until_quit()?;
    drop(timer);
    if measure {
        let mut report = String::new();
        for (name, values) in ["Idle", "Bubbles", "Hidden", "Drag"]
            .into_iter()
            .zip(timings.borrow_mut().iter_mut())
        {
            if values.is_empty() {
                return Err("缺少场景数据".into());
            }
            values.sort_by(f32::total_cmp);
            report.push_str(&format!(
                "{} {} {:.2} {:.2}\n",
                name,
                values.len(),
                values[values.len() / 2],
                values[values.len() * 95 / 100]
            ));
        }
        fs::write(dir.join("timing.txt"), report)?;
    }
    worker.join().map_err(|_| "保存线程异常")?;
    if smoke
        && !measure
        && (!result.get()
            || dir.join("habit.txt").exists()
            || load(&dir.join("position.txt")).ok() != Some((x - 30, y - 3, n)))
    {
        std::process::exit(2)
    }
    Ok(())
}
