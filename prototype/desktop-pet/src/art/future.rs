//! 未来（全高清管线）。
//! 0..5 为 432×576 超采样站立母版与眼部注册；5..14 为核心互动高清切片；
//! 14..24 为 6 关节分层悬垂拎起；24..150 为全部 14 张 3×3（341×341）高清动作图集。
use super::*;

const HD_STAND: usize = 0; // 0: 睁眼, 1: 闭眼, 2: 半闭, 3: 左看, 4: 右看
const HD_CORE: usize = 5; // 5..8 走动, 8..11 摸头, 11..13 招手, 13 蹲落
const HD_DANGLE_TORSO: usize = 14; // 14..18 四套拎起表情躯干
const HD_DANGLE_PARTS: usize = 18; // 18..24 六个独立摆动关节
const HD_SHEETS: usize = 24; // 24..150: hd_01..hd_14 共 42 行 × 3 帧
pub(super) const COUNT: usize = HD_SHEETS + 14 * 9;

// 全部 42 个 3×3 高清动作行的起始索引（每行 3 帧）。
const ROW_SIT: usize = HD_SHEETS; // hd_01 row 0
const ROW_HELD_UP: usize = HD_SHEETS + 3; // hd_01 row 1
const ROW_FALL: usize = HD_SHEETS + 6; // hd_01 row 2
const ROW_HEARTS: usize = HD_SHEETS + 9; // hd_02 row 0
const ROW_DIZZY: usize = HD_SHEETS + 12; // hd_02 row 1
const ROW_BOUNCE: usize = HD_SHEETS + 15; // hd_02 row 2
const ROW_EAT: usize = HD_SHEETS + 18; // hd_03 row 0
const ROW_READ: usize = HD_SHEETS + 21; // hd_03 row 1
const ROW_WORK: usize = HD_SHEETS + 24; // hd_03 row 2
const ROW_DOZE: usize = HD_SHEETS + 27; // hd_04 row 0
const ROW_SLEEP: usize = HD_SHEETS + 30; // hd_04 row 1
const ROW_WAKE: usize = HD_SHEETS + 33; // hd_04 row 2
const ROW_STRETCH: usize = HD_SHEETS + 36; // hd_05 row 0
const ROW_TEA: usize = HD_SHEETS + 39; // hd_05 row 1
const ROW_FLOWERS: usize = HD_SHEETS + 42; // hd_05 row 2
const ROW_PHOTO: usize = HD_SHEETS + 45; // hd_06 row 0
const ROW_GIFT: usize = HD_SHEETS + 48; // hd_06 row 1
const ROW_MUSIC: usize = HD_SHEETS + 51; // hd_06 row 2
const ROW_THINK: usize = HD_SHEETS + 54; // hd_07 row 0
const ROW_BUBBLES: usize = HD_SHEETS + 57; // hd_07 row 1
const ROW_SPLASH: usize = HD_SHEETS + 60; // hd_07 row 2
const ROW_YAWN: usize = HD_SHEETS + 63; // hd_08 row 0
const ROW_STARGAZE: usize = HD_SHEETS + 66; // hd_08 row 1
const ROW_SHY: usize = HD_SHEETS + 69; // hd_08 row 2
const ROW_SPIN: usize = HD_SHEETS + 72; // hd_09 row 0
const ROW_CHEER: usize = HD_SHEETS + 75; // hd_09 row 1
const ROW_BUTTERFLY: usize = HD_SHEETS + 78; // hd_09 row 2
const ROW_SNEEZE: usize = HD_SHEETS + 81; // hd_10 row 0
const ROW_WISH: usize = HD_SHEETS + 84; // hd_10 row 1
const ROW_BUBBLEBALL: usize = HD_SHEETS + 87; // hd_10 row 2
const ROW_PEEK: usize = HD_SHEETS + 90; // hd_11 row 0
const ROW_POPUP: usize = HD_SHEETS + 93; // hd_11 row 1
const ROW_SKID: usize = HD_SHEETS + 96; // hd_11 row 2
const ROW_BOW: usize = HD_SHEETS + 99; // hd_12 row 0
const ROW_SWEEP: usize = HD_SHEETS + 102; // hd_12 row 1
const ROW_WIPE: usize = HD_SHEETS + 105; // hd_12 row 2
const ROW_GARDEN: usize = HD_SHEETS + 108; // hd_13 row 0
const ROW_CUDDLE: usize = HD_SHEETS + 111; // hd_13 row 1
const ROW_FISH: usize = HD_SHEETS + 114; // hd_13 row 2
const ROW_RAIN: usize = HD_SHEETS + 117; // hd_14 row 0
const ROW_BALLOON: usize = HD_SHEETS + 120; // hd_14 row 1
const ROW_SCOUT: usize = HD_SHEETS + 123; // hd_14 row 2

fn seated(p: crate::behavior::Pose) -> bool {
    matches!(
        p,
        Eat | Read | Work | Doze | Sleep | Tea | Garden | Cuddle | Fish
    )
}

fn dangle_expression(age: f32) -> usize {
    let phase = (age - 0.25).rem_euclid(3.2);
    if phase < 0.65 {
        0
    } else if phase < 0.82 {
        1
    } else if phase < 1.45 {
        2
    } else if phase < 1.65 {
        1
    } else if phase < 2.35 {
        0
    } else {
        3
    }
}

pub(super) fn key(b: &Body) -> usize {
    let t = b.age;
    let duration = b.pose.duration();
    let gaze = if b.gaze[0].abs() > 0.1 {
        b.gaze[0]
    } else {
        b.look as f32
    };
    if b.reduced {
        return match b.pose {
            Idle if b.walk != 0. => HD_CORE + 1,
            Idle => HD_STAND,
            Watch => {
                if gaze < -0.2 {
                    HD_STAND + 3
                } else if gaze > 0.2 {
                    HD_STAND + 4
                } else {
                    HD_STAND
                }
            }
            Pet => HD_CORE + 4,
            Wave => HD_CORE + 6,
            Held if b.dangle => HD_DANGLE_TORSO,
            Held => ROW_HELD_UP + 1,
            Fall => ROW_FALL,
            Land => HD_CORE + 8,
            Hearts => ROW_HEARTS + 1,
            Dizzy => ROW_DIZZY + 1,
            Bounce => ROW_BOUNCE + 1,
            Eat => ROW_EAT + 1,
            Read => ROW_READ + 1,
            Work => ROW_WORK + 1,
            Doze => ROW_DOZE + 1,
            Sleep => ROW_SLEEP + 1,
            Wake => ROW_WAKE + 1,
            Stretch => ROW_STRETCH + 1,
            Tea => ROW_TEA + 1,
            Flowers => ROW_FLOWERS + 1,
            Photo => ROW_PHOTO + 1,
            Gift => ROW_GIFT + 1,
            Music => ROW_MUSIC + 1,
            Think => ROW_THINK + 1,
            Bubbles => ROW_BUBBLES + 1,
            Splash => ROW_SPLASH + 1,
            Yawn => ROW_YAWN + 1,
            StarGaze => ROW_STARGAZE + 1,
            Shy => ROW_SHY + 1,
            Spin | TailWag => ROW_SPIN + 1,
            Cheer => ROW_CHEER + 1,
            Butterfly => ROW_BUTTERFLY + 1,
            Sneeze => ROW_SNEEZE + 1,
            Wish => ROW_WISH + 1,
            BubbleBall => ROW_BUBBLEBALL + 1,
            Peek => ROW_PEEK + 1,
            PopUp => ROW_POPUP + 1,
            Skid => ROW_SKID + 1,
            Bow => ROW_BOW + 1,
            Sweep => ROW_SWEEP + 1,
            Wipe => ROW_WIPE + 1,
            Garden => ROW_GARDEN + 1,
            Cuddle => ROW_CUDDLE + 1,
            Fish => ROW_FISH + 1,
            Rain => ROW_RAIN + 1,
            Balloon => ROW_BALLOON + 1,
            Scout => ROW_SCOUT + 1,
        };
    }

    // 入座、起身共用 hd_01 第一行 3 帧过渡（站→蹲→坐 / 坐→蹲→站）。
    if seated(b.pose) && !seated(b.previous) && t < 0.36 {
        return ROW_SIT + ((t / 0.12) as usize).min(2);
    }
    if matches!(b.pose, Idle | Stretch)
        && seated(b.previous)
        && t < 0.36
        && b.walk == 0.
        && !b.preview
    {
        return ROW_SIT + 2 - ((t / 0.12) as usize).min(2);
    }

    let pingpong = |step: f32| [0, 1, 2, 1][((t / step) as usize) % 4];
    let once3 = |start: f32, length: f32| {
        let p = ((t - start) / length).clamp(0., 1.);
        if p < 0.30 {
            0
        } else if p < 0.72 {
            1
        } else {
            2
        }
    };

    match b.pose {
        Idle if b.walk != 0. => HD_CORE + [0, 1, 2, 1][((b.clock * 7.5) as usize) % 4],
        Idle => {
            let blink = (b.clock * b.breath + 1.1) % 4.2;
            if blink < 3.92 {
                HD_STAND
            } else if blink < 3.98 || blink >= 4.14 {
                HD_STAND + 2
            } else {
                HD_STAND + 1
            }
        }
        Watch => {
            let blink = (b.clock * b.breath + 1.1) % 4.6;
            if blink >= 4.35 {
                if blink < 4.41 || blink >= 4.54 {
                    HD_STAND + 2
                } else {
                    HD_STAND + 1
                }
            } else if gaze < -0.18 {
                HD_STAND + 3
            } else if gaze > 0.18 {
                HD_STAND + 4
            } else {
                HD_STAND
            }
        }
        Pet => {
            HD_CORE
                + if t < 0.16 {
                    3
                } else if t < 0.42 {
                    4
                } else if t < 0.96 {
                    5
                } else if t < 1.14 {
                    4
                } else {
                    3
                }
        }
        Wave => HD_CORE + [6, 7][((t * 4.5) as usize) % 2],
        Held if b.dangle => HD_DANGLE_TORSO + dangle_expression(t),
        Held => {
            let tip = b.swing.angles()[4];
            let col = if tip < -0.05 {
                0
            } else if tip > 0.05 {
                2
            } else {
                pingpong(0.28)
            };
            ROW_HELD_UP + col
        }
        Fall => ROW_FALL + once3(0., if b.preview { 0.46 } else { 0.22 }),
        Land => {
            if t < 0.34 {
                HD_CORE + 8
            } else {
                HD_STAND
            }
        }
        Hearts => ROW_HEARTS + once3(0.15, 1.5),
        Dizzy => ROW_DIZZY + pingpong(0.22),
        Bounce => {
            let u = (t * 1.15).fract();
            ROW_BOUNCE + if u < 0.25 { 0 } else if u < 0.72 { 1 } else { 2 }
        }
        Eat => ROW_EAT + pingpong(0.42),
        Read => ROW_READ + [0, 0, 1, 2, 2, 1][((t / 0.55) as usize) % 6],
        Work => ROW_WORK + [0, 1, 0, 1, 2][((t / 0.24) as usize) % 5],
        Doze => ROW_DOZE + once3(0.42, 2.2),
        Sleep => ROW_SLEEP + pingpong(0.85),
        Wake => ROW_WAKE + once3(0., 0.80),
        Stretch => ROW_STRETCH + once3(if seated(b.previous) { 0.36 } else { 0. }, 2.1),
        Tea => ROW_TEA + once3(0.25, duration * 0.68),
        Flowers => ROW_FLOWERS + once3(0.2, duration * 0.68),
        Photo => ROW_PHOTO + once3(0.2, duration * 0.68),
        Gift => ROW_GIFT + once3(0.2, duration * 0.68),
        Music => ROW_MUSIC + pingpong(0.26),
        Think => ROW_THINK + pingpong(0.62),
        Bubbles => ROW_BUBBLES + pingpong(0.55),
        Splash => ROW_SPLASH + once3(0.2, duration * 0.65),
        Yawn => ROW_YAWN + once3(0.2, duration * 0.68),
        StarGaze => ROW_STARGAZE + pingpong(0.70),
        Shy => ROW_SHY + once3(0.18, duration * 0.68),
        Spin => [HD_STAND, ROW_SPIN, ROW_SPIN + 1, ROW_SPIN + 2][((t / 0.32) as usize) % 4],
        TailWag => [HD_STAND, ROW_SPIN, HD_STAND, ROW_SPIN + 2][((t / 0.26) as usize) % 4],
        Cheer => ROW_CHEER + pingpong(0.24),
        Butterfly => ROW_BUTTERFLY + pingpong(0.22),
        Sneeze => ROW_SNEEZE + once3(0.2, duration * 0.65),
        Wish => ROW_WISH + once3(0.25, duration * 0.68),
        BubbleBall => ROW_BUBBLEBALL + pingpong(0.28),
        Peek => ROW_PEEK + once3(0.35, 2.0),
        PopUp => ROW_POPUP + once3(0.25, 1.9),
        Skid => ROW_SKID + once3(0.12, 1.5),
        Bow => ROW_BOW + once3(0.2, duration * 0.68),
        Sweep => ROW_SWEEP + pingpong(0.28),
        Wipe => ROW_WIPE + pingpong(0.28),
        Garden => ROW_GARDEN + pingpong(0.65),
        Cuddle => ROW_CUDDLE + pingpong(0.65),
        Fish => ROW_FISH + once3(0.35, duration * 0.70),
        Rain => ROW_RAIN + pingpong(0.32),
        Balloon => ROW_BALLOON + once3(0.25, duration * 0.72),
        Scout => ROW_SCOUT + once3(0.25, duration * 0.68),
    }
}

// 同一个矩阵用于绘制、热区及特效。高清母版、341px 动作切片与 6 关节拎起共用同一脚底落点。
fn placement(b: &Body, index: usize) -> Transform {
    let (x, y, turn) = stage(b);
    let motion = b.motion.sample(
        b.pose,
        b.clock,
        b.age,
        b.breath,
        b.walk.abs(),
        b.happy,
        b.reduced,
    );
    let held = matches!(b.pose, Held | Fall);
    let mut angle = motion.angle + turn;
    let mut lift = motion.dy;
    if !b.reduced {
        if held {
            let joints = b.swing.angles();
            if (HD_DANGLE_TORSO..HD_DANGLE_PARTS).contains(&index) {
                angle += joints[0] * 0.22;
                lift += 3.5 * (joints[2] - joints[3]);
            } else {
                angle += joints[0] * 0.76 + joints[4] * 0.32;
                lift += 5. * (joints[2] - joints[3]);
            }
            if b.pose == Fall && b.preview {
                lift -= 11. * (1. - (b.age / 0.5).powi(2));
            }
        }
        if b.pose == Butterfly {
            lift -= 3. * (b.age * 13.).sin().abs();
        }
        if b.pose == Balloon {
            lift -= 7. * (b.age * 0.63).sin();
        }
    }
    let (cx, pivot, k, anchor_y) = if (HD_STAND..HD_CORE).contains(&index) {
        (216., 558., 138. / 538., 149.)
    } else if (HD_DANGLE_TORSO..HD_DANGLE_PARTS).contains(&index) {
        (128., 118., 136. / 256., 82.)
    } else {
        let p = if held { 160. } else { 326. };
        let k = 138. / 316.;
        (170., p, k, 149. + (p - 326.) * k)
    };
    Transform::from_translate(-cx, -pivot)
        .post_scale(k * motion.sx, k * motion.sy)
        .post_rotate(angle.to_degrees())
        .post_translate(80. + x + motion.dx, anchor_y + y + lift)
}

pub(super) fn head(b: &Body) -> (f32, f32) {
    let i = key(b);
    let (x, y) = if (HD_STAND..HD_CORE).contains(&i) {
        (216., 188.)
    } else if (HD_DANGLE_TORSO..HD_DANGLE_PARTS).contains(&i) {
        (94., 98.)
    } else if i == HD_CORE + 8 || matches!(b.pose, Doze | Sleep | Eat | Read | Work | Tea | Cuddle | Fish | Garden) {
        (170., 124.)
    } else {
        (170., 92.)
    };
    let mut p = Point::from_xy(x, y);
    placement(b, i).map_point(&mut p);
    (p.x, p.y + 10.)
}

// 6 关节分层绘制：左右发束、双臂、双腿各自绕关节枢轴按 60fps 独立摆动。
fn draw_hanging(
    out: &mut Pixmap,
    b: &Body,
    torso_index: usize,
    base: Transform,
    sprites: &[PixmapRef<'static>],
) {
    let angles = b.swing.angles();
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    let weight = if b.reduced { 0. } else { 1. };
    const JOINTS: [(f32, f32); 6] = [
        (52., 122.),  // 外侧长发
        (80., 122.),  // 内侧发束
        (102., 136.), // 左臂与袖口
        (140., 142.), // 右臂与袖口
        (154., 176.), // 左小腿
        (186., 176.), // 右小腿
    ];
    for i in [0, 1, 5, 4, 2, 3] {
        let (px, py) = JOINTS[i];
        let a = angles[i].clamp(-0.39, 0.39) * weight;
        let local = Transform::from_translate(-px, -py)
            .post_rotate(a.to_degrees())
            .post_translate(px, py);
        out.draw_pixmap(
            0,
            0,
            sprites[210 + HD_DANGLE_PARTS + i],
            &paint,
            local.post_concat(base),
            None,
        );
    }
    out.draw_pixmap(0, 0, sprites[210 + torso_index], &paint, base, None);
}

pub(super) fn draw(b: &Body, size: u32, accent: u32) -> Option<Pixmap> {
    let mut out = Pixmap::new(size, size)?;
    let sc = size as f32 / 160.;
    let index = key(b);
    let transform = placement(b, index);
    let scaled = transform.post_scale(sc, sc);
    let sprites = SPRITE.get()?;
    if (HD_DANGLE_TORSO..HD_DANGLE_PARTS).contains(&index) {
        draw_hanging(&mut out, b, index, scaled, sprites);
    } else {
        out.draw_pixmap(
            0,
            0,
            sprites[210 + index],
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            scaled,
            None,
        );
    }
    if !b.reduced {
        lights(&mut out, b, index, scaled);
    }
    let (x, y) = head(b);
    props::effects(&mut out, b, x, y, accent);
    if !b.reduced
        && matches!(
            b.pose,
            Bubbles | Music | Hearts | Sleep | Doze | Think | Eat | Tea | Cheer | StarGaze | Wish
        )
    {
        props::paint(&mut out, b, x, y + 18., accent);
    }
    if mirrored(b) {
        for row in out.pixels_mut().chunks_exact_mut(size as usize) {
            row.reverse();
        }
    }
    Some(out)
}

// 在原画坐标内绘制独立光点。胸前金色光环流光、水花、闪光灯与星光按各自轨迹运动。
fn lights(out: &mut Pixmap, b: &Body, index: usize, transform: Transform) {
    let t = b.age;
    let mut dot = |x, y, r, color: u32, opacity: f32| {
        let mut paint = Paint::default();
        for (radius, strength) in [(2.2 * r, 0.24), (r, 1.)] {
            paint.set_color_rgba8(
                (color >> 16) as u8,
                (color >> 8) as u8,
                color as u8,
                (255. * strength * opacity) as u8,
            );
            if let Some(circle) = PathBuilder::from_circle(x, y, radius) {
                out.fill_path(&circle, &paint, FillRule::Winding, transform, None);
            }
        }
    };
    match b.pose {
        Idle if b.walk == 0. && (HD_STAND..HD_CORE).contains(&index) => {
            let a = -0.65 + 2.79 * (1. - (b.clock * b.breath * 1.6).cos());
            dot(216. + 18. * a.cos(), 262. + 18. * a.sin(), 4.0, 0xffef90, 0.95);
        }
        Garden | Splash | Rain | Fish => {
            for i in 0..6 {
                let u = (t * 1.45 + i as f32 / 6.).fract();
                let (x, y) = match b.pose {
                    Garden => (240. + 22. * u, 196. + 52. * u * u),
                    Splash => (205. + 105. * u, 168. - 245. * u + 205. * u * u),
                    Fish => (265. + 22. * (i as f32).sin(), 204. + 88. * u),
                    _ => (25. + 56. * i as f32 - 12. * u, 96. + 195. * u),
                };
                dot(x, y, 2.8, 0x82dcff, (u * std::f32::consts::PI).sin());
            }
        }
        Photo => dot(198., 158., 13., MILK, (1. - (t - 1.5).abs() * 7.).max(0.)),
        Wish | StarGaze => {
            for i in 0..6 {
                let u = (t * 0.44 + i as f32 / 6.).fract();
                dot(320. - 195. * u, 14. + 92. * u, 2.8, 0xffe68b, 1. - u);
            }
        }
        _ => {}
    }
}

#[test]
fn future_catalog() {
    use crate::behavior::POSES;
    let mut sheet = Pixmap::new(8 * 160, 7 * 160).unwrap();
    sheet.fill(Color::from_rgba8(39, 43, 52, 255));
    for (i, pose) in POSES.into_iter().chain([Held, Watch]).enumerate() {
        let mut b = Body {
            future: true,
            dangle: i != 5,
            look: if i == 48 { -1 } else { 1 },
            ..Default::default()
        };
        b.sample(pose);
        b.age = pose.duration() * 0.5;
        for size in [96, 160, 288] {
            let p = super::draw(&b, size, 0xffbf55).unwrap();
            assert!(
                p.pixels().iter().filter(|c| c.alpha() > 150).count() > (size * size / 14) as usize,
                "{pose:?} size={size}"
            );
            assert!(
                p.pixels()
                    .iter()
                    .all(|c| c.red().max(c.green()).max(c.blue()) <= c.alpha()),
                "{pose:?} premul"
            );
            assert_eq!(p.pixels()[0].alpha(), 0, "{pose:?} corner");
            if size == 160 {
                sheet.draw_pixmap(
                    i as i32 % 8 * 160,
                    i as i32 / 8 * 160,
                    p.as_ref(),
                    &Default::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
    }
    // 验证全高清管线：待机母版、高清走动、6 关节拎起与入座过渡。
    let stand_idle = Body {
        future: true,
        ..Default::default()
    };
    assert!((HD_STAND..HD_CORE).contains(&key(&stand_idle)));
    let mut walk = Body {
        future: true,
        walk: 1.,
        clock: 0.3,
        ..Default::default()
    };
    assert!((HD_CORE..HD_CORE + 3).contains(&key(&walk)));
    walk.walk = -1.;
    assert!(mirrored(&walk));
    let dangle_held = Body {
        future: true,
        pose: Held,
        dangle: true,
        ..Default::default()
    };
    assert!((HD_DANGLE_TORSO..HD_DANGLE_PARTS).contains(&key(&dangle_held)));
    let mut sit = Body {
        future: true,
        pose: Read,
        previous: Idle,
        age: 0.05,
        ..Default::default()
    };
    let sit_start = key(&sit);
    sit.age = 0.28;
    assert!(key(&sit) > sit_start);
    if let Some(path) = std::env::var_os("LUMIPET_FUTURE_SHEET") {
        sheet.save_png(path).unwrap();
    }
}

#[test]
fn future_physics_and_reduced_drag() {
    // 1. 摸头下压反馈
    let mut b = Body {
        future: true,
        ..Default::default()
    };
    b.touch();
    for _ in 0..8 {
        b.tick(1. / 60., [0., -0.2], true);
    }
    let m = b
        .motion
        .sample(b.pose, b.clock, b.age, b.breath, 0., b.happy, false);
    assert!(m.sy < 0.995, "headpat should compress vertically: sy={}", m.sy);

    // 2. 拖动换向惯性与松手下落触地回弹
    let mut d = Body {
        future: true,
        ..Default::default()
    };
    d.press = Some((100, 100, 200, 200));
    assert!(d.drag(160, 100, 160).is_some());
    assert_eq!(d.pose, Held);
    d.swing.advance([0.35, 0.], 0.032);
    assert!(d.swing.angles()[0].abs() > 0.01, "drag swing should respond");
    d.release(200, 400, 160, false);
    assert_eq!(d.pose, Fall);
    for _ in 0..30 {
        d.tick(0.016, [0., 0.], false);
        if d.pose == Land {
            break;
        }
    }
    assert_eq!(d.pose, Land);
    for _ in 0..3 {
        d.tick(0.016, [0., 0.], false);
    }
    let land_m = d
        .motion
        .sample(d.pose, d.clock, d.age, d.breath, 0., d.happy, false);
    assert!(land_m.sy < 0.99 || land_m.sx > 1.01, "landing impact should squash");

    // 3. 减少动效模式仍保留实际拖放，但关闭弹簧摆动
    let mut r = Body {
        future: true,
        reduced: true,
        ..Default::default()
    };
    r.press = Some((50, 50, 100, 100));
    assert_eq!(r.drag(90, 70, 160), Some((140, 120)));
    assert_eq!(r.pose, Held);
    r.tick(0.032, [0.5, 0.], false);
    assert_eq!(r.swing.angles(), [0.; 6]);
    r.release(120, 300, 160, false);
    assert_eq!(r.pose, Fall);
}
