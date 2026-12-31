//! 小剧场关键帧以脚底定位。头部热区与道具共用角色的局部坐标。
use crate::{
    behavior::{Body, Pose::*},
    motion::{CONTACTS, ease},
};
use tiny_skia::Transform;

pub(super) struct Placement {
    pub head: (f32, f32),
    left: f32,
    top: f32,
    sx: f32,
    sy: f32,
}
impl Placement {
    pub fn balloon_top(&self, index: usize) -> (f32, f32) {
        (
            self.left + self.sx * if index == 204 { 158. } else { 138. },
            self.top,
        )
    }
    pub fn transform(&self, sc: f32) -> Transform {
        Transform::from_row(
            self.sx * sc / 0.66,
            0.,
            0.,
            self.sy * sc / 0.66,
            self.left * sc,
            self.top * sc,
        )
    }
}

// 每格的脚中心、鞋底和面部中心。奔跑和跳跃以身体重心代替支撑脚。
const MARKS: [(f32, f32, f32, f32); 16] = [
    (158., 310., 157., 115.),
    (158., 310., 156., 135.),
    (157., 310., 154., 181.),
    (157., 310., 146., 150.),
    (158., 307., 151., 104.),
    (162., 296., 215., 103.),
    (158., 278., 170., 87.),
    (146., 306., 175., 147.),
    (158., 308., 156., 120.),
    (158., 308., 152., 92.),
    (150., 303., 135., 156.),
    (157., 307., 158., 123.),
    (158., 308., 162., 101.),
    (155., 308., 152., 144.),
    (157., 292., 159., 84.),
    (157., 308., 157., 101.),
];
fn hop(t: f32, start: f32, end: f32) -> f32 {
    let u = ((t - start) / (end - start)).clamp(0., 1.);
    4. * u * (1. - u)
}
pub(super) fn placement(b: &Body, index: usize) -> Placement {
    if index >= 178 {
        return daily_placement(b, index);
    }
    if index >= 162 {
        let i = index - 162;
        let stride = (b.age - crate::behavior::RUN_START) * 4.;
        let phase = stride.fract();
        let floor = [
            292., 300., 300., 288., 272., 298., 300., 294., 283., 293., 296., 289., 278., 300.,
            300., 299.,
        ][i];
        let foot = 140. - 6. * (std::f32::consts::PI * (phase + 0.42)).sin().powi(2);
        let sx = 0.425;
        let left = 75.
            - sx * [
                177., 170., 168., 166., 176., 167., 166., 165., 176., 170., 166., 166., 176., 167.,
                166., 166.,
            ][i];
        let top = foot - floor * sx;
        return Placement {
            head: (left + 215. * sx, top + 105. * sx),
            left,
            top,
            sx,
            sy: sx,
        };
    }
    let (px, py, hx, hy) = MARKS[index - 146];
    let t = if b.reduced {
        0.
    } else if b.pose == Butterfly {
        crate::behavior::chase_time(b.age)
    } else {
        b.age
    };
    let ramp = |a: f32, z: f32| ease((t - a) / (z - a));
    let mut x = 75.;
    let mut y = 140.;
    let mut sx = 0.434;
    let mut sy = sx;
    match b.pose {
        Bow => {
            let dip = ramp(0.39, 1.06) - ramp(1.42, 2.08);
            let nod = ramp(2.09, 2.27) - ramp(2.31, 2.53);
            // 俯身时头顶连续下降，保持鞋底和双脚间距不变。
            let height = 132. - 26. * dip - 7. * nod;
            sy = height / [306., 297., 250., 291.][index - 146];
        }
        Butterfly => {
            x += -12. * ramp(0.36, 0.91) + 30. * ramp(1.19, 1.91) - 18. * ramp(2.26, 2.82);
            y -= 13. * hop(t, 1.64, 2.09);
            sy -= 0.026 * hop(t, 2.09, 2.36);
        }
        Sneeze => {
            let intake = ramp(0.88, 1.19) - ramp(1.22, 1.3);
            let burst = hop(t, 1.28, 1.6);
            sy += 0.015 * intake - 0.036 * burst - 0.009 * hop(t, 0.32, 0.58);
            sx += 0.012 * burst;
            x += 2. * burst + 1.3 * (t * 32.).sin() * hop(t, 0.18, 0.72);
        }
        BubbleBall => {
            sx = 0.41;
            sy = sx;
            for hit in CONTACTS {
                let d = t - hit;
                y -= 5. * hop(d, -0.08, 0.18);
                sy -= 0.028 * hop(d, -0.29, -0.08) + 0.021 * hop(d, 0.18, 0.36);
            }
            y -= 6. * hop(t, 2.61, 2.96);
        }
        _ => unreachable!(),
    }
    let left = x - px * sx;
    let top = y - py * sy;
    Placement {
        head: (left + hx * sx, top + hy * sy),
        left,
        top,
        sx,
        sy,
    }
}

pub(super) fn butterfly(age: f32) -> (f32, f32) {
    let t = crate::behavior::chase_time(age);
    let ramp = |a: f32, z: f32| ease((t - a) / (z - a));
    let x = 19. + 119. * ramp(0.74, 1.54) - 22. * ramp(1.95, 2.45) + 30. * ramp(2.53, 3.8);
    let y = 83. - 59. * ramp(0.54, 1.13) + 38. * ramp(1.14, 1.56) - 43. * ramp(1.58, 1.93)
        + 65. * ramp(1.97, 2.38)
        - 64. * ramp(2.54, 3.67);
    let chase = ramp(1.04, 1.19) - ramp(1.56, 1.72);
    (
        x + (139. - x) * chase + 4. * (age * 12.).sin(),
        y + (4. + 8. * chase) * (age * 14.).sin(),
    )
}

pub(super) const POP: f32 = 2.48;
pub(super) fn bubble(t: f32) -> (f32, f32, f32) {
    let [a, b] = CONTACTS;
    let t = t.min(POP);
    let squash = 1. - ease((t - a).abs().min((t - b).abs()) / 0.115);
    let (x, y) = if t < a {
        let u = t / a;
        (139. - 52. * u, 44. - 22. * u - 21. * hop(t, 0., a))
    } else if t < b {
        (87. - 17. * (t - a) / (b - a), 22. - 13. * hop(t, a, b))
    } else {
        let u = (t - b) / (POP - b);
        (70. - 48. * u, 22. - 31. * u + 68. * u * u)
    };
    (x, y, squash)
}

// 每行四张关键姿势，时间点为该姿势的结束时刻。收尾留出回到待机的一拍。
pub(super) fn daily_frame(b: &Body) -> Option<usize> {
    let (base, still, keys): (usize, usize, &[(f32, usize)]) = match b.pose {
        Sweep => (
            178,
            1,
            &[
                (0.55, 0),
                (0.91, 1),
                (1.26, 2),
                (1.62, 1),
                (1.98, 2),
                (2.3, 1),
                (2.7, 2),
                (3., 0),
                (3.74, 3),
            ],
        ),
        Wipe => (
            182,
            1,
            &[
                (0.56, 0),
                (0.94, 1),
                (1.14, 0),
                (1.52, 2),
                (1.72, 0),
                (2.09, 1),
                (2.28, 0),
                (2.65, 2),
                (2.93, 0),
                (3.76, 3),
            ],
        ),
        Garden => (
            186,
            3,
            &[(0.79, 0), (2.13, 1), (2.42, 0), (3.54, 2), (4.78, 3)],
        ),
        Cuddle => (
            190,
            2,
            &[
                (0.57, 0),
                (0.92, 1),
                (1.94, 2),
                (2.24, 1),
                (2.98, 3),
                (3.23, 1),
                (3.78, 2),
            ],
        ),
        Fish => (
            194,
            3,
            &[
                (0.88, 0),
                (2.16, 1),
                (2.43, 0),
                (2.86, 2),
                (3.06, 0),
                (3.4, 2),
                (4.76, 3),
            ],
        ),
        Rain => (
            198,
            2,
            &[
                (0.74, 0),
                (1.14, 1),
                (2., 2),
                (2.52, 3),
                (2.94, 2),
                (3.51, 3),
                (4.26, 2),
                (4.54, 1),
                (4.83, 0),
            ],
        ),
        Balloon => (
            202,
            1,
            &[
                (0.68, 0),
                (1.25, 1),
                (2.16, 2),
                (3.32, 3),
                (3.83, 2),
                (4.39, 1),
                (4.81, 0),
            ],
        ),
        Scout => (
            206,
            2,
            &[
                (0.55, 0),
                (1., 1),
                (2.27, 2),
                (2.49, 1),
                (3.43, 3),
                (3.82, 0),
            ],
        ),
        _ => return None,
    };
    if b.reduced {
        return Some(base + still);
    }
    if b.age < 0.12 {
        return Some(0);
    }
    Some(
        keys.iter()
            .find(|(until, _)| b.age < *until)
            .map_or(0, |(_, key)| base + key),
    )
}

// 鞋底（坐姿使用凳脚）和脸部中心。浇花时水平原点固定在花盆上。
fn daily_placement(b: &Body, index: usize) -> Placement {
    const MARKS: [(f32, f32, f32, f32); 32] = [
        (156., 309., 155., 117.),
        (138., 307., 175., 144.),
        (145., 309., 171., 166.),
        (149., 308., 150., 115.),
        (158., 305., 159., 113.),
        (158., 306., 164., 100.),
        (169., 307., 132., 178.),
        (160., 306., 162., 117.),
        (256., 297., 179., 141.),
        (256., 297., 162., 127.),
        (253., 297., 173., 149.),
        (255., 297., 163., 130.),
        (162., 307., 161., 111.),
        (158., 307., 156., 119.),
        (157., 307., 157., 125.),
        (158., 307., 166., 95.),
        (149., 300., 172., 122.),
        (149., 300., 166., 125.),
        (149., 300., 156., 115.),
        (149., 300., 153., 108.),
        (158., 303., 173., 114.),
        (157., 303., 160., 109.),
        (145., 303., 147., 112.),
        (141., 303., 155., 126.),
        (162., 305., 163., 124.),
        (149., 305., 141., 143.),
        (155., 289., 135., 137.),
        (164., 302., 129., 160.),
        (162., 305., 170., 120.),
        (157., 305., 164., 121.),
        (157., 305., 158., 119.),
        (157., 305., 152., 112.),
    ];
    let (px, py, hx, hy) = MARKS[index - 178];
    let t = if b.reduced { 0. } else { b.age };
    let ramp = |a: f32, z: f32| ease((t - a) / (z - a));
    let mut x = 76.;
    let mut y = 140.;
    let mut sx = 0.427;
    let mut stretch = 0.;
    match b.pose {
        Sweep => {
            x += 3. * (t * 8.8).sin() * hop(t, 0.4, 2.9);
            stretch -= 0.032 * hop(t, 2.95, 3.45);
        }
        Wipe => {
            let wipe = hop(t, 0.34, 2.95);
            x += 6. * (t * 5.55 - 2.6).sin() * wipe;
            stretch += 0.026 * (t * 5.55 - 2.6).sin() * wipe;
        }
        Garden => {
            x = 124.;
            sx = 0.409;
            stretch += 0.016 * hop(t, 3.54, 3.94);
        }
        Cuddle => {
            x += 4. * (t * 6.).sin() * hop(t, 0.68, 3.9);
            stretch -= 0.04 * hop(t, 0.92, 1.94);
            y -= 6. * hop(t, 2.24, 2.98);
        }
        Fish => {
            sx = 0.401;
            stretch -= 0.034 * hop(t, 0.88, 2.16);
            stretch += 0.04 * hop(t, 3.36, 3.75);
        }
        Rain => {
            sx = 0.399;
            y -= 12. * hop(t, 2., 2.52) + 11. * hop(t, 2.94, 3.51);
            stretch -= 0.045 * (hop(t, 1.76, 2.) + hop(t, 2.52, 2.78) + hop(t, 3.51, 3.77));
        }
        Balloon => {
            let float = ramp(0.75, 1.9) - ramp(3.3, 4.38);
            sx = 0.35;
            x += float * 12. * (t * 2.65).sin();
            y -= float * (14. + 3. * (t * 5.).sin());
        }
        Scout => {
            x += 4. * hop(t, 1., 2.27);
            stretch += 0.028 * hop(t, 2.49, 2.89);
        }
        _ => unreachable!(),
    }
    let sy = sx * (1. + stretch + 0.008 * (t * 4.8).sin());
    let left = x - px * sx;
    let top = y - py * sy;
    Placement {
        head: (left + hx * sx, top + hy * sy),
        left,
        top,
        sx,
        sy,
    }
}
