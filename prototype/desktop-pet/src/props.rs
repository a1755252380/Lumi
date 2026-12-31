//! 鲸鱼娘的道具与水花。与角色共用 160 单位画布，时间只取自动作时钟。
use super::{MILK, MINT};
use crate::behavior::{Body, Pose::*};
use tiny_skia::*;
const AQUA: u32 = 0x56bdfa;

pub fn ease(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}
pub fn amount(b: &Body) -> f32 {
    ease(b.age / 0.48) * ease((b.pose.duration() - b.age) / 0.48)
}
pub fn bite(t: f32) -> f32 {
    ((t - 0.55) * std::f32::consts::PI / 1.22).sin().powi(4)
}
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
pub fn paint(out: &mut Pixmap, b: &Body, cx: f32, cy: f32, accent: u32) {
    let k = amount(b);
    let t = b.age;
    let mut p = Pen { out, alpha: k };
    match b.pose {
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
        Hearts => {
            for i in 0..6 {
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
        _ => {}
    }
}
