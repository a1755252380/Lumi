#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pose {
    Idle,
    Watch,
    Pet,
    Sleep,
    Wake,
    Held,
    Fall,
    Land,
    Doze,
    Work,
    Wave,
    Eat,
    Read,
    Bubbles,
    Splash,
    Hearts,
    Stretch,
    Music,
    Think,
}
impl Pose {
    pub fn duration(self) -> f32 {
        match self {
            Land => 0.55,
            Wake => 0.85,
            Pet => 1.3,
            Fall => 0.5,
            Eat => 5.,
            Read => 7.,
            Bubbles => 4.6,
            Splash => 3.2,
            Hearts => 3.5,
            Stretch => 2.8,
            _ => 3.,
        }
    }
    pub fn activity(self) -> bool {
        matches!(self, Eat | Read | Bubbles | Splash | Hearts | Stretch)
    }
}
use Pose::*;
pub const POSES: [Pose; 19] = [
    Idle, Watch, Pet, Sleep, Wake, Held, Fall, Land, Doze, Work, Wave, Eat, Read, Bubbles, Splash,
    Hearts, Stretch, Music, Think,
];
pub const NAMES: [&str; 19] = [
    "待机",
    "注视",
    "蹭手",
    "入睡",
    "醒来",
    "拎起",
    "下落",
    "坐稳",
    "打盹",
    "工作",
    "招呼",
    "干饭",
    "翻书",
    "吹泡泡",
    "喷水",
    "飘爱心",
    "伸懒腰",
    "听歌",
    "思考",
];

#[derive(Clone, Copy)]
pub struct Body {
    pub pose: Pose,
    pub reduced: bool,
    pub age: f32,
    pub clock: f32,
    pub gaze: [f32; 2],
    pub tilt: f32,
    pub hover: f32,
    pub strokes: u32,
    pub floor: f32,
    pub y: f32,
    pub velocity: f32,
    pub press: Option<(i32, i32, i32, i32)>,
    pub dragging: bool,
    pub reason: &'static str,
    pub preview: bool,
    pub repeat: bool,
    pub paused: bool,
    pub speed: f32,
    pub zones: bool,
    pub breath: f32,
    pub near: bool,
    pub walk: f32,
    pub happy: bool,
    pub bow: bool,
    // 只恢复被摸头暂停的阅读；拖动、召回或切换场景丢弃旧进度。
    pub(crate) resume_read: Option<f32>,
    pub allow_surprise: bool,
}
impl Default for Body {
    fn default() -> Self {
        Self {
            pose: Idle,
            reduced: false,
            age: 0.,
            clock: 0.,
            gaze: [0.; 2],
            tilt: 0.,
            hover: 0.,
            strokes: 0,
            floor: 0.,
            y: 0.,
            velocity: 0.,
            press: None,
            dragging: false,
            reason: "启动",
            preview: false,
            repeat: false,
            paused: false,
            speed: 1.,
            zones: false,
            breath: 1.,
            near: false,
            walk: 0.,
            happy: false,
            bow: false,
            resume_read: None,
            allow_surprise: true,
        }
    }
}
impl Body {
    pub fn enter(&mut self, p: Pose, why: &'static str) {
        if p != Pet {
            self.resume_read = None;
        }
        self.pose = p;
        self.age = 0.;
        self.reason = why;
    }
    pub fn sample(&mut self, p: Pose) {
        self.preview = true;
        self.resume_read = None;
        self.strokes = 0;
        self.enter(p, "手动预览");
    }
    pub fn reset(&mut self) {
        self.preview = false;
        self.paused = false;
        self.hover = 0.;
        self.enter(Idle, "恢复自动");
    }
    pub fn touch(&mut self) {
        if self.pose == Read && self.age < Read.duration() - 0.8 {
            self.resume_read = Some(self.age);
        }
        self.strokes = if self.pose == Pet {
            self.strokes % 3 + 1
        } else {
            1
        };
        self.enter(if self.pose == Sleep { Wake } else { Pet }, "头部互动");
        self.hover = -1.;
    }
    pub fn down(&mut self, x: i32, y: i32, left: i32, top: i32) {
        self.reset_motion(top);
        self.preview = false;
        self.paused = false;
        self.press = Some((x, y, left, top));
    }
    pub fn reset_motion(&mut self, top: i32) {
        self.press = None;
        self.dragging = false;
        self.velocity = 0.;
        self.tilt = 0.;
        self.y = top as f32;
        self.floor = self.y;
        if matches!(self.pose, Held | Fall) {
            self.enter(Idle, "取消拖动");
        }
    }
    pub fn drag(&mut self, x: i32, y: i32, size: i32) -> Option<(i32, i32)> {
        let (a, b, l, t) = self.press?;
        let (dx, dy) = (x - a, y - b);
        if !self.dragging {
            if dx.abs().max(dy.abs()) < (size / 36).max(4) {
                return None;
            }
            self.dragging = true;
            self.enter(Held, "超过拖动阈值");
        }
        Some((l + dx, t + dy))
    }
    pub fn release(&mut self, top: i32, bottom: i32, size: i32, head: bool) {
        self.press = None;
        if self.dragging {
            self.dragging = false;
            self.y = top as f32;
            // 松手只做短距离落地，保留用户指定的停靠位置附近。
            self.floor = (top + size / 5).min(bottom).max(top) as f32;
            self.velocity = 0.;
            self.enter(Fall, "松手");
        } else if head {
            self.touch()
        } else {
            self.enter(Watch, "轻点")
        }
    }
    pub fn tick(&mut self, dt: f32, mouse: [f32; 2], head: bool) {
        self.clock += dt;
        self.age += dt;
        let target = if self.preview && self.pose == Watch {
            [0.85, 0.2]
        } else {
            mouse
        };
        for (v, t) in self.gaze.iter_mut().zip(target) {
            *v += (t.clamp(-1., 1.) - *v) * (dt * 8.).min(1.);
        }
        self.tilt *= (-5. * dt).exp();
        if self.preview {
            let length = self.pose.duration();
            if self.age >= length {
                if self.repeat {
                    self.age %= length
                } else {
                    self.preview = false;
                    self.enter(Idle, "预览结束")
                }
            }
            return;
        }
        if self.dragging || self.press.is_some() {
            return;
        }
        if self.pose == Fall {
            self.velocity += 2000. * dt;
            self.y = (self.y + self.velocity * dt).min(self.floor);
            if self.y >= self.floor {
                self.enter(Land, "触地")
            }
            return;
        }
        if self.pose.activity() && self.age >= self.pose.duration() {
            let next = match self.pose {
                Eat => Stretch,
                _ => Idle,
            };
            self.enter(next, "动作收尾");
            return;
        }
        if matches!(self.pose, Idle | Watch | Work | Wave | Music | Think) || self.pose.activity() {
            if head {
                if self.hover < 0. {
                    return;
                }
                self.hover += dt;
                if self.hover >= 0.55 {
                    self.touch();
                    return;
                }
            } else {
                self.hover = 0.
            }
        }
        match self.pose {
            Idle if self.near => self.enter(Watch, "指针靠近"),
            Watch if !self.near => self.enter(Idle, "指针离开"),
            Pet if self.age >= Pet.duration() => {
                if self.allow_surprise && self.strokes == 3 {
                    self.enter(Hearts, "连续摸头彩蛋");
                } else if let Some(age) = self.resume_read.take() {
                    self.enter(Read, "继续阅读");
                    self.age = age;
                } else {
                    self.enter(Idle, "蹭手结束");
                }
            }
            Wake if self.age >= 0.85 => self.enter(Pet, "醒来回应"),
            Land if self.age >= 0.55 => self.enter(Idle, "落地完成"),
            _ => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn click_threshold() {
        let mut b = Body::default();
        b.down(1, 2, -400, 0);
        assert_eq!(b.drag(3, 3, 180), None);
        b.release(0, 300, 180, true);
        assert_eq!(b.pose, Pet);
        b.touch();
        assert_eq!(b.strokes, 2);
    }
    #[test]
    fn drag_and_drop() {
        let mut b = Body::default();
        b.down(1, 2, -400, 0);
        assert_eq!(b.drag(11, 12, 180), Some((-390, 10)));
        b.release(10, 24, 180, true);
        for _ in 0..20 {
            b.tick(0.01, [0.; 2], true)
        }
        assert_eq!(b.y, 24.);
        assert_eq!(b.pose, Land);
    }
    #[test]
    fn lost_capture() {
        let mut b = Body::default();
        b.down(0, 0, 0, 0);
        b.drag(30, 30, 150);
        b.reset_motion(30);
        assert_eq!(b.pose, Idle);
        assert!(b.press.is_none());
    }
    #[test]
    fn wake() {
        let mut b = Body::default();
        b.enter(Sleep, "test");
        b.touch();
        assert_eq!(b.pose, Wake);
        b.tick(0.9, [0.; 2], false);
        assert_eq!(b.pose, Pet)
    }
    #[test]
    fn preview() {
        let mut b = Body::default();
        b.sample(Fall);
        b.repeat = true;
        b.tick(0.6, [0.; 2], false);
        assert!(b.age < 0.11);
        assert_eq!(b.pose, Fall);
    }
}
