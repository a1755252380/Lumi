use crate::behavior::{Body, Pose::*};
use tiny_skia::*;
#[path = "props.rs"]
mod props;

const MILK: u32 = 0xfffaf0;
const MINT: u32 = 0x3edac1;

// 缩小前先分级采样，避免蕾丝与发丝在小尺寸下闪烁。
static SPRITE: std::sync::OnceLock<Vec<Pixmap>> = std::sync::OnceLock::new();
pub fn prepare() -> Result<(), String> {
    let mut image =
        Pixmap::decode_png(include_bytes!("../assets/whale.png")).map_err(|e| e.to_string())?;
    for _ in 0..2 {
        let mut next =
            Pixmap::new(image.width().div_ceil(2), image.height() / 2).ok_or("立绘缩放失败")?;
        next.draw_pixmap(
            0,
            0,
            image.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            Transform::from_scale(0.5, 0.5),
            None,
        );
        image = next;
    }
    let mut frames = vec![image];
    for bytes in [
        include_bytes!("../assets/poses.png").as_slice(),
        include_bytes!("../assets/motion.png").as_slice(),
        include_bytes!("../assets/routines.png").as_slice(),
    ] {
        let atlas = Pixmap::decode_png(bytes).map_err(|e| e.to_string())?;
        if (atlas.width(), atlas.height()) != (1254, 1254) {
            return Err("动作图集尺寸异常".into());
        }
        for i in 0..9 {
            let rect = IntRect::from_xywh(i % 3 * 418, i / 3 * 418, 418, 411).unwrap();
            let mut cell = atlas.clone_rect(rect).ok_or("动作图集缺帧")?;
            // 消除透明背景中的低透明度噪点，避免透明区域截获点击。
            for rgba in cell.data_mut().as_chunks_mut::<4>().0 {
                if rgba[3] < 32 {
                    rgba.fill(0);
                }
            }
            let mut small = Pixmap::new(209, 209).ok_or("动作缩放失败")?;
            small.draw_pixmap(
                0,
                0,
                cell.as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_scale(0.5, 0.5),
                None,
            );
            frames.push(small);
        }
    }
    let _ = SPRITE.set(frames);
    Ok(())
}

// 0 为原画，1–9、10–18、19–27 分别是三张图集的行优先索引。
fn frame(b: &Body) -> usize {
    let a = b.age;
    match b.pose {
        Idle if b.walk != 0. && !b.reduced => [10, 11, 12, 11][(b.clock * 6.) as usize % 4],
        Idle | Watch if !b.reduced && (b.clock + 1.2) % 4.3 < 0.14 => 1,
        Pet => 2,
        Wave if b.bow => 1,
        Wave => 3,
        Doze if a < 1.4 => 13,
        Doze => 14,
        Sleep => 4,
        Wake if a < 0.32 => 14,
        Wake => 13,
        Held | Fall => 9,
        Land => 15,
        Eat if !b.reduced => [22, 22, 23, 6, 6, 24, 24, 24][(a * 4.) as usize % 8],
        Read if !b.reduced => [19, 19, 5, 21, 21, 20, 20, 19][(a * 2.5) as usize % 8],
        Work if !b.reduced && a % 5.0 < 0.16 => 26,
        Work if !b.reduced && a % 12.0 > 11.2 => 27,
        Work if !b.reduced && a % 3.0 > 1.5 => 25,
        Eat => 6,
        Read => 5,
        Work => 7,
        Stretch => 8,
        Music => 16,
        Think => 17,
        Hearts => 18,
        _ => 0,
    }
}
// 以鞋底为锚点，角色和头部命中区共享位移。
fn anchor(b: &Body) -> (f32, f32) {
    let a = b.age;
    let t = b.clock;
    if b.reduced {
        return (72., 54.);
    }
    let dx = match b.pose {
        Watch => b.gaze[0] * 4.,
        Held => {
            if b.preview {
                7. * (a * 6.).sin()
            } else {
                b.tilt * 8.
            }
        }
        Pet => 4. * (a * 6.).sin(),
        Wave => 3. * (a * 8.).sin(),
        _ => 0.,
    };
    let dy = match b.pose {
        Held => -5.,
        Fall if b.preview => -5. + 5. * (a / 0.5).powi(2),
        Land => 4. * (a * 7.).sin() * (-a * 4.).exp(),
        Wave if b.bow => 5. * (a * 3.).sin().abs(),
        Doze => 3. * (t * 2.).sin(),
        Sleep => 0.5 * (t * 1.6).sin(),
        Music => -3. * (a * 6.).sin().abs(),
        Wake => 5. * (1. - a * 2.).max(0.),
        Eat => 1.5 * props::bite(a),
        Stretch => -2. * props::amount(b),
        Pet => -2. * (a * 7.).sin().abs(),
        Watch => b.gaze[1] * 3.,
        _ => (t * 2.4 * b.breath).sin(),
    };
    (
        72. + dx,
        54. + dy - b.walk.abs() * 3. * (t * 7.).sin().abs(),
    )
}
// 待机只在整像素位置或眨眼帧变化时提交分层窗口。
pub fn idle_key(b: &Body, n: i32) -> (usize, i32) {
    (frame(b), (anchor(b).1 * n as f32 / 160.).round() as i32)
}
pub fn head_center(b: &Body) -> (f32, f32) {
    let (x, y) = anchor(b);
    match frame(b) {
        4 | 14 => (x - 6., y + 17.),
        5..=7 | 15 | 19..=27 => (x, y + 15.),
        10..=12 => (x + 8. + b.walk * 6., y),
        _ => (x, y),
    }
}
pub fn head(b: &Body, x: f32, y: f32) -> bool {
    let (cx, cy) = head_center(b);
    ((x - cx) / 30.).powi(2) + ((y - cy + 10.) / 25.).powi(2) < 1.
}
pub fn draw(b: &Body, size: u32, accent: u32) -> Option<Pixmap> {
    if SPRITE.get().is_none() {
        prepare().ok()?;
    }
    let index = frame(b);
    let sprite = &SPRITE.get()?[index];
    let mut out = Pixmap::new(size, size)?;
    let sc = size as f32 / 160.;
    let (cx, mut cy) = anchor(b);
    if b.pose == Idle && b.walk == 0. {
        cy = idle_key(b, size as i32).1 as f32 / sc;
    }
    let flip = (10..=12).contains(&index) && b.walk < 0.;
    // 以每个姿势最后一行鞋底像素为基准，坐姿适当降低头顶。
    let foot = [
        1074., 405., 405., 405., 399., 400., 400., 400., 402., 378., 404., 405., 405., 400., 384.,
        374., 405., 405., 405., 399., 399., 399., 399., 399., 399., 404., 404., 404.,
    ][index];
    let height = match index {
        4..=7 | 14 | 15 | 19..=27 => 124.,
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
    } else if flip {
        cx + 81.
    } else {
        cx - 65.
    };
    let top = cy + 86. - foot * k - if index == 9 { 7. } else { 0. };
    let k = k * sc * if index == 0 { 4. } else { 2. };
    out.draw_pixmap(
        0,
        0,
        sprite.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..Default::default()
        },
        Transform::from_row(if flip { -k } else { k }, 0., 0., k, left * sc, top * sc),
        None,
    );
    if !b.reduced || b.zones {
        props::effects(&mut out, b, cx, cy, accent);
        if !b.reduced {
            props::paint(&mut out, b, cx, cy + 20., accent);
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
