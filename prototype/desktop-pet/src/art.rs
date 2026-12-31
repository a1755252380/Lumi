mod future;
#[path = "theater.rs"]
mod theater;
use crate::behavior::{Body, Pose::*};
use tiny_skia::*;
#[path = "props.rs"]
mod props;
include!("rig_bounds.rs");

const MILK: u32 = 0xfffaf0;
const MINT: u32 = 0x3edac1;

// 构建时已校准的帧直接借用可执行文件中的只读数据。
static SPRITE: std::sync::OnceLock<Vec<PixmapRef<'static>>> = std::sync::OnceLock::new();
pub fn prepare() -> Result<(), String> {
    let mut bytes = include_bytes!(concat!(env!("OUT_DIR"), "/maid.rgba")).as_slice();
    let mut frames = Vec::with_capacity(210 + future::COUNT);
    while !bytes.is_empty() {
        let (header, pixels) = bytes.split_at_checked(8).ok_or("动作帧头损坏")?;
        let width = u32::from_le_bytes(header[..4].try_into().unwrap());
        let height = u32::from_le_bytes(header[4..].try_into().unwrap());
        let size = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(4))
            .ok_or("动作尺寸异常")?;
        let (data, rest) = pixels
            .split_at_checked(size as usize)
            .ok_or("动作帧数据缺失")?;
        frames.push(PixmapRef::from_bytes(data, width, height).ok_or("动作数据格式错误")?);
        bytes = rest;
    }
    if frames.len() != 210 + future::COUNT {
        return Err("桌宠图集缺帧".into());
    }
    let _ = SPRITE.set(frames);
    Ok(())
}

// 图集按行编号。0 是母版，28–36 表情与屈膝，37–45 手臂动作与落地，46–54 音乐、呼吸与思考。
fn track(age: f32, keys: &[(f32, usize)], end: usize) -> usize {
    keys.iter()
        .find(|(until, _)| age < *until)
        .map_or(end, |k| k.1)
}
fn seated(p: crate::behavior::Pose) -> bool {
    matches!(p, Read | Eat | Work | Doze | Sleep)
}
fn hanging_expression(age: f32) -> usize {
    track(
        (age - 0.30).rem_euclid(3.1),
        &[
            (0.56, 96),
            (0.73, 97),
            (1.26, 98),
            (1.48, 97),
            (2.1, 96),
            (2.4, 99),
        ],
        96,
    )
}
fn spin_phase(age: f32) -> (usize, bool) {
    if age < 0.22 {
        return (133, false);
    }
    if age >= 2.00 {
        return (136, false);
    }
    const CYCLE: [(usize, bool); 6] = [
        (134, false),
        (135, false),
        (145, false),
        (135, true),
        (134, true),
        (133, false),
    ];
    let step = ((age - 0.22) / 0.105) as usize;
    CYCLE[step % CYCLE.len()]
}
fn frame(b: &Body) -> usize {
    let a = b.age;
    if let Some(i) = theater::daily_frame(b) {
        return i;
    }
    if !b.reduced {
        // 中断时先收起道具再起身，拖放响应始终优先。
        if seated(b.previous) && matches!(b.pose, Idle | Watch | Stretch | Pet | Hearts) && a < 0.24
        {
            return track(a, &[(0.08, 36), (0.16, 35)], 34);
        }
        if matches!(b.pose, Eat | Read | Work | Sleep) && !seated(b.previous) && a < 0.3 {
            return track(a, &[(0.09, 34), (0.19, 35)], 36);
        }
        match b.pose {
            Idle if b.walk != 0. => return [10, 11, 12, 11][(b.clock * 6.) as usize % 4],
            Idle | Watch => {
                let blink = (b.clock * b.breath + 1.2) % 9.1;
                let phase = if blink >= 5.2 { blink - 5.2 } else { blink };
                if phase < 0.20 {
                    return track(phase, &[(0.05, 29), (0.145, 1)], 29);
                }
                if b.pose == Watch && b.look != 0 {
                    return if b.look < 0 { 28 } else { 30 };
                }
                if b.pose == Idle && (7.2..8.55).contains(&blink) {
                    return track(blink, &[(7.53, 49), (7.84, 50), (8.18, 51), (8.36, 50)], 49);
                }
                if b.happy && blink > 2.2 && blink < 3.2 {
                    return 32;
                }
            }
            Pet => {
                return track(
                    a,
                    &[
                        (0.07, 72),
                        (0.13, 73),
                        (0.19, 74),
                        (0.26, 75),
                        (0.34, 76),
                        (0.42, 77),
                        (0.57, 78),
                        (0.86, 79),
                        (0.98, 78),
                        (1.05, 77),
                        (1.12, 76),
                        (1.18, 75),
                        (1.24, 74),
                    ],
                    73,
                );
            }
            Wave if !b.bow => {
                let step = if a < 0.42 {
                    (a * 14.) as usize
                } else if a < 2.36 {
                    [5, 6, 7, 7, 6, 5, 5, 6, 7, 6][((a - 0.42) * 9.) as usize % 10]
                } else {
                    ((3. - a).max(0.) * 9.) as usize
                };
                return 64 + step.min(7);
            }
            Tea | Photo | Flowers | Gift => {
                let base = 80 + 4 * (b.pose as usize - Tea as usize);
                return track(
                    a,
                    &[
                        (0.13, 73),
                        (0.53, base),
                        (0.8, base + 1),
                        (1.16, base + 2),
                        (1.96, base + 3),
                        (2.26, base + 2),
                        (2.48, base + 1),
                        (2.83, base),
                    ],
                    73,
                );
            }
            Wave => return track(a, &[(0.35, 32), (1.9, 33)], 32),
            Doze => {
                return track(
                    a,
                    &[(0.5, 29), (1.10, 13), (1.22, 34), (1.36, 35), (1.55, 36)],
                    14,
                );
            }
            Sleep if b.previous != Doze && a < 0.62 => return 14,
            Wake => return track(a, &[(0.21, 14), (0.35, 36), (0.47, 35), (0.59, 34)], 13),
            Land => return track(a, &[(0.08, 44), (0.22, 63), (0.36, 35), (0.48, 34)], 0),
            Music => {
                return track(
                    a % 3.,
                    &[
                        (0.44, 46),
                        (0.74, 47),
                        (1.05, 16),
                        (1.34, 48),
                        (1.60, 16),
                        (1.92, 47),
                        (2.27, 48),
                        (2.64, 16),
                    ],
                    46,
                );
            }
            Think => {
                return track(
                    a % 3.,
                    &[(0.28, 52), (1.12, 53), (1.85, 17), (2.17, 53), (2.77, 54)],
                    52,
                );
            }
            Bubbles if a > 0.15 && a < 3.25 => return 50,
            Splash if a > 0.18 && a < 2.65 => return 51,
            Held => {
                if b.dangle && a < 0.30 {
                    return track(a, &[(0.06, 55), (0.14, 100), (0.22, 101)], 102);
                }
                if a < 0.24 {
                    return track(a, &[(0.06, 55), (0.14, 56)], 57);
                }
                if b.dangle {
                    return hanging_expression(a);
                }
                if b.tilt > 0.42 {
                    return 60;
                }
                if b.tilt < -0.42 {
                    return 61;
                }
                return track(
                    a % 3.,
                    &[(0.67, 58), (0.96, 59), (1.57, 58), (1.94, 60)],
                    58,
                );
            }
            Fall if b.dangle && b.previous == Held => {
                // 松手时从当前弯腰阶段向下接续，短拖不补播完整悬垂。
                if b.held_age >= 0.30 && a < 0.048 {
                    return hanging_expression(b.held_age);
                }
                if b.held_age >= 0.22 && a < 0.085 {
                    return 102;
                }
                if b.held_age >= 0.14 && a < 0.12 {
                    return 101;
                }
                if b.held_age >= 0.06 && a < 0.145 {
                    return 100;
                }
                return 62;
            }
            Fall if b.dangle => return track(a, &[(0.07, 102), (0.13, 101)], 62),
            Fall => return 62,
            Stretch => {
                return track(
                    a,
                    &[(0.41, 40), (0.69, 41), (1.93, 42), (2.20, 41), (2.5, 40)],
                    0,
                );
            }
            Hearts => return track(a, &[(0.39, 32), (0.6, 33), (2.77, 18), (3.15, 33)], 32),
            Eat => return [22, 22, 23, 6, 6, 24, 24, 24][(a * 4.) as usize % 8],
            Read => return [19, 19, 5, 21, 21, 20, 20, 19][(a * 2.5) as usize % 8],
            Work if a % 5. < 0.16 => return 26,
            Work if a % 12. > 11.2 => return 27,
            Work if a % 3. > 1.5 => return 25,
            Bounce => {
                let u = (a * 1.15).fract();
                return track(u, &[(0.20, 113), (0.45, 114), (0.76, 115)], 116);
            }
            TailWag => return [117, 118, 119, 120][(a * 4.5) as usize % 4],
            Yawn => {
                return track(a, &[(0.55, 121), (1.15, 122), (2.05, 123)], 124);
            }
            StarGaze => {
                return track(a, &[(0.8, 125), (1.8, 126), (2.8, 127), (3.55, 126)], 128);
            }
            Shy => {
                return track(a, &[(0.45, 129), (1.1, 130), (1.85, 131), (2.35, 130)], 132);
            }
            Spin => return spin_phase(a).0,
            Cheer => {
                return track(a % 1.5, &[(0.28, 137), (0.62, 138), (1.08, 139)], 140);
            }
            Butterfly => {
                use crate::behavior::{RUN_END, RUN_START, chase_time};
                if (RUN_START..RUN_END).contains(&a) {
                    let step = ((a - RUN_START) * 16.) as usize;
                    return 162 + step % 8 + if step >= 24 { 8 } else { 0 };
                }
                return track(
                    chase_time(a),
                    &[
                        (0.15, 0),
                        (0.36, 28),
                        (1.04, 150),
                        (1.19, 30),
                        (1.64, 30),
                        (2.09, 152),
                        (2.82, 153),
                        (3.1, 29),
                        (3.72, 30),
                    ],
                    0,
                );
            }
            Sneeze => {
                return track(
                    a,
                    &[
                        (0.18, 0),
                        (0.72, 154),
                        (0.88, 29),
                        (1.28, 155),
                        (1.68, 156),
                        (1.91, 154),
                        (2.55, 157),
                        (2.67, 29),
                    ],
                    0,
                );
            }
            Wish => {
                return track(
                    a,
                    &[
                        (0.22, 0),
                        (0.62, 125),
                        (1.28, 126),
                        (1.52, 127),
                        (2.55, 1),
                        (2.84, 29),
                        (3.65, 18),
                        (3.86, 32),
                    ],
                    0,
                );
            }
            BubbleBall => {
                return track(
                    a,
                    &[
                        (0.14, 0),
                        (0.56, 158),
                        (0.78, 159),
                        (1.04, 160),
                        (1.23, 159),
                        (1.46, 158),
                        (1.68, 159),
                        (1.94, 160),
                        (2.1, 159),
                        (2.48, 158),
                        (2.61, 1),
                        (3.02, 161),
                    ],
                    0,
                );
            }
            Peek => {
                return track(
                    a,
                    &[
                        (0.32, 28),
                        (0.65, 29),
                        (1.48, 30),
                        (1.61, 1),
                        (2.3, 30),
                        (2.7, 29),
                        (3.42, 33),
                    ],
                    0,
                );
            }
            PopUp => {
                return track(
                    a,
                    &[
                        (0.25, 34),
                        (0.55, 1),
                        (1.34, 30),
                        (1.48, 29),
                        (1.85, 32),
                        (2.12, 65),
                        (2.38, 67),
                        (2.65, 65),
                        (3., 67),
                        (3.48, 32),
                        (3.72, 44),
                    ],
                    0,
                );
            }
            Skid => {
                return track(
                    a,
                    &[
                        (0.24, 34),
                        (0.43, 10),
                        (0.62, 11),
                        (0.81, 12),
                        (1., 10),
                        (1.23, 44),
                        (1.52, 35),
                        (1.95, 30),
                        (2.32, 29),
                        (2.7, 32),
                    ],
                    0,
                );
            }
            Bow => {
                return track(
                    a,
                    &[
                        (0.15, 0),
                        (0.51, 146),
                        (0.7, 147),
                        (0.88, 149),
                        (1.51, 148),
                        (1.72, 149),
                        (1.97, 147),
                        (2.15, 146),
                        (2.42, 147),
                        (2.83, 146),
                    ],
                    0,
                );
            }
            Dizzy => return [141, 142, 143, 142, 144][(a * 3.8) as usize % 5],
            _ => {}
        }
    }
    match b.pose {
        Pet => 2,
        Wave => 3,
        Doze => 13,
        Sleep => 4,
        Wake => 14,
        Held if b.dangle => 96,
        Held => 58,
        Fall => 62,
        Tea | Photo | Flowers | Gift => 82 + 4 * (b.pose as usize - Tea as usize),
        Land => 15,
        Eat => 6,
        Read => 5,
        Work => 7,
        Stretch => 8,
        Music => 16,
        Think => 17,
        Hearts => 18,
        Bounce => 115,
        TailWag => 119,
        Yawn => 123,
        StarGaze => 126,
        Shy => 130,
        Spin => 135,
        Cheer => 139,
        Dizzy => 142,
        Butterfly => 152,
        Sneeze => 156,
        Wish => 18,
        BubbleBall => 158,
        Peek => 30,
        PopUp => 67,
        Skid => 44,
        Bow => 147,
        _ => 0,
    }
}
// 在窗口内裁切，避免探头跨进相邻显示器。位移以头部为基准，角度绕头部旋转。
fn stage(b: &Body) -> (f32, f32, f32) {
    if b.reduced {
        return (0., 0., 0.);
    }
    let ramp = |start: f32, end: f32| props::ease((b.age - start) / (end - start));
    match b.pose {
        Peek => {
            let hide = ramp(0., 0.52) - ramp(2.55, 3.28);
            let peek = ramp(0.62, 1.05) - ramp(2.08, 2.44);
            (
                -94. * hide + 43. * peek,
                9. * hide - 10. * peek,
                0.52 * hide - 0.14 * peek,
            )
        }
        PopUp => {
            let dip = ramp(0., 0.54) - ramp(1.42, 1.9);
            let rise = ramp(0.68, 1.04) - ramp(1.42, 1.9);
            (
                9. * rise,
                123. * dip - 44. * rise - 10. * (ramp(1.72, 1.9) - ramp(1.9, 2.18)),
                0.16 * rise,
            )
        }
        Skid => {
            let run = ramp(0.18, 1.06);
            let stop = ramp(0.88, 1.22) - ramp(1.26, 1.72);
            (
                -22. * ramp(0., 0.21) + 52. * run - 30. * ramp(1.24, 2.16),
                -7. * (b.age * 16.).sin().abs() * (ramp(0.2, 0.32) - ramp(0.82, 1.)),
                0.13 * (run - ramp(1., 1.2)) - 0.32 * stop,
            )
        }
        _ => (0., 0., 0.),
    }
}
fn mirrored(b: &Body) -> bool {
    if b.future && b.walk != 0. && b.pose == Idle {
        return b.walk < 0.;
    }
    b.face_left && b.walk == 0. && !matches!(b.pose, Held | Fall | Land)
}
fn anchor(b: &Body) -> (f32, f32) {
    let lift = match b.pose {
        Held if !b.reduced => -3. * props::ease(b.age / 0.19),
        Fall if b.previous == Held && !b.reduced => {
            -3. * props::ease(b.held_age / 0.19) * (1. - props::ease(b.age / 0.15))
        }
        Fall if b.preview && !b.reduced => -3. * (1. - (b.age / 0.5).powi(2)),
        _ => 0.,
    };
    let (dx, dy, _) = stage(b);
    (72. + dx, 54. + lift + dy)
}
pub fn idle_key(b: &Body) -> usize {
    if b.future { future::key(b) } else { frame(b) }
}
pub fn needs_continuous_redraw(b: &Body) -> bool {
    !b.reduced && (b.motion.is_active() || b.walk != 0. || b.near)
}
pub fn head_center(b: &Body) -> (f32, f32) {
    if b.future {
        return future::head(b);
    }
    let (x, y) = anchor(b);
    match frame(b) {
        i @ 146..=209 => theater::placement(b, i).head,
        96..=99 => (45., 91.),
        100..=102 => (50., [54., 66., 78.][frame(b) - 100]),
        56..=61 if b.dangle => (x - 18., y + 5.),
        56..=61 => (x + 19., y + 5.),
        63 => (x, y + 16.),
        4 | 14 => (x - 6., y + 17.),
        5..=7 | 15 | 19..=27 | 36 | 45 => (x, y + 15.),
        35 | 44 => (x, y + 9.),
        10..=12 => (x + 8. + b.walk * 6., y),
        _ => (x, y),
    }
}
pub fn head(b: &Body, x: f32, y: f32) -> bool {
    let (cx, cy) = head_center(b);
    let x = if mirrored(b) { 160. - x } else { x };
    ((x - cx) / 30.).powi(2) + ((y - cy + 10.) / 25.).powi(2) < 1.
}
// 围绕六个局部支点转动刚性部件。躯干最后覆盖根部，鞋、袖口、指尖保持原比例。
fn draw_hanging(out: &mut Pixmap, b: &Body, index: usize, scale: f32, x: f32, y: f32) {
    let sprites = SPRITE.get().expect("角色已加载");
    let paint = PixmapPaint {
        quality: FilterQuality::Bilinear,
        ..Default::default()
    };
    let mut angles = b.swing.angles();
    // 保留轻蹬腿的主动反应，用连续角度替换整帧瞬移。
    let age = if b.pose == Held {
        b.age
    } else {
        b.held_age + b.age
    };
    let cycle = (age - 0.3).rem_euclid(3.1);
    let motion = angles[4].abs().max(angles[5].abs());
    let kick = props::ease((cycle - 2.) / 0.20)
        * props::ease((2.56 - cycle) / 0.24)
        * (1. - props::ease(motion / 0.13));
    angles[4] -= kick * 0.17;
    angles[5] -= kick * 0.27;
    let weight = props::ease((age - 0.29) / 0.115);
    let joints = [
        (86., 143.),
        (105., 138.),
        (138., 108.),
        (154., 108.),
        (219., 114.),
        (238., 99.),
    ];
    for i in [0, 1, 5, 4, 3, 2] {
        let (px, py) = joints[i];
        let a = angles[i].clamp(-0.39, 0.39) * weight;
        let (s, c) = a.sin_cos();
        let transform = Transform::from_row(
            scale * c,
            scale * s,
            -scale * s,
            scale * c,
            x + scale * (px * (1. - c) + py * s),
            y + scale * (py * (1. - c) - px * s),
        );
        let (left, top, _, _) = RIG_CROPS[i];
        out.draw_pixmap(left, top, sprites[107 + i], &paint, transform, None);
    }
    out.draw_pixmap(
        0,
        0,
        sprites[103 + index - 96],
        &paint,
        Transform::from_row(scale, 0., 0., scale, x, y),
        None,
    );
}
pub fn draw(b: &Body, size: u32, accent: u32) -> Option<Pixmap> {
    if SPRITE.get().is_none() {
        prepare().ok()?;
    }
    if b.future {
        return future::draw(b, size, accent);
    }
    let index = frame(b);
    let sprite = &SPRITE.get()?[index];
    let index = if matches!(index, 1 | 28..=30) {
        0
    } else {
        index
    };
    let mut out = Pixmap::new(size, size)?;
    let sc = size as f32 / 160.;
    let (cx, cy) = anchor(b);
    let flip = ((10..=12).contains(&index) && b.walk < 0.)
        || ((56..=61).contains(&index) && b.dangle)
        || (b.pose == Spin && !b.reduced && spin_phase(b.age).1);
    if index >= 146 {
        let placement = theater::placement(b, index);
        if matches!(index, 204 | 205) {
            let (x, y) = placement.balloon_top(index);
            props::balloon_cap(&mut out, x, y);
        }
        out.draw_pixmap(
            0,
            0,
            *sprite,
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            placement.transform(sc),
            None,
        );
    } else {
        // 以每个姿势最后一行鞋底像素为基准，坐姿适当降低头顶。
        // 55–63 为腰侧拎起，64–79 为连续手势，80–95 为道具，96–99 为倒 U 悬垂。
        let foot = match index {
            55..=63 => [407., 407., 397., 385., 385., 376., 374., 380., 386.][index - 55],
            64..=95 | 113..=145 => 309.,
            96..=99 => 470.,
            100..=102 => [610., 610., 550.][index - 100],
            _ => [
                1074., 405., 405., 405., 399., 400., 400., 400., 402., 378., 404., 405., 405.,
                400., 384., 374., 405., 405., 405., 399., 399., 399., 399., 399., 399., 404., 404.,
                404., 408., 408., 408., 407., 407., 407., 382., 382., 384., 409., 409., 409., 406.,
                406., 406., 380., 383., 385., 395., 395., 395., 394., 394., 394., 396., 396., 396.,
            ][index],
        };
        let height = match index {
            4..=7 | 14 | 15 | 19..=27 | 36 => 124.,
            56..=62 => 124.,
            63 => 116.,
            96..=99 => 98.,
            100..=102 => [128., 128., 115.][index - 100],
            34 => 132.,
            35 | 44 => 126.,
            45 => 116.,
            9 => 124.,
            _ => 136.,
        };
        let k = if index == 0 {
            144. / 1100.
        } else {
            height / foot
        };
        let left = if index == 0 {
            cx - 40.
        } else if index >= 113 {
            if flip { cx + 156. * k } else { cx - 156. * k }
        } else if index >= 100 {
            cx - [300., 315., 332.][index - 100] * k
        } else if index >= 96 {
            cx - 356. * k
        } else if index >= 64 {
            cx - [174., 173., 172., 172.][index % 4] * k
        } else if index >= 55 {
            let waist = [212., 175., 158., 158., 158., 155., 165., 205., 205.][index - 55];
            cx + if flip { waist * k } else { -waist * k }
        } else if index >= 46 {
            cx - [221., 205., 206., 224., 205., 186., 224., 207., 190.][index - 46] * k
        } else if index >= 28 {
            cx - 209. * k
        } else if flip {
            cx + 81.
        } else {
            cx - 65.
        };
        let mut top = if (100..=102).contains(&index) {
            cy - [44., 43., 31.][index - 100]
        } else if (96..=99).contains(&index) {
            cy - 14.
        } else {
            cy + 86. - foot * k - if (56..=62).contains(&index) { 8. } else { 0. }
        };

        if b.dangle && !b.reduced {
            // 各中间姿势按腰线对齐。让重量逐渐转移至腰部，弯腰后发梢再落下。
            let phase = match b.pose {
                Held => b.age,
                Fall if b.previous == Held => b.held_age.min((0.38 - b.age * 2.3).max(0.)),
                _ => 0.,
            };
            top += match index {
                100 => 3. - 4. * props::ease((phase - 0.06) / 0.08),
                101 => -1. + 5. * props::ease((phase - 0.14) / 0.08),
                102 => -2. + 7. * props::ease((phase - 0.22) / 0.08),
                96..=99 => -3. * (1. - props::ease((phase - 0.30) / 0.11)),
                _ => 0.,
            };
        }
        let k = k * sc
            / match index {
                0 => 0.25,
                64..=95 | 113..=145 => 0.66,
                96..=102 => 0.4,
                _ => 0.5,
            };
        if (96..=99).contains(&index) && !b.reduced {
            draw_hanging(&mut out, b, index, k, left * sc, top * sc);
        } else {
            let base_transform =
                Transform::from_row(if flip { -k } else { k }, 0., 0., k, left * sc, top * sc);
            let transform = if matches!(b.pose, Peek | PopUp | Skid) {
                let (s, c) = stage(b).2.sin_cos();
                base_transform
                    .post_translate(-cx * sc, -cy * sc)
                    .post_concat(Transform::from_row(c, s, -s, c, cx * sc, cy * sc))
            } else if (100..=102).contains(&index) || b.reduced {
                base_transform
            } else {
                let deform = b.motion.sample(
                    b.pose,
                    b.clock,
                    b.age,
                    b.breath,
                    b.walk,
                    b.happy || b.emotion_warmth > 0.25,
                    b.reduced,
                );
                let pivot_x = cx * sc;
                let pivot_y = (cy + 86. - if (56..=62).contains(&index) { 8. } else { 0. }) * sc;
                let (s, c) = deform.angle.sin_cos();
                let post = Transform::from_row(
                    deform.sx * c,
                    deform.sx * s,
                    -deform.sy * s,
                    deform.sy * c,
                    pivot_x + deform.dx * sc,
                    pivot_y + deform.dy * sc,
                );
                base_transform
                    .post_translate(-pivot_x, -pivot_y)
                    .post_concat(post)
            };
            out.draw_pixmap(
                0,
                0,
                *sprite,
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                transform,
                None,
            );
        }
    }
    if !b.reduced || b.zones {
        props::effects(&mut out, b, cx, cy, accent);
        if !b.reduced {
            props::paint(&mut out, b, cx, cy + 20., accent);
        }
    }
    if mirrored(b) {
        for row in out.pixels_mut().chunks_exact_mut(size as usize) {
            row.reverse();
        }
    }
    Some(out)
}
#[test]
fn alpha_and_hit() {
    let b = Body::default();
    let p = draw(&b, 160, MINT).unwrap();
    assert_eq!(p.pixel(0, 0).unwrap().alpha(), 0);
    assert_eq!(p.pixel(80, 75).unwrap().alpha(), 255);
    assert!(head(&b, 72., 42.));
    assert!(!head(&b, 80., 120.));
}
#[test]
fn every_pose_renders_at_all_scales() {
    use crate::behavior::POSES;
    for pose in POSES {
        let mut body = Body::default();
        body.sample(pose);
        body.tick(0.25, [0.; 2], false);
        for n in [96, 144, 192, 288] {
            let p = draw(&body, n, MINT).unwrap();
            assert_eq!(p.pixel(0, 0).unwrap().alpha(), 0);
            assert!(p.data().iter().any(|v| *v != 0));
        }
    }
}

#[test]
fn hearts_keep_the_maid_visible() {
    let mut b = Body::default();
    b.sample(Hearts);
    b.tick(1.12, [0.; 2], false);
    let with_hearts = draw(&b, 160, MINT).unwrap();
    assert_eq!(frame(&b), 18);
    assert!(with_hearts.pixel(72, 58).unwrap().alpha() > 240);
}
#[test]
fn action_sheet() {
    let mut sheet = Pixmap::new(960, 480).unwrap();
    sheet.fill(Color::from_rgba8(235, 244, 250, 255));
    for (i, pose) in [
        Idle, Pet, Wave, Doze, Sleep, Wake, Read, Eat, Work, Held, Land, Stretch, Music, Think,
        Hearts, Bubbles, Splash, Watch,
    ]
    .into_iter()
    .enumerate()
    {
        {
            let time = pose.duration().min(2.2) * 0.5;
            let mut b = Body::default();
            b.sample(pose);
            b.tick(time, [0.; 2], false);
            let p = draw(&b, 160, 0xffbf55).unwrap();
            sheet.draw_pixmap(
                (i % 6) as i32 * 160,
                (i / 6) as i32 * 160,
                p.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(path) = std::env::var_os("LUMIPET_SHEET") {
        sheet.save_png(path).unwrap();
    }
}

#[test]
fn routines_have_distinct_frames_and_keep_their_anchor() {
    for pose in [Read, Eat, Work] {
        let mut b = Body::default();
        b.sample(pose);
        let mut seen = std::collections::HashSet::new();
        for i in 0..120 {
            b.age = i as f32 / 10.;
            seen.insert(frame(&b));
            assert!(head(&b, 72., 60.));
        }
        assert!(seen.len() >= 4);
        b.reduced = true;
        let first = frame(&b);
        b.age = 0.1;
        assert_eq!(frame(&b), first);
    }
}

#[test]
fn eyes_only_change_the_face() {
    prepare().unwrap();
    let frames = SPRITE.get().unwrap();
    for i in [1, 28, 29, 30] {
        assert_ne!(frames[0].data(), frames[i].data());
        let offset = frames[0].width() as usize * 4 * 116;
        assert_eq!(&frames[0].data()[offset..], &frames[i].data()[offset..]);
    }
}
#[test]
fn p8_preview() {
    let Some(dir) = std::env::var_os("LUMIPET_PREVIEW") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut strip = Pixmap::new(1152, 288).unwrap();
    strip.fill(Color::from_rgba8(227, 239, 253, 255));
    for (i, look) in [0, -1, 1, 0].into_iter().enumerate() {
        let b = Body {
            pose: Watch,
            look,
            clock: if i == 3 { 4.08 } else { 0. },
            ..Body::default()
        };
        let p = draw(&b, 288, 0xffbd69).unwrap();
        strip.draw_pixmap(
            i as i32 * 288,
            0,
            p.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    strip.save_png(dir.join("gaze.png")).unwrap();
    let file = std::fs::File::create(dir.join("motion.gif")).unwrap();
    let mut encoder = gif::Encoder::new(file, 576, 384, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for step in 0..120 {
        let mut canvas = Pixmap::new(576, 384).unwrap();
        canvas.fill(Color::from_rgba8(232, 243, 255, 255));
        let t = step as f32 * 0.05;
        for (i, pose) in [Wave, Pet, Stretch, Read, Eat, Doze]
            .into_iter()
            .enumerate()
        {
            let mut b = Body::default();
            b.sample(pose);
            b.age = t;
            b.clock = t;
            if pose == Doze {
                if t > 4.75 {
                    b.previous = Sleep;
                    b.pose = Wake;
                    b.age = t - 4.75;
                } else if t > 2.1 {
                    b.previous = Doze;
                    b.pose = Sleep;
                    b.age = t - 2.1;
                }
            } else if t > pose.duration() {
                b.age = t % (pose.duration() + 0.55);
                if b.age >= pose.duration() {
                    b.pose = Idle;
                }
            }
            let p = draw(&b, 192, 0xffaf42).unwrap();
            canvas.draw_pixmap(
                (i % 3) as i32 * 192,
                (i / 3) as i32 * 192,
                p.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let mut frame = gif::Frame::from_rgba_speed(576, 384, canvas.data_mut(), 20);
        frame.delay = 5;
        encoder.write_frame(&frame).unwrap();
    }
}

#[test]
fn eight_hours_of_simulated_interactions() {
    use crate::life::Life;
    let mut b = Body::default();
    let mut life = Life::new();
    let mut sleep = 0;
    let mut wake = 0;
    let mut drops = 0;
    let dt = 1. / 30.;
    for step in 0..(8 * 3600 * 30) {
        let cycle = step % (300 * 30);
        let idle = (cycle as f32 / 30. - 170.).max(0.);
        match cycle {
            300 => b.touch(),
            900 => b.down(100, 100, 0, 0),
            908 => {
                b.drag(120, 130, 160);
            }
            913 => b.release(30, 1000, 160, false),
            _ => {}
        }
        let last = b.pose;
        life.update(&mut b, dt, idle);
        b.tick(dt, [0.; 2], false);
        let f = frame(&b);
        assert!((f < 103 || (113..210).contains(&f)) && b.age.is_finite() && b.clock.is_finite());
        if b.pose != last {
            match b.pose {
                Sleep => sleep += 1,
                Wake => wake += 1,
                Land => drops += 1,
                _ => {}
            }
        }
    }
    assert_eq!((sleep, wake, drops), (96, 95, 96));
    assert!(b.press.is_none() && !b.dragging);
}
#[test]
fn gesture_order_and_reduced_motion() {
    for (pose, expected) in [
        (Land, vec![44, 63, 35, 34, 0]),
        (
            Pet,
            vec![72, 73, 74, 75, 76, 77, 78, 79, 78, 77, 76, 75, 74, 73],
        ),
        (Stretch, vec![40, 41, 42, 41, 40, 0]),
    ] {
        let mut b = Body::default();
        b.sample(pose);
        let mut actual = vec![];
        for t in 0..(pose.duration() * 100.) as usize {
            b.age = t as f32 / 100.;
            actual.push(frame(&b));
            assert_eq!(anchor(&b), (72., 54.));
        }
        actual.dedup();
        assert_eq!(expected, actual);
        b.reduced = true;
        let end = frame(&b);
        b.age = 0.;
        assert_eq!(end, frame(&b));
    }
}
#[test]
fn no_missing_frames_at_supported_sizes() {
    use crate::behavior::POSES;
    let mut visited = std::collections::HashSet::new();
    for n in [96, 144, 160, 192, 240, 288] {
        for pose in POSES {
            let mut b = Body::default();
            b.sample(pose);
            for i in 0..180 {
                b.clock = i as f32 * 0.075;
                b.age = b.clock;
                if pose == Idle && i > 150 {
                    b.walk = if i < 165 { 1. } else { -1. };
                }
                if pose == Watch {
                    b.look = if i < 90 { -1 } else { 1 };
                }
                let key = (n, frame(&b), b.walk < 0.);
                if !visited.insert(key) {
                    continue;
                }
                let p = draw(&b, n, 0xffbf55).unwrap();
                let (x, y) = head_center(&b);
                assert!(
                    p.pixel(
                        (x * n as f32 / 160.) as u32,
                        ((y - 10.) * n as f32 / 160.) as u32
                    )
                    .unwrap()
                    .alpha()
                        > 128,
                    "{key:?}"
                );
                assert_eq!(p.pixel(0, 0).unwrap().alpha(), 0);
            }
        }
    }
}

#[test]
fn lift_and_daily_storyboard() {
    let Some(dir) = std::env::var_os("LUMIPET_PREVIEW") else {
        return;
    };
    let dir = std::path::PathBuf::from(dir);
    let mut sheet = Pixmap::new(1120, 960).unwrap();
    sheet.fill(Color::from_rgba8(231, 241, 255, 255));
    for (i, pose) in [Held, Held, Tea, Photo, Flowers, Gift]
        .into_iter()
        .enumerate()
    {
        for (j, t) in [0.02, 0.1, 0.18, 0.25, 0.55, 1.4, 2.5]
            .into_iter()
            .enumerate()
        {
            let b = Body {
                pose,
                dangle: i == 0,
                age: t,
                clock: t,
                ..Body::default()
            };
            let p = draw(&b, 160, 0xffab52).unwrap();
            sheet.draw_pixmap(
                j as i32 * 160,
                i as i32 * 160,
                p.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    sheet.save_png(dir.join("lift.png")).unwrap();
    let file = std::fs::File::create(dir.join("lift.gif")).unwrap();
    let mut encoder = gif::Encoder::new(file, 480, 240, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for step in 0..100 {
        let mut canvas = Pixmap::new(480, 240).unwrap();
        canvas.fill(Color::from_rgba8(232, 243, 255, 255));
        let t = step as f32 * 0.04;
        for i in 0..2 {
            let (pose, age) = if t < 0.36 {
                (Idle, t)
            } else if t < 2.64 {
                (Held, t - 0.36)
            } else if t < 2.84 {
                (Fall, t - 2.64)
            } else if t < 3.39 {
                (Land, t - 2.84)
            } else {
                (Idle, t - 3.39)
            };
            let b = Body {
                pose,
                dangle: i == 0,
                age,
                clock: t,
                ..Body::default()
            };
            let p = draw(&b, 208, 0xffab52).unwrap();
            let y = match pose {
                Held => 32. * (1. - (age / 0.2).min(1.)),
                Fall => 32. * (age / 0.2).powi(2),
                _ => 32.,
            };
            canvas.draw_pixmap(
                16 + i * 240,
                y as i32,
                p.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
        let mut frame = gif::Frame::from_rgba_speed(480, 240, canvas.data_mut(), 16);
        frame.delay = 4;
        encoder.write_frame(&frame).unwrap();
    }
}

#[test]
fn both_lift_styles_are_reachable_and_land() {
    for dangle in [true, false] {
        let mut b = Body {
            dangle,
            ..Body::default()
        };
        b.down(70, 70, 0, 0);
        b.drag(80, 70, 160);
        let mut keys = Vec::new();
        for _ in 0..90 {
            b.tick(1. / 30., [0.; 2], false);
            keys.push(frame(&b));
        }
        if dangle {
            assert!(keys.starts_with(&[55, 100]));
            assert!(keys.contains(&102) && keys.contains(&96) && keys.contains(&99));
        } else {
            assert!(keys.contains(&58) && keys.contains(&59) && !keys.contains(&96));
        }
        b.release(0, 1000, 160, false);
        for _ in 0..40 {
            b.tick(1. / 30., [0.; 2], false);
        }
        assert_eq!(b.pose, Idle);
        assert_eq!(b.y, 32.);
    }
}

#[test]
fn swing_sheet() {
    let mut sheet = Pixmap::new(1152, 864).unwrap();
    sheet.fill(Color::from_rgba8(246, 223, 212, 255));
    for (i, [vx, vy]) in [[0., 0.], [7., 0.], [-7., 0.], [0., 6.]]
        .into_iter()
        .enumerate()
    {
        let mut b = Body {
            pose: Held,
            ..Body::default()
        };
        for _ in 0..20 {
            b.swing.advance([vx / 60., vy / 60.], 1. / 60.);
        }
        for (j, a) in [0.64, 1.35, 2.63].into_iter().enumerate() {
            b.age = a;
            let p = draw(&b, 288, 0xffbf55).unwrap();
            assert!(p.pixel(144, 116).unwrap().alpha() > 240);
            sheet.draw_pixmap(
                i as i32 * 288,
                j as i32 * 288,
                p.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(dir) = std::env::var_os("LUMIPET_PREVIEW") {
        sheet
            .save_png(std::path::PathBuf::from(dir).join("swing.png"))
            .unwrap();
    }
}

#[test]
fn release_keeps_expression_and_skips_unreached_poses() {
    for age in [0.04, 0.12, 0.20, 0.28, 0.5, 1.27, 2.51] {
        let mut b = Body {
            pose: Held,
            dragging: true,
            age,
            ..Body::default()
        };
        let last = frame(&b);
        b.release(0, 300, 160, false);
        if age >= 0.30 {
            assert_eq!(frame(&b), last);
        }
        for _ in 0..13 {
            b.tick(0.016, [0.; 2], false);
            if age < 0.30 {
                assert!(!(96..=99).contains(&frame(&b)));
            }
            if age < 0.14 {
                assert!(!matches!(frame(&b), 101 | 102));
            }
        }
        assert_eq!(b.pose, Land);
    }
}

#[test]
fn waist_stays_fixed_when_limbs_move() {
    let mut b = Body {
        pose: Held,
        age: 0.5,
        ..Body::default()
    };
    for n in [96, 160, 288] {
        b.swing = Default::default();
        let rest = draw(&b, n, 0).unwrap();
        for _ in 0..16 {
            b.swing.advance([0.12, 0.], 0.016);
        }
        let moving = draw(&b, n, 0).unwrap();
        assert_ne!(rest.data(), moving.data());
        for y in n * 29 / 100..n * 45 / 100 {
            for x in n * 43 / 100..n * 68 / 100 {
                assert_eq!(rest.pixel(x, y), moving.pixel(x, y));
            }
        }
        b.reduced = true;
        let off = draw(&b, n, 0).unwrap();
        b.swing = Default::default();
        assert_eq!(off.data(), draw(&b, n, 0).unwrap().data());
        b.reduced = false;
    }
}

#[test]
fn drag_demo() {
    let Some(dir) = std::env::var_os("LUMIPET_PREVIEW") else {
        return;
    };
    let file = std::fs::File::create(std::path::PathBuf::from(dir).join("inertia.gif")).unwrap();
    let mut encoder = gif::Encoder::new(file, 560, 304, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    let mut b = Body::default();
    let mut prev = [12., 50.];
    for step in 0..300 {
        let t = step as f32 * 0.02;
        let curve = |start: f32, width: f32| props::ease((t - start) / width);
        let x = 12. + 296. * curve(0.65, 0.55) - 284. * curve(1.87, 0.32) + 144. * curve(2.95, 0.6);
        let y = 50. - 42. * curve(0.25, 0.32) + 52. * curve(3.08, 0.35) - 52. * curve(3.85, 0.22);
        if step == 12 {
            b.down(0, 0, 0, 0);
            b.drag(10, 0, 240);
        }
        if step == 240 {
            b.release(0, 1000, 240, false);
        }
        if b.dragging {
            b.swing
                .advance([(x - prev[0]) / 240., (y - prev[1]) / 240.], 0.02);
        }
        prev = [x, y];
        b.tick(0.02, [0.; 2], false);
        let p = draw(&b, 240, 0xffbf55).unwrap();
        let mut canvas = Pixmap::new(560, 304).unwrap();
        canvas.fill(Color::from_rgba8(226, 241, 255, 255));
        canvas.draw_pixmap(
            x.round() as i32,
            (y + b.y).round() as i32,
            p.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
        let mut f = gif::Frame::from_rgba_speed(560, 304, canvas.data_mut(), 20);
        f.delay = 2;
        encoder.write_frame(&f).unwrap();
    }
}

#[test]
fn chase_uses_every_running_frame() {
    let mut seen = [false; 16];
    let mut b = Body {
        pose: Butterfly,
        ..Body::default()
    };
    for i in 0..32 {
        b.age = crate::behavior::RUN_START + (i as f32 + 0.5) / 16.;
        seen[frame(&b) - 162] = true;
    }
    assert!(seen.into_iter().all(|v| v));
}
#[test]
fn acting_preview() {
    for (pose, first) in [
        (Bow, 146),
        (Butterfly, 150),
        (Sneeze, 154),
        (BubbleBall, 158),
    ] {
        let mut b = Body {
            pose,
            ..Body::default()
        };
        let mut seen = [false; 4];
        for step in 0..(pose.duration() * 60.) as usize {
            b.age = step as f32 / 60.;
            let i = frame(&b);
            if i >= 146 {
                if i >= 162 {
                    seen[1] = true;
                } else {
                    seen[i - first] = true;
                }
                let (x, y) = head_center(&b);
                assert!(head(&b, x, y));
                if pose == Bow {
                    let rendered = draw(&b, 160, MINT).unwrap();
                    let foot = rendered
                        .pixels()
                        .as_chunks::<160>()
                        .0
                        .iter()
                        .rposition(|row| row.iter().any(|px| px.alpha() > 128))
                        .unwrap();
                    assert!(foot.abs_diff(140) <= 2, "frame {i} foot {foot}");
                }
            }
        }
        assert!(seen.into_iter().all(|v| v));
    }
    for age in crate::motion::CONTACTS {
        let b = Body {
            pose: BubbleBall,
            age,
            ..Body::default()
        };
        assert_eq!(frame(&b), 160);
        let (x, y, squash) = theater::bubble(age);
        assert_eq!(squash, 1.);
        let sprite = theater::placement(&b, 160);
        let mut surface = Pixmap::new(160, 160).unwrap();
        prepare().unwrap();
        surface.draw_pixmap(
            0,
            0,
            SPRITE.get().unwrap()[160],
            &PixmapPaint::default(),
            sprite.transform(1.),
            None,
        );
        let bottom = (y + 6.) as u32;
        assert!(
            (bottom - 2..=bottom + 2)
                .any(|row| surface.pixel(x as u32, row).unwrap().alpha() > 128),
            "bubble missed at {age}"
        );
    }
    export_theater([Bow, Butterfly, Sneeze, BubbleBall], "acting", false);
}
#[test]
fn daily_actions_cover_each_frame_and_mirror_props() {
    for (row, pose) in [Sweep, Wipe, Garden, Cuddle, Fish, Rain, Balloon, Scout]
        .into_iter()
        .enumerate()
    {
        let mut b = Body {
            pose,
            ..Default::default()
        };
        let mut seen = [false; 4];
        for step in 0..(pose.duration() * 30.) as usize {
            b.age = step as f32 / 30.;
            let index = frame(&b);
            if index == 0 {
                continue;
            }
            let cell = index - (178 + row * 4);
            if seen[cell] {
                continue;
            }
            seen[cell] = true;
            let (x, y) = head_center(&b);
            let a = draw(&b, 160, MINT).unwrap();
            assert!(a.pixel(x as u32, y as u32).unwrap().alpha() > 128);
            b.face_left = true;
            assert!(head(&b, 160. - x, y));
            let mirrored = draw(&b, 160, MINT).unwrap();
            assert!(
                a.pixels()
                    .as_chunks::<160>()
                    .0
                    .iter()
                    .zip(mirrored.pixels().as_chunks::<160>().0.iter())
                    .all(|(l, r)| l.iter().eq(r.iter().rev()))
            );
            b.face_left = false;
        }
        assert_eq!(seen, [true; 4], "{pose:?}");
        b.age = 0.;
        b.tick(pose.duration() + 0.01, [0.; 2], false);
        assert_eq!(b.pose, Idle);
    }
}
#[test]
fn home_preview() {
    export_theater([Sweep, Wipe, Garden, Cuddle], "home", false);
}
#[test]
fn outdoors_preview() {
    export_theater([Fish, Rain, Balloon, Scout], "outdoors", false);
}
#[test]
fn theater_preview() {
    export_theater([Butterfly, Sneeze, Wish, BubbleBall], "theater", false);
}
#[test]
fn edge_preview() {
    for pose in [Peek, PopUp, Skid, Bow, Wave, Gift, Butterfly] {
        let mut b = Body {
            pose,
            age: 1.1,
            ..Default::default()
        };
        let right = draw(&b, 160, MINT).unwrap();
        let (x, y) = head_center(&b);
        b.face_left = true;
        assert!(head(&b, 160. - x, y));
        let left = draw(&b, 160, MINT).unwrap();
        for (a, b) in right
            .pixels()
            .as_chunks::<160>()
            .0
            .iter()
            .zip(left.pixels().as_chunks::<160>().0.iter())
        {
            assert!(a.iter().eq(b.iter().rev()));
        }
    }
    export_theater([Peek, PopUp, Skid, Bow], "edge", true);
}
#[cfg(test)]
fn export_theater(poses: [crate::Pose; 4], name: &str, paired: bool) {
    for pose in poses {
        let mut b = Body::default();
        b.sample(pose);
        b.reduced = true;
        let still = draw(&b, 160, MINT).unwrap();
        b.age = pose.duration() * 0.5;
        assert_eq!(still.data(), draw(&b, 160, MINT).unwrap().data());
        b.tick(pose.duration(), [0.; 2], false);
        assert_eq!(b.pose, Idle);
    }
    let Some(dir) = std::env::var_os("LUMIPET_PREVIEW") else {
        return;
    };
    let file =
        std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.gif"))).unwrap();
    let width = if paired { 800 } else { 400 };
    let mut encoder = gif::Encoder::new(file, width, 400, &[]).unwrap();
    encoder.set_repeat(gif::Repeat::Infinite).unwrap();
    for step in 0..if paired {
        84
    } else if matches!(name, "home" | "outdoors") {
        104
    } else {
        115
    } {
        let t = step as f32 * 0.05;
        let mut canvas = Pixmap::new(width.into(), 400).unwrap();
        canvas.fill(Color::from_rgba8(232, 243, 255, 255));
        for (i, pose) in poses.into_iter().enumerate() {
            for side in 0..=usize::from(paired) {
                let b = Body {
                    face_left: side == 1,
                    pose: if t < pose.duration() { pose } else { Idle },
                    age: t,
                    clock: t,
                    ..Body::default()
                };
                let p = draw(&b, 200, 0xffaf48).unwrap();
                canvas.draw_pixmap(
                    ((i % 2 * (1 + usize::from(paired)) + side) * 200) as i32,
                    (i / 2 * 200) as i32,
                    p.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
            }
        }
        if [18, 28, 56, 72].contains(&step)
            || (name == "acting" && [17, 35, 39, 49].contains(&step))
        {
            canvas
                .save_png(std::path::Path::new(&dir).join(format!(
                    "{}-{step}.png",
                    if name == "theater" { "scene" } else { name }
                )))
                .unwrap();
        }
        let mut frame = gif::Frame::from_rgba_speed(width, 400, canvas.data_mut(), 16);
        frame.delay = 5;
        encoder.write_frame(&frame).unwrap();
    }
}
