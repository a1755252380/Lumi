//! 倒 U 悬挂的阻尼摆。速度单位为每秒移动的角色画布宽度，角度单位为弧度。
#[derive(Clone, Copy, Default)]
struct Joint {
    angle: f32,
    velocity: f32,
}

#[derive(Clone, Copy, Default)]
pub struct Swing {
    joints: [Joint; 6],
    speed: [f32; 2],
}

// 发束、前后手臂、左右小腿各自的固有角频率、阻尼比、幅度和纵向响应。
// 正角让垂下的末端向左旋转。纵向运动时两侧略微张合。
const TUNING: [(f32, f32, f32, f32); 6] = [
    (12., 0.52, 0.29, 0.48),
    (14., 0.55, 0.25, 0.23),
    (17., 0.59, 0.34, 0.32),
    (19., 0.57, 0.30, -0.28),
    (13.5, 0.48, 0.36, 0.46),
    (15., 0.51, 0.32, -0.35),
];
impl Swing {
    pub fn angles(&self) -> [f32; 6] {
        self.joints.map(|j| j.angle)
    }

    pub fn advance(&mut self, delta: [f32; 2], seconds: f32) {
        if seconds <= 0. {
            return;
        }
        if seconds > 0.20 {
            *self = Self::default();
            return;
        }
        let target = delta.map(|d| (d / seconds).clamp(-9., 9.));
        // 固定上限的小步积分，避免高轮询率鼠标或偶发长帧影响弹性。
        let steps = (seconds * 180.).ceil() as usize;
        let h = seconds / steps as f32;
        let filter = 1. - (-h / 0.046).exp();
        for _ in 0..steps {
            let prior = self.speed;
            for (v, t) in self.speed.iter_mut().zip(target) {
                *v += (t - *v) * filter;
            }
            let [vx, vy] = self.speed;
            let [ax, ay] = [(vx - prior[0]) / h, (vy - prior[1]) / h];
            for (joint, (w, z, limit, vertical)) in self.joints.iter_mut().zip(TUNING) {
                // 风阻产生持续滞后，加速度使急停或反向时末端继续向前。
                let drive = (vx + vertical * vy) * 0.16 + (ax + vertical * ay) * 0.023;
                let goal = limit * drive.tanh();
                let acc = w * w * (goal - joint.angle) - 2. * z * w * joint.velocity;
                joint.velocity += h * acc;
                joint.angle += h * joint.velocity;
                if joint.angle.abs() > limit {
                    joint.angle = joint.angle.clamp(-limit, limit);
                    joint.velocity = 0.;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reverses_and_settles() {
        let mut swing = Swing::default();
        for _ in 0..18 {
            swing.advance([0.1, 0.], 1. / 30.);
        }
        let right = swing.angles();
        assert!(right.iter().all(|v| *v > 0.04));
        assert_ne!(right[0], right[2]);
        swing.advance([0., 0.], 1. / 30.);
        assert!(swing.angles()[0] > 0.);
        for _ in 0..6 {
            swing.advance([0., 0.], 1. / 30.);
        }
        assert!(swing.angles()[4] < 0.);
        for _ in 0..60 {
            swing.advance([0., 0.], 1. / 30.);
        }
        assert!(swing.angles().iter().all(|v| v.abs() < 0.001));
    }
    #[test]
    fn speed_direction_and_frame_rate() {
        let sample = |speed: f32, hz: u32| {
            let mut s = Swing::default();
            for _ in 0..hz {
                s.advance([speed / hz as f32, 0.], 1. / hz as f32);
            }
            s.angles()
        };
        let fast = sample(5., 30);
        let slow = sample(0.5, 30);
        let reverse = sample(-5., 60);
        for i in 0..6 {
            assert!(fast[i] > slow[i] * 3.);
            assert!((fast[i] + reverse[i]).abs() < 0.005);
        }
        let mut s = Swing::default();
        s.advance([0., 0.2], 0.04);
        let a = s.angles();
        assert!(a[4] * a[5] < 0.);
        s.advance([1000., 0.], 0.8);
        assert_eq!(s.angles(), [0.; 6]);
    }
}
