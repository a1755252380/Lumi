use crate::{Scene, behavior::Pose, native::area};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    Fixed,
    Edge,
    Local,
    Full,
}
struct Perch {
    h: HWND,
    pid: u32,
    offset: i32,
}
#[derive(Default)]
pub struct Desktop {
    pub mode: Mode,
    perch: Option<Perch>,
    anchor: i32,
    dir: i32,
    step: f32,
    rest: f32,
    check: f32,
    vertical: i32,
    vertical_step: f32,
    travel: Option<Travel>,
}
// 实际脚底位于画布的 140/160，落脚点不以透明窗口底部计算。
fn seat(r: RECT, work: RECT, n: i32, offset: i32) -> Option<(i32, i32)> {
    let left = r.left.max(work.left);
    let right = r.right.min(work.right);
    let y = r.top - n * 7 / 8;
    if right - left < n || y < work.top || y + n > work.bottom {
        return None;
    }
    Some(((r.left + offset).clamp(left, right - n), y))
}
fn bounds(r: RECT, n: i32, x: i32, y: i32) -> (i32, i32) {
    (
        x.clamp(r.left, (r.right - n).max(r.left)),
        y.clamp(r.top, (r.bottom - n).max(r.top)),
    )
}
fn target(h: HWND) -> Option<(RECT, u32)> {
    // SAFETY: 只查询公开窗口几何与归属，不读取标题、内容，也不操作其他窗口。
    unsafe {
        let mut r = RECT::default();
        let mut pid = 0;
        if h.is_null()
            || IsWindowVisible(h) == 0
            || IsIconic(h) != 0
            || IsZoomed(h) != 0
            || GetWindowLongW(h, GWL_STYLE) as u32 & WS_CAPTION != WS_CAPTION
            || GetWindowRect(h, &mut r) == 0
            || GetWindowThreadProcessId(h, &mut pid) == 0
        {
            return None;
        }
        Some((r, pid))
    }
}
impl Perch {
    fn locate(&self, n: i32) -> Option<(i32, i32)> {
        let (r, id) = target(self.h)?;
        if id != self.pid {
            return None;
        }
        let x = (r.left + self.offset + n / 2).clamp(r.left, (r.right - 1).max(r.left));
        seat(r, area(x, r.top + 1), n, self.offset)
    }
}
// 固定和停靠仅上下浮动；其他模式允许顺风漂移。终点始终是起飞时的锚点。
fn balloon_offset(s: &Scene, r: RECT, mode: Mode, anchor: i32) -> (i32, i32) {
    use crate::motion::ease;
    let t = s.b.age;
    let lift = ease((t - 0.68) / 1.43) * ease((4.39 - t) / 1.32);
    let n = s.n as f32;
    let available = (s.y - r.top).max(0) as f32;
    let (height, drift) = match mode {
        Mode::Fixed => (n * 0.92, 0.),
        Mode::Local => (n, n * 0.65),
        Mode::Edge => (n * 1.55, n * 0.85),
        Mode::Full => (
            available * 0.86,
            ((r.right - r.left - s.n).max(0) as f32 * 0.34).min(3. * n),
        ),
    };
    let (lo, hi) = horizontal_range(r, s.n, mode, anchor);
    let dir = if s.x - lo > hi - s.x { -1. } else { 1. };
    let wind = 0.70 + 0.30 * ((t - 1.4) * 2.9).sin();
    let x = (s.x + (dir * drift * wind * lift).round() as i32).clamp(lo, hi);
    let rise = height.min(available) * lift * (0.97 + 0.03 * (t * 4.1).sin());
    (x - s.x, -(rise.round() as i32))
}

fn horizontal_range(r: RECT, n: i32, mode: Mode, anchor: i32) -> (i32, i32) {
    let right = (r.right - n).max(r.left);
    if mode == Mode::Local {
        (
            (anchor - n).clamp(r.left, right),
            (anchor + n).clamp(r.left, right),
        )
    } else {
        (r.left, right)
    }
}

// 三次换步分别发生在扫帚外推时，收帚时站定。
fn sweep_progress(age: f32) -> f32 {
    [(0.40, 0.91), (1.13, 1.62), (1.84, 2.30)]
        .into_iter()
        .map(|(a, b)| crate::motion::ease((age - a) / (b - a)))
        .sum::<f32>()
        / 3.
}

struct Travel {
    pose: Pose,
    start: (i32, i32),
    end: (i32, i32),
    age: f32,
    size: i32,
    begin: f32,
}
impl Travel {
    fn new(s: &Scene, r: RECT, mode: Mode, anchor: i32) -> Self {
        let (lo, hi) = horizontal_range(r, s.n, mode, anchor);
        let mut end_x = if s.x - lo > hi - s.x { lo } else { hi };
        let sweeping = s.b.pose == Pose::Sweep;
        if sweeping {
            // 一轮只清扫一小段，下一轮继续，靠边后折返。
            let limit = s.n * 3 / 2;
            let dir = if s.b.face_left { -1 } else { 1 };
            let ahead = (s.x + dir * limit).clamp(lo, hi);
            end_x = if (ahead - s.x).abs() < s.n / 3 {
                (s.x - dir * limit).clamp(lo, hi)
            } else {
                ahead
            };
        }
        let bottom = (r.bottom - s.n).max(r.top);
        let end_y = if mode == Mode::Full && !sweeping {
            if s.y - r.top > bottom - s.y {
                r.top
            } else {
                bottom
            }
        } else {
            s.y
        };
        Self {
            pose: s.b.pose,
            start: (s.x, s.y),
            end: (end_x, end_y),
            age: s.b.age,
            size: s.n,
            begin: if sweeping {
                s.b.age
            } else {
                s.b.age.max(crate::behavior::RUN_START)
            },
        }
    }
    fn advance(&mut self, s: &mut Scene) {
        let t = s.b.age;
        self.age = t;
        if self.pose == Pose::Sweep {
            let u = (sweep_progress(t) - sweep_progress(self.begin)).max(0.);
            s.x = self.start.0 + ((self.end.0 - self.start.0) as f32 * u).round() as i32;
            if self.start.0 != self.end.0 {
                s.b.face_left = self.end.0 < self.start.0;
            }
            return;
        }
        let end = crate::behavior::RUN_END + 0.45;
        if self.begin >= end {
            return;
        }
        let u = ((t - self.begin) / (end - self.begin)).clamp(0., 1.);
        // 匀速跑动，两端短暂加减速；按动作时钟计算以支持暂停、倍速和单步。
        let p = if u < 0.1 {
            5. * u * u
        } else if u > 0.9 {
            0.9 - 5. * (1. - u).powi(2)
        } else {
            u - 0.05
        };
        let at = |a: i32, b: i32| a + ((b - a) as f32 * p / 0.9).round() as i32;
        s.x = at(self.start.0, self.end.0);
        s.y = at(self.start.1, self.end.1);
        if self.start.0 != self.end.0 {
            s.b.face_left = self.end.0 < self.start.0;
        }
    }
}
impl Desktop {
    pub fn detach(&mut self) {
        self.travel = None;
        self.perch = None;
        self.mode = Mode::Fixed;
    }
    pub fn label(&self) -> &'static str {
        if self.perch.is_some() {
            "窗口停靠"
        } else {
            match self.mode {
                Mode::Fixed => "固定",
                Mode::Edge => "沿边巡游",
                Mode::Local => "附近活动",
                Mode::Full => "全屏活动",
            }
        }
    }
    pub fn select(&mut self, mode: Mode, s: &mut Scene) {
        self.perch = None;
        self.mode = mode;
        self.anchor = s.x;
        self.travel = None;
        self.vertical = -1;
        self.vertical_step = 0.;
        self.rest = 0.;
        self.step = 0.;
        self.dir = 1;
        s.b.walk = 0.;
        s.b.reset_motion(s.y);
        if mode == Mode::Edge {
            s.y = s.bound();
        }
    }
    pub fn try_attach(&mut self, s: &mut Scene, pet: HWND) -> bool {
        let n = s.n;
        let foot = s.y + 7 * n / 8;
        // 在脚下查找可见根窗口。安全余量覆盖透明边和标题栏上方的调整大小边框。
        let pt = POINT {
            x: s.x + n / 2,
            y: foot + n / 5,
        };
        let h = unsafe { GetAncestor(WindowFromPoint(pt), GA_ROOT) };
        if h == pet {
            return false;
        }
        let Some((r, pid)) = target(h) else {
            return false;
        };
        if (foot - r.top).abs() > n / 6 {
            return false;
        }
        let perch = Perch {
            h,
            pid,
            offset: s.x - r.left,
        };
        let Some((x, y)) = perch.locate(n) else {
            return false;
        };
        self.select(Mode::Fixed, s);
        self.perch = Some(perch);
        (s.x, s.y) = (x, y);
        s.b.enter(Pose::Land, "窗口停靠");
        true
    }
    pub fn tick(&mut self, s: &mut Scene, dt: f32, busy: bool) -> bool {
        let changed = self.tick_ground(s, dt, busy);
        let old = s.flight;
        if s.b.pose != Pose::Balloon || s.b.reduced {
            s.flight = (0, 0);
        } else if s.b.press.is_none() {
            let r = area(s.x + s.n / 2, s.y + s.n / 2);
            s.flight = balloon_offset(s, r, self.mode, self.anchor);
        }
        changed || old != s.flight
    }
    fn tick_ground(&mut self, s: &mut Scene, dt: f32, busy: bool) -> bool {
        let travelling = matches!(s.b.pose, Pose::Butterfly | Pose::Sweep)
            && !s.b.reduced
            && self.mode != Mode::Fixed;
        let finished = !travelling && self.travel.take().is_some();
        if finished {
            self.check = 0.;
        }
        self.check -= dt;
        let old = (s.x, s.y);
        if s.b.press.is_some() {
            return false;
        }
        if let Some(p) = &self.perch {
            if let Some(pos) = p.locate(s.n) {
                (s.x, s.y) = pos;
                if old != pos {
                    s.orient(area(s.x + s.n / 2, s.y + s.n / 2));
                }
            } else {
                self.select(Mode::Fixed, s);
                let floor = s.bound();
                s.b.y = s.y as f32;
                s.b.floor = floor.min(s.y + s.n) as f32;
                s.b.preview = false;
                s.b.enter(Pose::Fall, "停靠失效");
            }
            return old != (s.x, s.y);
        }
        let mut turned = finished;
        if travelling {
            s.b.walk = 0.;
            if self.check <= 0.
                || self
                    .travel
                    .as_ref()
                    .is_none_or(|c| c.pose != s.b.pose || c.age > s.b.age || c.size != s.n)
            {
                self.check = 0.5;
                let r = area(s.x + s.n / 2, s.y + s.n / 2);
                (s.x, s.y) = bounds(r, s.n, s.x, s.y);
                if self.travel.as_ref().is_none_or(|c| {
                    c.pose != s.b.pose
                        || c.age > s.b.age
                        || c.size != s.n
                        || bounds(r, s.n, c.end.0, c.end.1) != c.end
                        || old != (s.x, s.y)
                }) {
                    self.travel = Some(Travel::new(s, r, self.mode, self.anchor));
                }
            }
            if let Some(c) = &mut self.travel {
                let facing = s.b.face_left;
                c.advance(s);
                turned |= facing != s.b.face_left;
            }
            return old != (s.x, s.y) || turned;
        }
        if self.check <= 0. {
            self.check = 0.5;
            let r = area(s.x + s.n / 2, s.y + s.n / 2);
            (s.x, s.y) = bounds(r, s.n, s.x, s.y);
            turned |= s.orient(r);
            if self.mode == Mode::Edge {
                s.y = (r.bottom - s.n).max(r.top)
            }
            if old != (s.x, s.y) {
                self.anchor = s.x;
                s.b.reset_motion(s.y);
            }
        }
        s.b.walk = 0.;
        if self.mode == Mode::Fixed
            || s.b.preview
            || s.b.paused
            || s.b.pose != Pose::Idle
            || s.b.near
            || busy
        {
            return turned || old != (s.x, s.y);
        }
        self.rest -= dt;
        if self.rest > 0. {
            return turned || old != (s.x, s.y);
        }
        let r = area(s.x + s.n / 2, s.y + s.n / 2);
        let radius = if self.mode == Mode::Local {
            s.n
        } else {
            r.right - r.left
        };
        let lo = r.left.max(self.anchor - radius);
        let hi = (r.right - s.n).min(self.anchor + radius);
        if hi <= lo {
            return turned || old != (s.x, s.y);
        }
        self.step += dt * s.n as f32 * 0.38;
        let d = self.step.floor() as i32;
        self.step -= d as f32;
        s.x = (s.x + self.dir * d).clamp(lo, hi);
        if self.mode == Mode::Full {
            self.vertical_step += dt * s.n as f32 * 0.21;
            let dy = self.vertical_step.floor() as i32;
            self.vertical_step -= dy as f32;
            let bottom = (r.bottom - s.n).max(r.top);
            s.y = (s.y + self.vertical * dy).clamp(r.top, bottom);
            if s.y == r.top {
                self.vertical = 1;
            } else if s.y == bottom {
                self.vertical = -1;
            }
        }
        turned |= s.orient(r);
        s.b.walk = self.dir as f32;
        if (self.dir > 0 && s.x == hi) || (self.dir < 0 && s.x == lo) {
            if self.mode == Mode::Edge && !s.b.reduced {
                s.b.walk = 0.;
                s.b.enter(Pose::Peek, "沿边探头");
            }
            self.dir = -self.dir;
            self.rest = 2.5;
        }
        turned || old != (s.x, s.y)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: i32, y: i32, w: i32, h: i32) -> RECT {
        RECT {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        }
    }
    #[test]
    fn negative_monitor() {
        let r = rect(-1920, -40, 1920, 1080);
        assert_eq!(bounds(r, 240, 33, 1512), (-240, 800));
        assert_eq!(
            seat(rect(-1600, 400, 640, 400), r, 240, 700),
            Some((-1200, 190))
        );
    }
    #[test]
    fn no_title_overlap() {
        let r = rect(0, 0, 1920, 1080);
        assert!(seat(rect(12, 10, 800, 600), r, 160, 0).is_none());
        assert!(seat(rect(12, 200, 120, 600), r, 160, 0).is_none());
    }
    #[test]
    fn removed_monitor() {
        assert_eq!(bounds(rect(0, 0, 1280, 720), 160, -2010, -5), (0, 0));
    }
}

#[cfg(test)]
mod integration {
    use super::*;
    use crate::behavior::Body;
    use std::ptr::null_mut;
    fn scene() -> Scene {
        Scene {
            flight: (0, 0),
            x: 320,
            y: 260,
            n: 160,
            b: Body::default(),
            accent: 0xffbf55,
        }
    }
    #[test]
    fn balloon_and_sweep_follow_modes() {
        let mut s = scene();
        let r = area(s.x + s.n / 2, s.y + s.n / 2);
        let start = ((r.left + r.right - s.n) / 2, r.bottom - s.n);
        let mut d = Desktop::default();
        for mode in [Mode::Fixed, Mode::Local, Mode::Edge, Mode::Full] {
            (s.x, s.y) = start;
            d.select(mode, &mut s);
            s.b.sample(Pose::Balloon);
            for age in [0., 1.5, 2.4, 3.5, 4.7] {
                s.b.age = age;
                d.tick(&mut s, 0.03, false);
                assert_eq!((s.x, s.y), start);
                let (x, y) = s.displayed();
                assert_eq!((x, y), bounds(r, s.n, x, y));
                if age == 2.4 {
                    assert!(y < start.1 - s.n / 2);
                }
                if mode == Mode::Fixed {
                    assert_eq!(x, start.0);
                }
                if age == 4.7 {
                    assert_eq!((x, y), start);
                }
            }
            s.b.age = 2.;
            d.tick(&mut s, 0.03, false);
            let pos = s.displayed();
            s.b.paused = true;
            d.tick(&mut s, 1., false);
            assert_eq!(s.displayed(), pos);
            s.b.paused = false;
            s.b.reduced = true;
            d.tick(&mut s, 0.03, false);
            assert_eq!(s.displayed(), start);
            s.b.reduced = false;
            s.b.sample(Pose::Sweep);
            let mut steps = vec![];
            for age in [0., 0.92, 1.1, 1.63, 2.4, 3.9] {
                s.b.age = age;
                d.tick(&mut s, 0.03, false);
                steps.push(s.x);
                assert_eq!(s.y, start.1);
                if mode == Mode::Local {
                    assert!((s.x - start.0).abs() <= s.n);
                }
            }
            assert_eq!(steps[1], steps[2]);
            assert_eq!(steps[4], steps[5]);
            if mode == Mode::Fixed {
                assert_eq!(steps[0], steps[5]);
            } else {
                assert!(steps[0] != steps[1] && steps[1] != steps[3] && steps[3] != steps[4]);
            }
        }
    }
    #[test]
    fn flight_and_sweep_preview() {
        use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
        let dir = std::env::var_os("LUMIPET_PREVIEW").map(std::path::PathBuf::from);
        let mut gif = dir.as_ref().map(|d| {
            let file = std::fs::File::create(d.join("flight-sweep.gif")).unwrap();
            let mut enc = gif::Encoder::new(file, 600, 360, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Infinite).unwrap();
            enc
        });
        let work = RECT {
            left: -600,
            top: -360,
            right: 0,
            bottom: 0,
        };
        let mut flying = scene();
        flying.n = 144;
        flying.x = -592;
        flying.y = -144;
        flying.b.sample(Pose::Balloon);
        let mut cleaning = scene();
        cleaning.n = 144;
        cleaning.x = -150;
        cleaning.y = -144;
        cleaning.b.face_left = true;
        cleaning.b.future = true;
        cleaning.b.sample(Pose::Sweep);
        let mut route = Travel::new(&cleaning, work, Mode::Full, cleaning.x);
        for step in 0..101 {
            let t = step as f32 * 0.05;
            flying.b.age = t;
            flying.flight = balloon_offset(&flying, work, Mode::Full, flying.x);
            cleaning.b.age = t;
            route.advance(&mut cleaning);
            let (x, y) = flying.displayed();
            assert_eq!(bounds(work, 144, x, y), (x, y));
            assert_eq!(
                bounds(work, 144, cleaning.x, cleaning.y),
                (cleaning.x, cleaning.y)
            );
            if let Some(enc) = &mut gif {
                let mut canvas = Pixmap::new(600, 360).unwrap();
                canvas.fill(Color::from_rgba8(226, 241, 255, 255));
                for s in [&flying, &cleaning] {
                    let mut b = s.b;
                    if t >= b.pose.duration() {
                        b.enter(Pose::Idle, "结束");
                    }
                    b.clock = t;
                    let sprite = crate::art::draw(&b, 144, s.accent).unwrap();
                    let (x, y) = s.displayed();
                    canvas.draw_pixmap(
                        x - work.left,
                        y - work.top,
                        sprite.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                if step == 44 {
                    canvas
                        .save_png(dir.as_ref().unwrap().join("flight-sweep.png"))
                        .unwrap();
                }
                let mut frame = gif::Frame::from_rgba_speed(600, 360, canvas.data_mut(), 20);
                frame.delay = 5;
                enc.write_frame(&frame).unwrap();
            }
        }
        assert_eq!(flying.displayed(), (-592, -144));
        assert_eq!(cleaning.x, -366);
    }
    #[test]
    fn chase_modes_pause_repeat_and_stop() {
        let mut s = scene();
        let mut d = Desktop::default();
        let r = area(s.x + s.n / 2, s.y + s.n / 2);
        s.x = (r.left + r.right - s.n) / 2;
        s.y = (r.top + r.bottom - s.n) / 2;
        let start = (s.x, s.y);
        d.select(Mode::Local, &mut s);
        s.b.sample(Pose::Butterfly);
        d.tick(&mut s, 0.032, false);
        s.b.age = 2.;
        d.tick(&mut s, 0.032, false);
        let midway = (s.x, s.y);
        assert_ne!(start, midway);
        s.b.paused = true;
        d.tick(&mut s, 1., false);
        assert_eq!(midway, (s.x, s.y));
        s.b.paused = false;
        s.b.age = 4.;
        d.tick(&mut s, 0.032, false);
        assert_eq!((s.x - start.0).abs(), s.n);
        assert_eq!(s.y, start.1);
        let end = (s.x, s.y);
        s.b.age = 0.;
        d.tick(&mut s, 0.032, false);
        assert_eq!(end, (s.x, s.y));
        s.b.age = 4.;
        d.tick(&mut s, 0.032, false);
        assert_eq!((s.x - end.0).abs(), 2 * s.n);
        d.select(Mode::Fixed, &mut s);
        let fixed = (s.x, s.y);
        for age in [0., 2., 4.] {
            s.b.age = age;
            d.tick(&mut s, 0.032, false);
            assert_eq!(fixed, (s.x, s.y));
        }
        d.select(Mode::Full, &mut s);
        s.b.reduced = true;
        s.b.age = 0.;
        d.tick(&mut s, 0.032, false);
        s.b.age = 3.;
        d.tick(&mut s, 0.032, false);
        assert_eq!(fixed, (s.x, s.y));
    }
    #[test]
    fn chase_preview() {
        use tiny_skia::{Color, Pixmap, PixmapPaint, Transform};
        let mut s = scene();
        let work = RECT {
            left: -640,
            top: 0,
            right: 0,
            bottom: 320,
        };
        s.x = work.left;
        s.y = 160;
        s.b.sample(Pose::Butterfly);
        let local = Travel::new(&s, work, Mode::Local, s.x);
        assert_eq!(local.end, (-480, 160));
        let mut path = Travel::new(&s, work, Mode::Full, s.x);
        assert_eq!(path.end, (-160, 0));
        let dir = std::env::var_os("LUMIPET_PREVIEW").map(std::path::PathBuf::from);
        let mut gif = dir.as_ref().map(|d| {
            let file = std::fs::File::create(d.join("chase.gif")).unwrap();
            let mut enc = gif::Encoder::new(file, 640, 320, &[]).unwrap();
            enc.set_repeat(gif::Repeat::Infinite).unwrap();
            enc
        });
        for step in 0..139 {
            s.b.age = step as f32 * 0.04;
            s.b.clock = s.b.age;
            let before = (s.x, s.y);
            path.advance(&mut s);
            assert!(s.x >= before.0 && s.y <= before.1);
            assert_eq!(bounds(work, s.n, s.x, s.y), (s.x, s.y));
            let pos = (s.x, s.y);
            path.advance(&mut s);
            assert_eq!(pos, (s.x, s.y));
            if let Some(enc) = &mut gif {
                let mut canvas = Pixmap::new(640, 320).unwrap();
                canvas.fill(Color::from_rgba8(226, 241, 255, 255));
                let pet = crate::art::draw(&s.b, 160, s.accent).unwrap();
                canvas.draw_pixmap(
                    s.x - work.left,
                    s.y,
                    pet.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                if [32, 35, 71, 80].contains(&step) {
                    canvas
                        .save_png(dir.as_ref().unwrap().join(format!("run-{step}.png")))
                        .unwrap();
                }
                let mut frame = gif::Frame::from_rgba_speed(640, 320, canvas.data_mut(), 20);
                frame.delay = 4;
                enc.write_frame(&frame).unwrap();
            }
        }
        assert_eq!((s.x, s.y), path.end);
        s.b.age = 0.;
        let mut back = Travel::new(&s, work, Mode::Full, s.x);
        back.advance(&mut s);
        assert!(s.b.face_left);
        assert_eq!(back.end, (-640, 160));
    }
    #[test]
    fn facing_uses_each_monitor_and_keeps_direction_near_center() {
        let mut s = scene();
        for left in [-1920, 0, 1920] {
            let r = RECT {
                left,
                right: left + 1920,
                top: 0,
                bottom: 1080,
            };
            for (x, expected) in [(0, false), (885, false), (1760, true), (875, true)] {
                s.x = left + x;
                s.orient(r);
                assert_eq!(s.b.face_left, expected);
            }
        }
    }
    #[test]
    fn patrol_peeks_inward_at_both_ends() {
        for dir in [-1, 1] {
            let mut s = scene();
            let r = area(s.x + 80, s.y + 80);
            s.x = if dir < 0 {
                r.left + 1
            } else {
                r.right - s.n - 1
            };
            let mut d = Desktop::default();
            d.select(Mode::Edge, &mut s);
            d.dir = dir;
            d.tick(&mut s, 0.1, false);
            assert_eq!(s.b.pose, Pose::Peek);
            assert_eq!(s.b.face_left, dir > 0);
            assert_eq!(d.dir, -dir);
        }
    }
    #[test]
    fn roam_stops_for_user() {
        let mut s = scene();
        let mut d = Desktop::default();
        d.select(Mode::Local, &mut s);
        for _ in 0..500 {
            d.tick(&mut s, 0.05, false);
            assert!((160..=480).contains(&s.x));
        }
        let pos = s.x;
        s.b.near = true;
        d.tick(&mut s, 1., false);
        assert_eq!(pos, s.x);
        s.b.near = false;
        d.tick(&mut s, 1., true);
        assert_eq!(pos, s.x);
        d.select(Mode::Edge, &mut s);
        assert_eq!(s.y, area(320, 260).bottom - 160);
    }
    #[test]
    #[ignore = "需要交互式 Windows 桌面，创建短暂测试窗口"]
    fn native_follow() {
        // SAFETY: 仅对本测试创建的临时窗口设置位置，禁止操作外部 HWND。
        unsafe {
            use windows_sys::core::w;
            struct Fixture(HWND);
            impl Drop for Fixture {
                fn drop(&mut self) {
                    unsafe {
                        DestroyWindow(self.0);
                    }
                }
            }
            // 普通 STATIC 的客户区会穿透命中，测试宿主需接收鼠标消息。
            const SS_NOTIFY: u32 = 0x100;
            let fixture = Fixture(CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                w!("STATIC"),
                w!("LumiPet P4"),
                WS_POPUP | WS_CAPTION | WS_VISIBLE | SS_NOTIFY,
                200,
                400,
                600,
                240,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
            ));
            let h = fixture.0;
            assert!(!h.is_null());
            let mut s = scene();
            let mut d = Desktop::default();
            assert!(d.try_attach(&mut s, null_mut()));
            assert_eq!((s.x, s.y), (320, 260));
            let other = area(-500, 500);
            let left = if other.left < 0 {
                other.left + 180
            } else {
                500
            };
            assert_ne!(
                SetWindowPos(h, HWND_TOPMOST, left, 480, 240, 210, SWP_NOACTIVATE),
                0
            );
            d.tick(&mut s, 0.032, false);
            assert_eq!((s.x, s.y), (left + 80, 340));
            eprintln!("follow x={} y={}", s.x, s.y);
            ShowWindow(h, SW_MINIMIZE);
            d.tick(&mut s, 0.032, false);
            assert_eq!(s.b.pose, Pose::Fall);
            ShowWindow(h, SW_SHOWNOACTIVATE);
            assert!(d.try_attach(&mut s, null_mut()));
            // 顶部空间不足（含最大化位置）时必须解除跟随。
            assert_ne!(
                SetWindowPos(h, HWND_TOPMOST, left, 32, 240, 210, SWP_NOACTIVATE),
                0
            );
            d.tick(&mut s, 0.032, false);
            assert_eq!(s.b.pose, Pose::Fall);
            assert_ne!(
                SetWindowPos(h, HWND_TOPMOST, left, 480, 240, 210, SWP_NOACTIVATE),
                0
            );
            assert!(d.try_attach(&mut s, null_mut()));
            drop(fixture);
            d.tick(&mut s, 0.032, false);
            assert_eq!(s.b.pose, Pose::Fall);
        }
    }
}
