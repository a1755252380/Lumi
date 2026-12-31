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
    Tea,
    Photo,
    Flowers,
    Gift,
    Bounce,
    TailWag,
    Yawn,
    StarGaze,
    Shy,
    Spin,
    Cheer,
    Dizzy,
    Butterfly,
    Sneeze,
    Wish,
    BubbleBall,
    Peek,
    PopUp,
    Skid,
    Bow,
    Sweep,
    Wipe,
    Garden,
    Cuddle,
    Fish,
    Rain,
    Balloon,
    Scout,
}
pub const RUN_START: f32 = 1.19;
pub const RUN_EXTRA: f32 = 1.55;
pub const RUN_END: f32 = 1.64 + RUN_EXTRA;
// 保留原来的发现和扑蝶节奏，仅延长助跑段。
pub fn chase_time(t: f32) -> f32 {
    if t < RUN_START {
        t
    } else if t < RUN_END {
        RUN_START + (t - RUN_START) * 0.225
    } else {
        t - RUN_EXTRA
    }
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
            Bounce => 2.6,
            TailWag => 3.0,
            Yawn => 2.8,
            StarGaze => 4.2,
            Shy => 2.8,
            Spin => 2.6,
            Cheer => 3.0,
            Dizzy => 3.4,
            Butterfly => 4. + RUN_EXTRA,
            Wish => 4.,
            Sneeze => 2.8,
            BubbleBall => 3.2,
            Peek | PopUp => 4.,
            Skid | Bow => 3.,
            Sweep | Wipe | Cuddle | Scout => 4.,
            Garden | Fish | Rain | Balloon => 5.,
            _ => 3.,
        }
    }
    pub fn activity(self) -> bool {
        matches!(
            self,
            Eat | Read
                | Bubbles
                | Splash
                | Hearts
                | Stretch
                | Tea
                | Photo
                | Flowers
                | Gift
                | Bounce
                | TailWag
                | Yawn
                | StarGaze
                | Shy
                | Spin
                | Cheer
                | Dizzy
                | Butterfly
                | Sneeze
                | Wish
                | BubbleBall
                | Peek
                | PopUp
                | Skid
                | Bow
                | Sweep
                | Wipe
                | Garden
                | Cuddle
                | Fish
                | Rain
                | Balloon
                | Scout
        )
    }
}
use Pose::*;
pub const POSES: [Pose; 47] = [
    Idle, Watch, Pet, Sleep, Wake, Held, Fall, Land, Doze, Work, Wave, Eat, Read, Bubbles, Splash,
    Hearts, Stretch, Music, Think, Tea, Photo, Flowers, Gift, Bounce, TailWag, Yawn, StarGaze, Shy,
    Spin, Cheer, Dizzy, Butterfly, Sneeze, Wish, BubbleBall, Peek, PopUp, Skid, Bow, Sweep, Wipe,
    Garden, Cuddle, Fish, Rain, Balloon, Scout,
];
pub const NAMES: [&str; 47] = [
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
    "喝茶",
    "拍照",
    "闻花",
    "送礼物",
    "蹦蹦跳",
    "摇尾巴",
    "打哈欠",
    "看星星",
    "害羞",
    "转圈圈",
    "加油",
    "晕乎乎",
    "追蝴蝶",
    "打喷嚏",
    "许愿",
    "顶泡泡",
    "侧边探头",
    "冒头招手",
    "急刹车",
    "鞠躬致谢",
    "扫扫地",
    "擦玻璃",
    "浇花",
    "抱小鲸",
    "钓小鱼",
    "雨中跳",
    "气球飞",
    "望远镜",
];

#[derive(Clone, Copy)]
pub struct Body {
    pub future: bool,
    pub pose: Pose,
    pub previous: Pose,
    pub look: i8,
    pub face_left: bool,
    pub dangle: bool,
    pub swing: crate::swing::Swing,
    pub held_age: f32,
    pub reduced: bool,
    pub age: f32,
    pub clock: f32,
    pub gaze: [f32; 2],
    pub tilt: f32,
    pub motion: crate::motion::Motion,
    pub prev_mouse: Option<[f32; 2]>,
    pub rub: f32,
    pub pet_extend: f32,
    pub emotion_warmth: f32,
    pub shake_energy: f32,
    pub last_dx_sign: f32,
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
            future: false,
            pose: Idle,
            previous: Idle,
            look: 0,
            face_left: false,
            dangle: true,
            swing: Default::default(),
            held_age: 0.,
            reduced: false,
            age: 0.,
            clock: 0.,
            gaze: [0.; 2],
            tilt: 0.,
            motion: Default::default(),
            prev_mouse: None,
            rub: 0.,
            pet_extend: 0.,
            emotion_warmth: 0.,
            shake_energy: 0.,
            last_dx_sign: 0.,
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
            self.pet_extend = 0.;
        }
        if !self.reduced {
            match p {
                Land if self.future && self.pose == Fall && !self.preview => {
                    // 同一落差下按屏幕像素速度给出有界的触地冲量。
                    let impact = (0.85 + self.velocity.abs() * 0.004).min(2.85);
                    self.motion.impulse(-impact, self.swing.angles()[0] * 1.8, 0.);
                }
                Land => self.motion.impulse(-1.95, 0., 0.),
                Pet => self
                    .motion
                    .impulse(-0.75, self.gaze[0] * 0.45, self.gaze[0] * 1.5),
                Held => self.motion.impulse(0.65, 0., 0.),
                Wake | Stretch | Hearts | Splash | Bounce | Spin | Cheer => {
                    self.motion.impulse(0.55, 0., 0.)
                }
                Shy | Yawn => self.motion.impulse(-0.35, 0., 0.),
                _ => self.motion.impulse(-0.22, 0., 0.),
            }
        }
        if p == Fall && self.pose == Held {
            self.held_age = self.age;
        } else {
            self.swing = Default::default();
            self.held_age = 0.;
        }
        self.previous = self.pose;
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
        self.motion.reset();
        self.rub = 0.;
        self.prev_mouse = None;
        self.shake_energy = 0.;
        self.last_dx_sign = 0.;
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
            self.enter(Watch, "轻点");
            if !self.reduced {
                self.motion.impulse(-0.85, self.gaze[0].signum() * 0.5, 0.);
            }
        }
    }
    pub fn tick(&mut self, dt: f32, mouse: [f32; 2], head: bool) {
        if self.reduced {
            self.swing = Default::default();
        } else if (self.dangle || self.future) && self.pose == Fall {
            self.swing.advance([0.; 2], dt);
        } else if (self.dangle || self.future) && self.pose == Held && self.preview {
            // 面板演示一次右拖、制动、左拖及回稳，走与真实拖放相同的动力学。
            let v = if (0.48..0.86).contains(&self.age) {
                4.
            } else if (1.38..1.76).contains(&self.age) {
                -4.
            } else {
                0.
            };
            self.swing.advance([v * dt, 0.], dt);
        }
        self.clock += dt;
        self.age += dt;
        let delta = match self.prev_mouse {
            Some(pm) => [mouse[0] - pm[0], mouse[1] - pm[1]],
            None => [0., 0.],
        };
        self.prev_mouse = Some(mouse);
        let dist = delta[0].hypot(delta[1]);
        let speed = dist / dt.max(0.005);
        if self.happy {
            self.emotion_warmth = (self.emotion_warmth + dt * 2.5).min(1.);
        } else {
            self.emotion_warmth = (self.emotion_warmth - dt * 0.14).max(0.);
        }
        let target = if self.preview && self.pose == Watch {
            [if self.age < 1.35 { -0.85 } else { 0.85 }, 0.2]
        } else {
            [if self.face_left { -mouse[0] } else { mouse[0] }, mouse[1]]
        };
        for (v, t) in self.gaze.iter_mut().zip(target) {
            *v += (t.clamp(-1., 1.) - *v) * (dt * 8.).min(1.);
        }
        // 视线跨过外阈值才侧看，回到内阈值后回正，防止指针在边界附近抖动。
        if self.gaze[0].abs() > 0.22 {
            self.look = if self.gaze[0] > 0. { 1 } else { -1 };
        } else if self.gaze[0].abs() < 0.10 {
            self.look = 0;
        }
        self.tilt *= (-5. * dt).exp();
        if self.reduced {
            self.motion.reset();
        } else {
            let (target_lean, target_shift) = match self.pose {
                Watch | Pet => (self.gaze[0] * 0.068, self.gaze[0] * 2.2),
                Idle => (self.gaze[0] * 0.032, self.gaze[0] * 1.0),
                Held if !self.dangle => (self.tilt * 0.08, 0.),
                _ => (0., 0.),
            };
            let pressure = if self.future && self.pose == Pet {
                -0.055 * crate::motion::ease((Pet.duration() - self.age) / 0.32)
            } else { 0. };
            self.motion.advance(dt, pressure, target_lean, target_shift);
        }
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
        // 高速划过引发短暂微惊，并立刻转头注视；快速左右来回晃动会逗晕。
        if matches!(self.pose, Idle | Watch) && !self.reduced && self.near {
            let vx = delta[0].abs() / dt.max(0.005);
            if vx > 4.5 {
                let sign = delta[0].signum();
                if self.last_dx_sign != 0. && sign * self.last_dx_sign < 0. {
                    self.shake_energy += 1.0;
                }
                self.last_dx_sign = sign;
                if self.shake_energy >= 4.2 {
                    self.shake_energy = 0.;
                    self.last_dx_sign = 0.;
                    self.enter(Dizzy, "被你晃晕啦");
                    return;
                }
            } else {
                self.shake_energy = (self.shake_energy - dt * 1.4).max(0.);
            }
            if speed > 7.5 && self.motion.startle <= 0. {
                self.motion.trigger_startle(delta[0].signum());
                if self.pose == Idle {
                    self.enter(Watch, "突然掠过");
                }
            }
        } else {
            self.shake_energy = (self.shake_energy - dt * 1.4).max(0.);
            if !self.near {
                self.last_dx_sign = 0.;
            }
        }
        if head && dist > 0.004 && speed < 6.0 {
            if self.pose == Pet {
                if self.pet_extend < 1.6 {
                    self.pet_extend += dt;
                    self.age = (self.age - dt * 0.65).max(0.45);
                }
                self.emotion_warmth = 1.;
                if !self.reduced {
                    self.motion
                        .impulse(-0.22 * (dt * 30.).min(1.), delta[0].signum() * 0.14, 0.);
                }
            } else if matches!(self.pose, Idle | Watch | Work | Wave | Music | Think)
                || self.pose.activity()
            {
                self.rub += dist;
                if self.rub >= 0.42 {
                    self.rub = 0.;
                    self.touch();
                    return;
                }
            }
        } else if !head {
            self.rub = (self.rub - dt * 1.5).max(0.);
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
    #[test]
    fn shake_triggers_dizzy_and_new_activities_return_idle() {
        let mut b = Body {
            near: true,
            ..Default::default()
        };
        for i in 0..8 {
            let x = if i % 2 == 0 { -0.45 } else { 0.45 };
            b.tick(0.05, [x, 0.], false);
        }
        assert_eq!(b.pose, Dizzy);
        for pose in [Bounce, TailWag, Yawn, StarGaze, Shy, Spin, Cheer, Dizzy] {
            let mut p = Body::default();
            p.enter(pose, "test");
            p.tick(pose.duration() + 0.05, [0.; 2], false);
            assert_eq!(p.pose, Idle, "{pose:?} should return to Idle");
        }
    }
}
