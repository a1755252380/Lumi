//! 全身常驻的轻量二阶弹簧与有机呼吸系统，纯 Rust 零外部依赖。
use crate::behavior::Pose::{self, *};
use std::f32::consts::TAU;

#[derive(Clone, Copy, Default, Debug)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
}

impl Spring {
    fn step(&mut self, h: f32, target: f32, omega: f32, zeta: f32, limit: f32) {
        let acc = omega * omega * (target - self.value) - 2. * zeta * omega * self.velocity;
        self.velocity += h * acc;
        self.value += h * self.velocity;
        if self.value.abs() > limit {
            self.value = self.value.clamp(-limit, limit);
            self.velocity = 0.;
        }
    }

    pub fn active(&self, eps: f32) -> bool {
        self.value.abs() > eps || self.velocity.abs() > eps * 4.
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PoseDeform {
    pub sx: f32,
    pub sy: f32,
    pub angle: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Default for PoseDeform {
    fn default() -> Self {
        Self {
            sx: 1.,
            sy: 1.,
            angle: 0.,
            dx: 0.,
            dy: 0.,
        }
    }
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Motion {
    pub squash: Spring,
    pub lean: Spring,
    pub shift: Spring,
    pub startle: f32,
}

pub fn ease(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}
pub const CONTACTS: [f32; 2] = [0.86, 1.76];

fn pulse(age: f32, start: f32, end: f32) -> f32 {
    let u = ((age - start) / (end - start)).clamp(0., 1.);
    (u * std::f32::consts::PI).sin().powi(2)
}

impl Motion {
    pub fn impulse(&mut self, squash_v: f32, lean_v: f32, shift_v: f32) {
        self.squash.velocity = (self.squash.velocity + squash_v).clamp(-3.2, 3.2);
        self.lean.velocity = (self.lean.velocity + lean_v).clamp(-2.0, 2.0);
        self.shift.velocity = (self.shift.velocity + shift_v).clamp(-45., 45.);
    }

    pub fn trigger_startle(&mut self, dir: f32) {
        self.startle = 0.38;
        let sign = if dir == 0. { 1. } else { dir.signum() };
        self.impulse(0.95, -sign * 0.55, -sign * 8.);
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn is_active(&self) -> bool {
        self.startle > 0.01
            || self.squash.active(0.002)
            || self.lean.active(0.002)
            || self.shift.active(0.06)
    }

    pub fn advance(&mut self, dt: f32, target_squash: f32, target_lean: f32, target_shift: f32) {
        if dt <= 0. || !dt.is_finite() {
            return;
        }
        if dt > 0.25 {
            self.startle = (self.startle - dt).max(0.);
            self.squash = Spring {
                value: target_squash.clamp(-0.14, 0.14),
                velocity: 0.,
            };
            self.lean = Spring {
                value: target_lean.clamp(-0.12, 0.12),
                velocity: 0.,
            };
            self.shift = Spring {
                value: target_shift.clamp(-4.0, 4.0),
                velocity: 0.,
            };
            return;
        }
        self.startle = (self.startle - dt).max(0.);
        let steps = (dt * 120.).ceil().max(1.) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            self.squash.step(h, target_squash, 15.5, 0.46, 0.14);
            self.lean.step(h, target_lean, 11.0, 0.58, 0.12);
            self.shift.step(h, target_shift, 10.5, 0.65, 4.0);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sample(
        &self,
        pose: Pose,
        clock: f32,
        age: f32,
        breath_rate: f32,
        walk: f32,
        happy: bool,
        reduced: bool,
    ) -> PoseDeform {
        if reduced {
            return PoseDeform::default();
        }
        let phase = clock * breath_rate.clamp(0.5, 2.0);
        let (breath_y, sway, mut dy, mut extra_dx) = match pose {
            Sleep | Doze => (
                (phase * TAU / 5.2).sin() * 0.024,
                (phase * TAU / 7.4).sin() * 0.008,
                0.,
                0.,
            ),
            Music => {
                let beat = age * 5.2;
                (
                    beat.cos().abs() * 0.018,
                    beat.sin() * 0.048,
                    -(beat.sin().abs() * 2.2),
                    0.,
                )
            }
            Bounce => {
                let t = (age * 1.15).fract();
                if t < 0.2 {
                    let c = (t / 0.2 * std::f32::consts::PI).sin();
                    (-0.075 * c, 0., 2.2 * c, 0.)
                } else if t < 0.78 {
                    let u = (t - 0.2) / 0.58;
                    let arc = (u * std::f32::consts::PI).sin();
                    (0.065 * arc, (age * 4.).sin() * 0.03, -15. * arc, 0.)
                } else {
                    let u = (t - 0.78) / 0.22;
                    let squash = (u * std::f32::consts::PI).sin();
                    (-0.085 * squash, 0., 1.8 * squash, 0.)
                }
            }
            TailWag => {
                let wag = (age * 11.).sin();
                (
                    0.016 * wag.abs(),
                    wag * 0.065,
                    -((age * 11.).cos().abs() * 1.8),
                    0.,
                )
            }
            Yawn => {
                let u = (age / pose.duration()).clamp(0., 1.);
                let breath = (u * std::f32::consts::PI).sin();
                (
                    0.055 * breath - 0.025 * (1. - breath),
                    (u * TAU).sin() * 0.018,
                    -2.0 * breath,
                    0.,
                )
            }
            StarGaze => (
                (phase * TAU / 4.8).sin() * 0.020,
                -0.028 + (phase * TAU / 6.4).sin() * 0.018,
                0.,
                0.,
            ),
            Shy => (
                -0.035 + (phase * TAU / 3.4).sin() * 0.014,
                (age * 8.5).sin() * 0.042,
                1.2,
                (age * 8.5).sin() * 1.4,
            ),
            Spin => {
                if age < 0.22 {
                    let c = (age / 0.22 * std::f32::consts::PI).sin();
                    (-0.055 * c, -0.04 * c, 1.8 * c, 0.)
                } else if age < 2.04 {
                    let u = (age - 0.22) / 1.82;
                    let lift = (u * std::f32::consts::PI).sin().sqrt();
                    let w = (age - 0.22) * TAU / 0.65;
                    (0.032 * lift, w.sin() * 0.065, -8.5 * lift, w.cos() * 3.0)
                } else {
                    let u = ((age - 2.04) / 0.56).clamp(0., 1.);
                    let land = (u * std::f32::consts::PI).sin() * (1. - u);
                    (-0.075 * land, 0.025 * (1. - u), 1.5 * land, 0.)
                }
            }
            Cheer => {
                let beat = age * 7.8;
                let hop = beat.sin().abs();
                (
                    0.038 * hop - 0.015 * (1. - hop),
                    (beat * 0.5).sin() * 0.045,
                    -6.0 * hop,
                    0.,
                )
            }
            Wish => {
                let bow = pulse(age, 1.36, 2.78);
                (-0.045 * bow, 0.025 * bow, -3. * pulse(age, 2.75, 3.72), 0.)
            }
            Dizzy => {
                let w = age * 4.2;
                (
                    (w * 2.).sin() * 0.018,
                    w.sin() * 0.105,
                    (w * 2.).cos().abs() * 1.2,
                    (w + 0.8).cos() * 3.0,
                )
            }
            Idle | Watch => {
                let primary = (phase * TAU / 3.6).sin();
                let secondary = (phase * TAU / 7.9 + 0.7).sin();
                let mood_boost = if happy { 1.25 } else { 1.0 };
                (
                    (primary * 0.72 + secondary * 0.28) * 0.020 * mood_boost,
                    (phase * TAU / 5.8).sin() * 0.018 * mood_boost,
                    0.,
                    0.,
                )
            }
            Work | Read | Tea | Think => (
                (phase * TAU / 4.2).sin() * 0.014,
                (phase * TAU / 6.8).sin() * 0.009,
                0.,
                0.,
            ),
            _ => (
                (phase * TAU / 3.8).sin() * 0.016,
                (phase * TAU / 6.2).sin() * 0.012,
                0.,
                0.,
            ),
        };
        let mut walk_lean = 0.;
        if walk != 0. {
            let stride = (clock * 12.).sin().abs();
            dy -= stride * 2.5;
            walk_lean = walk.signum() * 0.035;
        }
        let total_squash = (breath_y + self.squash.value).clamp(-0.16, 0.16);
        let sy = 1.0 + total_squash;
        let sx = 1.0 / (1.0 + total_squash * 0.52);
        let angle = (sway + self.lean.value + walk_lean).clamp(-0.18, 0.18);
        if reduced {
            extra_dx = 0.;
        }
        let dx = (self.shift.value + extra_dx).clamp(-6.0, 6.0);
        PoseDeform {
            sx,
            sy,
            angle,
            dx,
            dy,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spring_overshoots_and_settles() {
        let mut m = Motion::default();
        m.impulse(-1.95, 0.6, 0.);
        let mut min_val = 0f32;
        let mut max_val = 0f32;
        for _ in 0..90 {
            m.advance(1. / 60., 0., 0., 0.);
            min_val = min_val.min(m.squash.value);
            max_val = max_val.max(m.squash.value);
        }
        assert!(
            min_val < -0.04,
            "expected squash compression, got {min_val}"
        );
        assert!(max_val > 0.008, "expected rebound overshoot, got {max_val}");
        assert!(m.squash.value.abs() < 0.01, "expected settle near 0");
    }

    #[test]
    fn reduced_motion_returns_identity() {
        let mut m = Motion::default();
        m.impulse(-1.5, 0.8, 10.);
        m.advance(0.05, 0., 0.05, 2.);
        let d = m.sample(Idle, 2.3, 1.1, 1.0, 1.0, true, true);
        assert_eq!((d.sx, d.sy, d.angle, d.dx, d.dy), (1., 1., 0., 0., 0.));
    }

    #[test]
    fn large_dt_is_stable() {
        let mut m = Motion::default();
        m.trigger_startle(1.0);
        m.advance(10., 0., 0., 0.);
        let d = m.sample(Idle, 10., 1., 1., 0., false, false);
        assert!(d.sx.is_finite() && d.sy.is_finite() && d.angle.is_finite());
        assert_eq!(m.startle, 0.);
    }
}
