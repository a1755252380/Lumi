use crate::behavior::{Body, Pose::*};
use windows_sys::Win32::{
    System::SystemInformation::GetTickCount,
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

// 只获取会话空闲秒数，不读取键值或其他应用内容。处理 32 位毫秒计数回绕。
pub fn idle_seconds() -> Option<f32> {
    let mut info = LASTINPUTINFO {
        cbSize: size_of::<LASTINPUTINFO>() as _,
        dwTime: 0,
    };
    unsafe {
        if GetLastInputInfo(&mut info) == 0 {
            None
        } else {
            Some(GetTickCount().wrapping_sub(info.dwTime) as f32 / 1000.)
        }
    }
}
#[derive(Default)]
pub struct Life {
    pub quiet: bool,
    pub learn: bool,
    pub likes: u8,
    pub missed: u8,
    active: f32,
    wait: f32,
    happy: f32,
    away: bool,
    leisure: f32,
    choice: usize,
}
impl Life {
    pub fn new() -> Self {
        Self {
            wait: 45.,
            leisure: 10.,
            ..Self::default()
        }
    }
    pub fn busy(&self) -> bool {
        self.quiet || self.active >= 60.
    }
    pub fn label(&self, b: &Body) -> &'static str {
        if b.preview {
            "预览"
        } else if self.quiet {
            "安静"
        } else if matches!(b.pose, Sleep | Doze) {
            "困倦"
        } else if self.happy > 0. {
            "开心"
        } else if self.busy() {
            "专注"
        } else if self.missed > 0 {
            "减少招呼"
        } else {
            "平静"
        }
    }
    pub fn reset(&mut self) {
        self.likes = 0;
        self.missed = 0;
        self.wait = 45.;
        self.happy = 0.;
    }
    pub fn respond(&mut self, head: bool) {
        self.missed = 0;
        self.wait = 60.;
        self.leisure = 18.;
        if head {
            self.happy = 12.;
            if self.learn {
                self.likes = (self.likes + 1).min(12);
            }
        }
    }
    pub fn update(&mut self, b: &mut Body, dt: f32, idle: f32) {
        if b.preview || b.paused {
            return;
        }
        self.happy = (self.happy - dt).max(0.);
        b.happy = self.happy > 0.;
        if idle < 8. {
            self.active += dt
        } else {
            self.active = 0.
        }
        if self.busy() || idle >= 30. {
            self.wait = self.wait.max(15.)
        } else {
            self.wait -= dt
        }
        b.allow_surprise = !self.busy() && idle < 30.;
        if b.press.is_some() || matches!(b.pose, Held | Fall | Land | Pet | Wake) {
            return;
        }
        if b.pose == Sleep {
            if idle < 30. && self.away {
                self.away = false;
                b.enter(Wake, "检测到返回");
            }
            return;
        }
        if idle >= 90. && b.pose == Doze && b.age >= 1.5 {
            self.away = true;
            b.enter(Sleep, "空闲入睡");
            return;
        }
        if idle >= 30. {
            if b.pose != Doze {
                b.enter(Doze, "空闲打盹")
            }
            return;
        }
        if b.pose == Doze {
            b.enter(Idle, "恢复活动")
        }
        if self.quiet {
            if matches!(b.pose, Work | Wave) || b.pose.activity() {
                b.enter(Idle, "安静模式");
            }
            return;
        }
        if self.busy() {
            if b.pose != Work {
                b.enter(Work, "安静陪伴")
            }
            return;
        }
        if b.pose == Work {
            b.enter(Stretch, "工作间歇");
            self.leisure = 20.;
            return;
        }
        if b.pose == Wave {
            if b.age >= 3. {
                self.missed = (self.missed + 1).min(4);
                self.wait = 45. * (1u32 << self.missed) as f32;
                b.enter(Idle, "未回应，延长间隔")
            }
            return;
        }
        if self.wait <= 0. && b.pose == Idle && !b.near {
            let accustomed = self.learn && self.likes >= 3;
            b.bow = accustomed;
            b.enter(
                Wave,
                if accustomed {
                    "低头等摸摸"
                } else {
                    "挥手招呼"
                },
            );
            self.wait = if accustomed { 35. } else { 45. };
            return;
        }
        // 留足一次完整动作时间。未回应招呼后减少自主活动频率。
        if b.pose == Idle && !b.near && idle < 22. {
            self.leisure -= dt;
            if self.leisure <= 0. {
                let choices = [Read, Bubbles, Eat, Stretch, Splash];
                b.enter(choices[self.choice], "自主活动");
                self.choice = (self.choice + 1) % choices.len();
                self.leisure = 18. + self.missed as f32 * 12.;
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sleep_and_return() {
        let (mut l, mut b) = (Life::new(), Body::default());
        l.update(&mut b, 1., 30.);
        assert_eq!(b.pose, Doze);
        b.age = 2.;
        l.update(&mut b, 1., 93.);
        assert_eq!(b.pose, Sleep);
        l.update(&mut b, 0.1, 0.);
        assert_eq!(b.pose, Wake);
    }
    #[test]
    fn backoff_reset() {
        let (mut l, mut b) = (Life::new(), Body::default());
        l.update(&mut b, 46., 10.);
        assert_eq!(b.pose, Wave);
        b.age = 4.;
        l.update(&mut b, 0.1, 10.);
        assert_eq!(l.missed, 1);
        assert!(l.wait >= 90.);
        l.learn = true;
        l.respond(true);
        assert_eq!(l.likes, 1);
        assert_eq!(l.missed, 0);
        l.reset();
        assert_eq!(l.likes, 0);
    }
    #[test]
    fn focus_and_override() {
        let (mut l, mut b) = (Life::new(), Body::default());
        l.update(&mut b, 61., 1.);
        assert_eq!(b.pose, Work);
        b.enter(Held, "test");
        l.update(&mut b, 1., 100.);
        assert_eq!(b.pose, Held);
    }
    #[test]
    fn quiet_and_learned_greeting() {
        let (mut l, mut b) = (Life::new(), Body::default());
        l.quiet = true;
        l.update(&mut b, 120., 1.);
        assert_eq!(b.pose, Idle);
        l.quiet = false;
        l.learn = true;
        for _ in 0..3 {
            l.respond(true)
        }
        l.update(&mut b, 61., 12.);
        assert_eq!(b.pose, Wave);
        assert!(b.bow);
        l.reset();
        b.enter(Idle, "test");
        l.update(&mut b, 46., 12.);
        assert!(!b.bow);
    }
    #[test]
    fn held_pointer_does_not_retrigger() {
        let mut b = Body::default();
        let mut count = 0;
        for _ in 0..200 {
            let old = b.pose;
            b.tick(0.05, [0.; 2], true);
            if b.pose == Pet && old != Pet {
                count += 1;
            }
        }
        assert_eq!(count, 1);
    }
    #[test]
    fn paused_clock() {
        let mut l = Life::new();
        let mut b = Body {
            paused: true,
            ..Default::default()
        };
        l.update(&mut b, 80., 100.);
        assert_eq!(b.pose, Idle);
        assert_eq!(l.wait, 45.);
    }
}
