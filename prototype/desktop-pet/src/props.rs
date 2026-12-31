//! 鲸鱼娘的道具与水花。与角色共用 160 单位画布，时间只取自动作时钟。
use super::{MILK, MINT};
use crate::behavior::{Body, Pose::*};
use tiny_skia::*;
const AQUA: u32 = 0x56bdfa;

pub use crate::motion::ease;
pub fn amount(b: &Body) -> f32 {
    ease(b.age / 0.48) * ease((b.pose.duration() - b.age) / 0.48)
}
use super::theater::{POP, bubble, butterfly};
struct Pen<'a> {
    out: &'a mut Pixmap,
    alpha: f32,
}
impl Pen<'_> {
    fn path(&mut self, p: PathBuilder, c: u32) {
        if let Some(path) = p.finish() {
            let mut paint = Paint::default();
            paint.set_color_rgba8(
                (c >> 16) as _,
                (c >> 8) as _,
                c as _,
                (255. * self.alpha) as _,
            );
            let s = self.out.width() as f32 / 160.;
            self.out.fill_path(
                &path,
                &paint,
                FillRule::Winding,
                Transform::from_scale(s, s),
                None,
            );
        }
    }
    fn oval(&mut self, x: f32, y: f32, w: f32, h: f32, c: u32) {
        if let Some(r) = Rect::from_xywh(x - w, y - h, w * 2., h * 2.) {
            let mut p = PathBuilder::new();
            p.push_oval(r);
            self.path(p, c)
        }
    }
}
// 升空两帧的气球超出图集格顶，在气球背后补出两个圆弧。
pub(super) fn balloon_cap(out: &mut Pixmap, x: f32, y: f32) {
    let mut p = Pen { out, alpha: 1. };
    for side in [-1., 1.] {
        p.oval(x + 10.8 * side, y + 5., 13., 14., 0x982035);
        p.oval(x + 10.8 * side, y + 5., 12.3, 13.3, 0xef3747);
    }
    p.oval(x - 14., y - 4., 2.8, 1.3, MILK);
}
pub fn paint(out: &mut Pixmap, b: &Body, cx: f32, cy: f32, accent: u32) {
    let k = amount(b);
    let t = b.age;
    let mut p = Pen { out, alpha: k };
    match b.pose {
        Sweep => {
            for start in [0.91, 1.62, 2.30] {
                let u = (t - start) / 0.48;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                for i in 0..5 {
                    let j = i as f32;
                    p.alpha = 0.78 * ease(u * 6.) * ease((1. - u) * 2.);
                    let x = 130. - u * (24. + 5. * j);
                    let y = 139. - (8. + j * 3.) * 4. * u * (1. - u);
                    p.oval(x, y, 1.8, 1.3, 0xd9a979);
                }
            }
        }
        Wipe | Garden | Scout => {
            let (x, y, start) = match b.pose {
                Wipe => (120., 42., 1.),
                Garden => (123., 83., 3.48),
                _ => (136., 24., 2.46),
            };
            for i in 0..4 {
                let j = i as f32;
                let u = (t - start - 0.16 * j) / 0.62;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                let r = 5. * (u * std::f32::consts::PI).sin();
                let x = x + 15. * (j * 2.4).sin();
                let y = y + 10. * (j * 2.4).cos() - u * 8.;
                p.oval(x, y, r, r * 0.24, accent);
                p.oval(x, y, r * 0.24, r, MILK);
            }
        }
        Fish if t < 3.4 => {
            for i in 0..3 {
                let u = (t * 1.6 + i as f32 / 3.).fract();
                p.alpha = k * (1. - u) * 0.7;
                for dx in [-1., 1.] {
                    p.oval(133. + dx * 9. * u, 140. + u * 2., 5. * u, 0.9, AQUA);
                }
            }
        }
        Rain => {
            for i in 0..18 {
                let j = i as f32;
                let u = (t * 1.65 + j * 0.381).fract();
                let x = 10. + (j * 47.).rem_euclid(145.) - u * 8.;
                let y = u * 149.;
                if x > 32. && x < 133. && y > 26. {
                    continue;
                }
                p.alpha = k * 0.72;
                p.oval(x, y, 0.95, 3., AQUA);
            }
            for start in [2.52, 3.51] {
                let u = (t - start) / 0.43;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                for side in [-1., 1.] {
                    p.alpha = 1. - u;
                    p.oval(
                        76. + side * (8. + u * 36.),
                        140. - 54. * u * (1. - u),
                        2.,
                        2.8,
                        AQUA,
                    );
                }
            }
        }
        Butterfly => {
            let (x, y) = butterfly(t);
            let flap = 0.22 + 0.78 * (t * 15. + (t * 8.).sin()).cos().abs();
            for side in [-1., 1.] {
                for j in 1..=4 {
                    let d = j as f32;
                    p.oval(x + side * 0.7 * d, y - 3. - d, 0.55, 0.72, 0x674376);
                }
            }
            for side in [-1., 1.] {
                p.oval(x + side * 4. * flap, y + 3., 3.8 * flap, 3.8, 0xff91b2);
                p.oval(x + side * 5. * flap, y - 3., 4.8 * flap, 6., accent);
                p.oval(x + side * 6. * flap, y - 5., 1.6 * flap, 2., MILK);
            }
            p.oval(x, y, 1.3, 5., 0x674376);
        }
        Sneeze => {
            // 喷嚏从捂嘴的手边发出，之后水珠独立飞行。
            for i in -3..=3 {
                let d = i as f32;
                let u = (t - 1.3 - d.abs() * 0.014) / (0.48 + 0.026 * d);
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                p.alpha = k * ease(u * 10.) * ease((1. - u) * 2.);
                let x = 68. - (53. - d.abs() * 4.) * (1. - (1. - u).powi(2));
                let y = 92. + d * 8. * u + 24. * u * u;
                let r = 2.4 - 1.4 * u;
                p.oval(x, y, r * (1.9 - u), r, AQUA);
                p.oval(x - 0.6, y - 0.6, r * 0.6, r * 0.4, MILK);
            }
        }
        Wish => {
            for i in 0..12 {
                let u = (t - 0.28 - i as f32 * 0.028) / 1.12;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                let x = cx + 73. - 133. * u;
                let y = cy - 54. + 33. * u * u;
                let r = if i == 0 { 7. } else { 2.6 - i as f32 * 0.19 };
                p.alpha = k * ease((1. - u) * 5.);
                p.oval(x, y, r, r * 0.32, accent);
                p.oval(x, y, r * 0.32, r, accent);
                p.oval(x, y, r * 0.26, r * 0.26, MILK);
            }
            for i in 0..8 {
                let u = (t - 2.65 - i as f32 * 0.036) / 0.88;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                let theta = i as f32 * std::f32::consts::TAU / 8.;
                let x = cx + theta.cos() * (27. + 32. * u);
                let y = cy + theta.sin() * (18. + 30. * u) - 12. * u;
                p.alpha = k * ease(u * 6.) * ease((1. - u) * 2.);
                p.oval(x, y, 4., 1.4, accent);
                p.oval(x, y, 1.4, 4., accent);
            }
        }
        BubbleBall => {
            let (x, y, squash) = bubble(t);
            if t < POP {
                let w = 8. + 3. * squash;
                let h = 8. - 2. * squash;
                p.oval(x, y, w, h, AQUA);
                p.alpha *= 0.84;
                p.oval(x, y, w - 1.5, h - 1.5, 0xc6f6ff);
                p.oval(x - 3., y - 3., 2.3, 2., MILK);
            } else {
                let u = ((t - POP) / 0.42).min(1.);
                p.alpha = k * ease(1. - u);
                for i in 0..7 {
                    let theta = i as f32 * std::f32::consts::TAU / 7.;
                    let r = 8. + 13. * u;
                    p.oval(x + r * theta.cos(), y + r * theta.sin(), 2.6, 2.6, AQUA);
                }
            }
        }
        Bubbles => {
            for i in 0..5 {
                let u = (t - i as f32 * 0.53 - 0.22) / 2.;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                let x = cx + ease(u * 5.) * 24. + u * (25. + i as f32 * 6.) + 6. * (u * 9.).sin();
                let y = cy - 13. - u * 61.;
                let r = (4. + i as f32 * 1.7) * ease(u * 5.);
                p.alpha = k * ease((1. - u) * 6.);
                p.oval(x, y, r, r, AQUA);
                p.alpha *= 0.8;
                p.oval(x, y, r * 0.79, r * 0.79, 0xdbfaff);
                p.oval(x - r * 0.3, y - r * 0.38, r * 0.21, r * 0.21, 0xffffff);
            }
        }
        Splash => {
            // 分批发射，水滴沿抛物线落到身侧，尾端淡出。
            for i in 0..18 {
                let u = (t - 0.22 - i as f32 * 0.09) / 1.22;
                if !(0.0..1.).contains(&u) {
                    continue;
                }
                let d = if i % 2 == 0 { 1. } else { -1. };
                let x = cx + d * u * (50. + (i % 5) as f32 * 5.);
                let y = cy - 55. - u * (106. - (i % 3) as f32 * 12.) + u * u * 209.;
                p.alpha = k * ease((1. - u) * 4.);
                p.oval(x, y, 3.5, 4.5, if i % 3 == 0 { MINT } else { AQUA });
                p.oval(x - 1., y - 1., 1., 1.5, MILK);
            }
        }
        Stretch => {
            for d in [-1., 1.] {
                let x = cx + 54. * d;
                let y = cy - 46. + 6. * (t * 6.).sin();
                p.oval(x, y, 2., 8., accent);
                p.oval(x, y, 7., 2., accent);
            }
        }
        _ => {}
    }
}
pub fn effects(out: &mut Pixmap, b: &Body, cx: f32, cy: f32, accent: u32) {
    let mut p = Pen { out, alpha: 1. };
    let t = b.clock;
    if b.zones {
        let (cx, cy) = super::head_center(b);
        p.alpha = 0.38;
        p.oval(cx, cy - 10., 30., 25., 0xee4266);
        p.alpha = 1.;
    }
    if b.reduced {
        return;
    }
    match b.pose {
        Hearts | Cuddle => {
            if b.pose == Cuddle && b.age < 0.92 {
                return;
            }
            for i in 0..if b.pose == Cuddle { 3 } else { 6 } {
                let u = (b.age * 0.56 + i as f32 / 6.).fract();
                let side = if i % 2 == 0 { -1. } else { 1. };
                let x = cx + side * (38. + u * 15. + 3. * (u * 9.).sin());
                let y = cy + 16. - 58. * u;
                let r = 5. + 2. * (u * std::f32::consts::PI).sin();
                p.alpha = amount(b) * ease(u * 6.) * ease((1. - u) * 4.);
                let mut heart = PathBuilder::new();
                heart.move_to(x, y + r);
                for d in [-1., 1.] {
                    if d > 0. {
                        heart.move_to(x, y + r);
                    }
                    heart.cubic_to(
                        x + 2. * d * r,
                        y - r * 0.4,
                        x + d * r * 0.45,
                        y - 1.4 * r,
                        x,
                        y - r * 0.48,
                    );
                    heart.close();
                }
                p.path(heart, if i % 2 == 0 { 0xff6595 } else { 0xff91ab });
                p.oval(x - r * 0.45, y - r * 0.4, 1., 1., MILK);
            }
        }
        Pet | Wave | Wake => {
            for i in 0..3 {
                let x = cx + if i == 0 { -39. } else { 32. + 9. * i as f32 };
                let y = cy - 14. - (b.age * 16. + i as f32 * 9.) % 29.;
                p.alpha = 0.8 + 0.2 * (t * 8.).sin();
                p.oval(x, y, 2., 6., accent);
                p.oval(x, y, 5., 2., accent);
            }
        }
        Sleep | Doze => {
            for i in 0..3 {
                let u = (t * 0.42 + i as f32 / 3.).fract();
                p.alpha = 1. - u;
                let x = cx + 34. + u * 12.;
                let y = cy - 6. - u * 37.;
                p.oval(x, y, 3. + u * 5., 3. + u * 5., AQUA);
                p.oval(x - 1., y - 1., 1. + u * 2., 1. + u * 2., MILK);
            }
        }
        Music => {
            for i in 0..2 {
                let u = (b.age * 0.65 + i as f32 * 0.5).fract();
                let side = if i == 0 { -1. } else { 1. };
                let x = cx + side * (34. + u * 12.) + 3. * (u * 8.).sin();
                let y = cy - 12. - u * 44.;
                p.alpha = ease(u * 5.) * ease((1. - u) * 3.5);
                p.oval(x, y, 4.2, 3.0, if i == 0 { MINT } else { accent });
                p.oval(
                    x + 3.1,
                    y - 6.5,
                    1.1,
                    6.5,
                    if i == 0 { MINT } else { accent },
                );
                p.oval(
                    x + 5.2,
                    y - 11.5,
                    3.2,
                    1.6,
                    if i == 0 { MINT } else { accent },
                );
            }
        }
        Bounce => {
            for i in 0..2 {
                let side = if i == 0 { -1. } else { 1. };
                let pulse = ((b.age * 1.15).fract() * std::f32::consts::PI).sin();
                p.alpha = pulse * 0.9;
                let x = cx + side * (46. + i as f32 * 4.);
                let y = cy - 18. - pulse * 24.;
                let r = 4. + pulse * 3.;
                p.oval(x, y, r * 0.3, r, accent);
                p.oval(x, y, r, r * 0.3, accent);
            }
        }
        TailWag => {
            for i in 0..3 {
                let u = (b.age * 1.4 + i as f32 * 0.33).fract();
                let side = if i % 2 == 0 { 1. } else { -1. };
                p.alpha = ease(u * 5.) * ease((1. - u) * 3.) * 0.85;
                let x = cx + side * (42. + u * 14.);
                let y = cy + 16. - u * 18.;
                p.oval(x, y, 3.2, 3.2, AQUA);
                p.oval(x - 1., y - 1., 1.1, 1.1, MILK);
            }
        }
        Yawn => {
            for i in 0..2 {
                let u = (b.age * 0.5 + i as f32 * 0.45).fract();
                p.alpha = ease(u * 4.) * ease((1. - u) * 2.5) * 0.7;
                let x = cx + 26. + u * 14.;
                let y = cy - 8. - u * 30.;
                p.oval(x, y, 3. + u * 3.5, 3. + u * 3.5, 0xe8f6ff);
            }
        }
        StarGaze => {
            for (i, (ox, oy, spd)) in [
                (-42., -42., 2.4),
                (38., -48., 3.1),
                (-16., -56., 2.8),
                (18., -52., 3.5),
            ]
            .into_iter()
            .enumerate()
            {
                let tw = 0.35 + 0.65 * ((b.age * spd + i as f32 * 1.3).sin() * 0.5 + 0.5);
                p.alpha = amount(b) * tw;
                let r = 3.2 + tw * 3.2;
                let c = if i % 2 == 0 { accent } else { MILK };
                p.oval(cx + ox, cy + oy, r * 0.28, r, c);
                p.oval(cx + ox, cy + oy, r, r * 0.28, c);
            }
        }
        Shy => {
            p.alpha = amount(b) * 0.32;
            p.oval(cx - 22., cy + 2., 9., 4.5, 0xff8fab);
            p.oval(cx + 22., cy + 2., 9., 4.5, 0xff8fab);
            let u = (b.age * 0.7).fract();
            p.alpha = amount(b) * ease(u * 5.) * ease((1. - u) * 3.) * 0.7;
            p.oval(cx + 38., cy - 26. - u * 14., 4., 4., 0xffa6c1);
        }
        Spin => {
            for i in 0..5 {
                let ang = b.age * 8. + i as f32 * std::f32::consts::TAU / 5.;
                let x = cx + ang.cos() * 44.;
                let y = cy - 6. + ang.sin() * 14.;
                p.alpha = amount(b) * (0.45 + 0.55 * (ang.sin() * 0.5 + 0.5));
                p.oval(x, y, 3.8, 3.8, if i % 2 == 0 { AQUA } else { MINT });
                p.oval(x - 1., y - 1., 1.2, 1.2, MILK);
            }
        }
        Cheer => {
            for i in 0..4 {
                let u = (b.age * 0.9 + i as f32 * 0.25).fract();
                let side = if i % 2 == 0 { -1. } else { 1. };
                let x = cx + side * (36. + u * 20.);
                let y = cy - 20. - u * 34.;
                let r = 4. + (1. - u) * 3.;
                p.alpha = amount(b) * ease(u * 6.) * ease((1. - u) * 3.);
                let c = if i < 2 { accent } else { MINT };
                p.oval(x, y, r * 0.3, r, c);
                p.oval(x, y, r, r * 0.3, c);
            }
        }
        Dizzy => {
            for i in 0..3 {
                let ang = b.age * 5.6 + i as f32 * std::f32::consts::TAU / 3.;
                let x = cx + ang.cos() * 34.;
                let y = cy - 42. + ang.sin() * 9.;
                p.alpha = amount(b) * (0.55 + 0.45 * (ang.sin() * 0.5 + 0.5));
                let r = 4.8;
                let c = if i == 0 { accent } else { AQUA };
                p.oval(x, y, r * 0.3, r, c);
                p.oval(x, y, r, r * 0.3, c);
            }
        }
        _ => {}
    }
    if b.motion.startle > 0.12 {
        let a = ((b.motion.startle - 0.12) / 0.26).clamp(0., 1.);
        p.alpha = a;
        let x = cx + 44.;
        let y = cy - 34.;
        p.oval(x, y, 2., 7., accent);
        p.oval(x, y, 7., 2., accent);
    } else if b.emotion_warmth > 0.2 && !matches!(b.pose, Hearts | Pet | Sleep | Doze | Held | Fall)
    {
        let w = (b.emotion_warmth - 0.2) / 0.8;
        for i in 0..2 {
            let u = (t * 0.38 + i as f32 * 0.55).fract();
            let side = if i == 0 { -1. } else { 1. };
            let x = cx + side * (36. + u * 10.);
            let y = cy - 22. - u * 28.;
            p.alpha = w * 0.65 * ease(u * 6.) * ease((1. - u) * 4.);
            let r = 3. + 2. * (u * std::f32::consts::PI).sin();
            p.oval(x, y, r * 0.32, r, accent);
            p.oval(x, y, r, r * 0.32, accent);
        }
    }
}
