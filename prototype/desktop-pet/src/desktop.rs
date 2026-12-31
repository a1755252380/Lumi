use crate::{Scene, behavior::Pose, native::area};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Mode {
    #[default]
    Fixed,
    Edge,
    Local,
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
impl Desktop {
    pub fn detach(&mut self) {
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
            }
        }
    }
    pub fn select(&mut self, mode: Mode, s: &mut Scene) {
        self.perch = None;
        self.mode = mode;
        self.anchor = s.x;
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
        self.check -= dt;
        let old = (s.x, s.y);
        if s.b.press.is_some() {
            return false;
        }
        if let Some(p) = &self.perch {
            if let Some(pos) = p.locate(s.n) {
                (s.x, s.y) = pos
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
        if self.check <= 0. {
            self.check = 0.5;
            let r = area(s.x + s.n / 2, s.y + s.n / 2);
            (s.x, s.y) = bounds(r, s.n, s.x, s.y);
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
            return old != (s.x, s.y);
        }
        self.rest -= dt;
        if self.rest > 0. {
            return old != (s.x, s.y);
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
            return old != (s.x, s.y);
        }
        self.step += dt * s.n as f32 * 0.38;
        let d = self.step.floor() as i32;
        self.step -= d as f32;
        s.x = (s.x + self.dir * d).clamp(lo, hi);
        s.b.walk = self.dir as f32;
        if (self.dir > 0 && s.x == hi) || (self.dir < 0 && s.x == lo) {
            self.dir = -self.dir;
            self.rest = 2.5;
        }
        old != (s.x, s.y)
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
            x: 320,
            y: 260,
            n: 160,
            b: Body::default(),
            accent: 0xffbf55,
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
