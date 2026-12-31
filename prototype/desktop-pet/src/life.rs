use crate::behavior::{Body, Pose, Pose::*};
use windows_sys::Win32::{
    Foundation::SYSTEMTIME,
    System::SystemInformation::{GetLocalTime, GetTickCount},
    UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO},
};

pub fn local_hour() -> u8 {
    // SAFETY: GetLocalTime 只填充本机时间结构体，不读取用户数据。
    unsafe {
        let mut st = SYSTEMTIME::default();
        GetLocalTime(&mut st);
        st.wHour as u8
    }
}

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
    mood: f32,
    energy: f32,
    curiosity: f32,
    recent: [Option<Pose>; 3],
    rng: u32,
}
impl Life {
    pub fn new() -> Self {
        Self {
            wait: 45.,
            leisure: 10.,
            mood: 0.58,
            energy: 0.74,
            curiosity: 0.50,
            rng: 0x9e37_79b9,
            ..Self::default()
        }
    }
    fn next_rand(&mut self) -> f32 {
        let mut x = if self.rng == 0 { 0x6d2b_79f5 } else { self.rng };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        (x & 0x00ff_ffff) as f32 / 0x0100_0000 as f32
    }
    fn pick_activity(&mut self, b: &Body, hour: u8) -> (Pose, &'static str) {
        let meal = matches!(hour, 7..=9 | 11..=13 | 17..=19);
        let late = !(6..23).contains(&hour);
        let afternoon = (13..=17).contains(&hour);
        let morning = (7..=11).contains(&hour);
        let mood = self.mood.clamp(0.15, 1.0);
        let energy = self.energy.clamp(0.15, 1.0);
        let curiosity = self.curiosity.clamp(0.1, 1.0);
        let mut candidates: Vec<(Pose, f32, &'static str)> = vec![
            (
                Read,
                0.55 + if afternoon || late { 0.45 } else { 0. } + (1. - energy) * 0.25,
                if afternoon {
                    "午后翻会儿书"
                } else {
                    "安静翻书"
                },
            ),
            (
                Tea,
                0.50 + if late || morning { 0.35 } else { 0. } + (1. - energy) * 0.40,
                "想放松喝口茶",
            ),
            (
                Bubbles,
                0.45 + energy * 0.42 + curiosity * 0.28 - if late { 0.35 } else { 0. },
                "精力满满吹泡泡",
            ),
            (
                Flowers,
                0.42 + mood * 0.32 + if morning { 0.28 } else { 0. },
                "闻闻花香",
            ),
            (
                Eat,
                0.35 + if meal { 0.95 } else { 0. } + (1. - energy) * 0.22,
                if meal {
                    "饭点干饭"
                } else {
                    "偷吃小点心"
                },
            ),
            (
                Stretch,
                0.48 + (1. - energy) * 0.45 + if morning { 0.30 } else { 0. },
                "伸个懒腰",
            ),
            (
                Photo,
                0.36 + curiosity * 0.48 - if late { 0.25 } else { 0. },
                "好奇拍一张",
            ),
            (
                Splash,
                0.34 + energy * 0.46 + mood * 0.22 - if late { 0.4 } else { 0. },
                "开心喷水花",
            ),
            (
                Gift,
                0.28 + mood * 0.45 + if self.happy > 0. { 0.32 } else { 0. },
                "准备小礼物",
            ),
            (
                Music,
                0.44 + mood * 0.45 + if afternoon || late { 0.20 } else { 0. },
                "心情好听会儿歌",
            ),
            (
                Think,
                0.40 + curiosity * 0.35 + if late { 0.35 } else { 0. } + (1. - energy) * 0.20,
                "发呆想点事情",
            ),
            (
                Bounce,
                0.32 + mood * 0.42 + energy * 0.32 - if late { 0.40 } else { 0. },
                "开心蹦蹦跳",
            ),
            (
                TailWag,
                0.42 + mood * 0.36 + if self.happy > 0. { 0.35 } else { 0. },
                "得意摇尾巴",
            ),
            (
                Yawn,
                0.28 + (1. - energy) * 0.58 + if late || morning { 0.32 } else { 0. },
                "困困打哈欠",
            ),
            (
                StarGaze,
                0.30 + curiosity * 0.34 + if late { 0.65 } else { 0. },
                "抬头看星星",
            ),
            (
                Shy,
                0.22 + if self.happy > 0. || b.emotion_warmth > 0.35 {
                    0.58
                } else {
                    0.
                },
                "有点害羞",
            ),
            (
                Spin,
                0.28 + mood * 0.45 + energy * 0.30 - if late { 0.42 } else { 0. },
                "开心转圈圈",
            ),
            (Cheer, 0.30 + energy * 0.38 + mood * 0.32, "给你加加油"),
        ];
        if !late {
            candidates.extend([
                (
                    Sweep,
                    0.29 + energy * 0.55 + if morning { 0.35 } else { 0. },
                    "打扫地面",
                ),
                (
                    Wipe,
                    0.23 + energy * 0.51 + if afternoon { 0.38 } else { 0. },
                    "擦亮玻璃",
                ),
                (
                    Garden,
                    0.36 + curiosity * 0.44 + if morning { 0.45 } else { 0. },
                    "照顾小花",
                ),
                (
                    Cuddle,
                    0.36 + mood * 0.42 + if self.happy > 0. { 0.52 } else { 0. },
                    "抱一抱小鲸鱼",
                ),
                (Scout, 0.25 + curiosity * 0.79, "看看远方"),
            ]);
        }
        if mood > 0.78 && (self.happy > 0. || b.emotion_warmth > 0.35) {
            candidates.push((Hearts, 0.85 + mood * 0.4, "开心比个心"));
        }
        let mut best = candidates[0];
        let mut best_score = -1.0;
        for item in candidates {
            let penalty = if self.recent[0] == Some(item.0) {
                0.12
            } else if self.recent[1] == Some(item.0) || self.recent[2] == Some(item.0) {
                0.45
            } else {
                1.0
            };
            let jitter = 0.85 + self.next_rand() * 0.32;
            let score = item.1.max(0.05) * penalty * jitter;
            if score > best_score {
                best_score = score;
                best = item;
            }
        }
        self.recent = [Some(best.0), self.recent[0], self.recent[1]];
        match best.0 {
            Tea | Stretch => self.energy = (self.energy + 0.10).min(1.0),
            Eat => {
                self.energy = (self.energy + 0.14).min(1.0);
                self.mood = (self.mood + 0.08).min(1.0);
            }
            Splash | Bubbles | Photo | Scout => self.curiosity = (self.curiosity - 0.14).max(0.1),
            Music | Flowers | Gift | Hearts | TailWag | Shy | Cheer | Garden | Cuddle => {
                self.mood = (self.mood + 0.06).min(1.0)
            }
            Bounce | Spin | Sweep | Wipe => {
                self.energy = (self.energy - 0.06).max(0.15);
                self.mood = (self.mood + 0.05).min(1.0);
            }
            Yawn => self.energy = (self.energy + 0.08).min(1.0),
            StarGaze => self.curiosity = (self.curiosity + 0.06).min(1.0),
            _ => {}
        }
        (best.0, best.2)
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
            self.mood = (self.mood + 0.18).min(1.0);
            self.curiosity = (self.curiosity + 0.08).min(1.0);
            if self.learn {
                self.likes = (self.likes + 1).min(12);
            }
        } else {
            self.mood = (self.mood + 0.05).min(1.0);
        }
    }
    pub fn update(&mut self, b: &mut Body, dt: f32, idle: f32) {
        self.update_with_hour(b, dt, idle, local_hour());
    }
    pub fn update_with_hour(&mut self, b: &mut Body, dt: f32, idle: f32, hour: u8) {
        if b.preview || b.paused {
            return;
        }
        self.happy = (self.happy - dt).max(0.);
        b.happy = self.happy > 0.;
        match b.pose {
            Sleep | Doze => self.energy = (self.energy + dt * 0.015).min(1.0),
            Work => {
                self.energy = (self.energy - dt * 0.004).max(0.15);
                self.curiosity = (self.curiosity + dt * 0.006).min(1.0);
            }
            Idle => {
                self.curiosity = (self.curiosity + dt * 0.008).min(1.0);
                self.mood += (0.52 - self.mood) * (dt * 0.004).min(1.);
            }
            _ => {}
        }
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
                let (pose, reason) = self.pick_activity(b, hour);
                b.enter(pose, reason);
                self.leisure = 13. + self.next_rand() * 11. + self.missed as f32 * 12.;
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
    #[test]
    fn utility_avoids_immediate_repeats_and_favors_meals() {
        let mut l = Life::new();
        let mut b = Body::default();
        let mut last = None;
        let mut meal_hits = 0;
        for _ in 0..16 {
            let (pose, _) = l.pick_activity(&b, 12);
            assert_ne!(last, Some(pose), "should not repeat immediately");
            if pose == Eat {
                meal_hits += 1;
            }
            last = Some(pose);
        }
        assert!(meal_hits >= 2, "expected meal preference at noon");
        l.energy = 0.2;
        l.mood = 0.9;
        l.happy = 10.;
        b.emotion_warmth = 0.9;
        let quiet_or_warm = (0..12)
            .filter(|_| {
                let (p, _) = l.pick_activity(&b, 23);
                matches!(p, Tea | Read | Stretch | Think | Music | Hearts)
            })
            .count();
        assert!(quiet_or_warm >= 8, "expected late-night/warm choices");
    }
}
