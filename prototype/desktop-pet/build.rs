//! 编译期间校准眼部和鞋底，运行时直接引用预乘 RGBA，省去逐张解码与拷贝。
use std::{io::Write, path::PathBuf};
use tiny_skia::*;
include!("src/rig_bounds.rs");

fn main() -> Result<(), String> {
    println!("cargo:rerun-if-changed=pets/大肥鱼");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/rig_bounds.rs");
    let mut image = Pixmap::decode_png(include_bytes!("pets/大肥鱼/reference/whale.png"))
        .map_err(|e| e.to_string())?;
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
        include_bytes!("pets/大肥鱼/actions/poses.png").as_slice(),
        include_bytes!("pets/大肥鱼/actions/motion.png").as_slice(),
        include_bytes!("pets/大肥鱼/actions/routines.png").as_slice(),
        include_bytes!("pets/大肥鱼/expressions/expressions.png").as_slice(),
        include_bytes!("pets/大肥鱼/actions/gestures.png").as_slice(),
        include_bytes!("pets/大肥鱼/actions/acting.png").as_slice(),
        include_bytes!("pets/大肥鱼/actions/drag/lift.png").as_slice(),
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
    for (bytes, cols) in [
        (
            include_bytes!("pets/大肥鱼/actions/reactions.png").as_slice(),
            4,
        ),
        (
            include_bytes!("pets/大肥鱼/actions/daily.png").as_slice(),
            4,
        ),
        (
            include_bytes!("pets/大肥鱼/actions/drag/dangle.png").as_slice(),
            2,
        ),
        (
            include_bytes!("pets/大肥鱼/actions/drag/bend.png").as_slice(),
            2,
        ),
    ] {
        let atlas = Pixmap::decode_png(bytes).map_err(|e| e.to_string())?;
        let (w, h) = (atlas.width(), atlas.height());
        for row in 0..cols {
            for col in 0..cols {
                if frames.len() == 103 {
                    break;
                }
                let x = col * w / cols;
                let y = row * h / cols;
                let rect = IntRect::from_xywh(
                    x as i32,
                    y as i32,
                    (col + 1) * w / cols - x,
                    (row + 1) * h / cols - y,
                )
                .unwrap();
                let mut cell = atlas.clone_rect(rect).ok_or("动作切片缺失")?;
                for rgba in cell.data_mut().as_chunks_mut::<4>().0 {
                    if rgba[3] < 36 {
                        rgba.fill(0);
                    }
                }
                let scale = if cols == 2 { 0.4 } else { 0.66 };
                let mut small = Pixmap::new(
                    (cell.width() as f32 * scale).ceil() as u32,
                    (cell.height() as f32 * scale).ceil() as u32,
                )
                .unwrap();
                small.draw_pixmap(
                    0,
                    0,
                    cell.as_ref(),
                    &PixmapPaint {
                        quality: FilterQuality::Bilinear,
                        ..Default::default()
                    },
                    Transform::from_scale(scale, scale),
                    None,
                );
                frames.push(small);
            }
        }
    }
    // 将眼部原画注册到母版。所有视线与眨眼帧共用头发、身体和鞋底。
    for (index, left, right, y) in [
        (1, 89., 116., 77.),
        (28, 88., 113., 75.),
        (29, 90., 115., 76.),
        (30, 92., 118., 75.),
    ] {
        let mut face = frames[0].clone();
        for (tx, sx) in [(60., left), (94., right)] {
            let mut layer = face.clone();
            let scale = 1.27;
            layer.draw_pixmap(
                0,
                0,
                frames[index].as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_row(scale, 0., 0., scale, tx - scale * sx, 101. - scale * y),
                None,
            );
            for py in 88..115 {
                for px in tx as usize - 15..=tx as usize + 15 {
                    let r = ((px as f32 - tx) / 15.).powi(2) + ((py as f32 - 101.) / 13.).powi(2);
                    let u = ((1. - r) * 4.).clamp(0., 1.);
                    let mix = u * u * (3. - 2. * u);
                    let start = (py * face.width() as usize + px) * 4;
                    for n in start..start + 4 {
                        face.data_mut()[n] = (face.data()[n] as f32 * (1. - mix)
                            + layer.data()[n] as f32 * mix)
                            .round() as u8;
                    }
                }
            }
        }
        frames[index] = face;
    }

    append_rig(&mut frames)?;
    append_sheets(
        &mut frames,
        &[
            include_bytes!("pets/大肥鱼/actions/extras_a.png").as_slice(),
            include_bytes!("pets/大肥鱼/actions/extras_b.png").as_slice(),
        ],
    )?;
    // 追加纯正背面旋转帧（索引 145），补全 360° 完整旋转闭环。
    {
        let mut cell = Pixmap::decode_png(include_bytes!("pets/大肥鱼/actions/spin_back.png"))
            .map_err(|e| e.to_string())?;
        for rgba in cell.data_mut().as_chunks_mut::<4>().0 {
            if rgba[3] < 36 {
                rgba.fill(0);
            }
        }
        let scale = 0.66;
        let mut small = Pixmap::new(
            (cell.width() as f32 * scale).ceil() as u32,
            (cell.height() as f32 * scale).ceil() as u32,
        )
        .unwrap();
        small.draw_pixmap(
            0,
            0,
            cell.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bilinear,
                ..Default::default()
            },
            Transform::from_scale(scale, scale),
            None,
        );
        frames.push(small);
    }
    append_sheets(
        &mut frames,
        &[include_bytes!("pets/大肥鱼/actions/theater.png")],
    )?;
    append_sheets(
        &mut frames,
        &[include_bytes!("pets/大肥鱼/actions/run.png")],
    )?;
    append_sheets(
        &mut frames,
        &[
            include_bytes!("pets/大肥鱼/actions/home.png").as_slice(),
            include_bytes!("pets/大肥鱼/actions/outdoors.png").as_slice(),
        ],
    )?;
    println!("cargo:rerun-if-changed=pets/未来");
    assert_eq!(frames.len(), 210);
    append_future_hd(&mut frames)?;
    assert_eq!(frames.len(), 210 + 5 + 9 + 10 + 14 * 9);
    let dst = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("maid.rgba");
    let mut file = std::fs::File::create(dst).map_err(|e| e.to_string())?;
    for frame in frames {
        file.write_all(&frame.width().to_le_bytes())
            .map_err(|e| e.to_string())?;
        file.write_all(&frame.height().to_le_bytes())
            .map_err(|e| e.to_string())?;
        file.write_all(frame.data()).map_err(|e| e.to_string())?;
    }
    Ok(())
}
// 原始倒 U 单元以 0.4 倍采样。坐标在采样后标定，分界沿发际、袖缝和裙边走。
fn joint_at(x: i32, y: i32) -> Option<usize> {
    if x >= 207 && y >= ((119 - (x - 209) * 6 / 10).max(91)) && x < 260 {
        return Some(if x < 226 + (y - 100) / 10 { 4 } else { 5 });
    }
    if (129..164).contains(&x) && (108..=164).contains(&y) {
        return Some(if x < 147 { 2 } else { 3 });
    }
    let line = match x {
        0..=34 => 145,
        35..=60 => 142 + (x - 35) * 6 / 25,
        61..=104 => 148 - (x - 61) * 9 / 43,
        105..=128 => 139 - (x - 105) * 20 / 23,
        129..=136 if y > 164 => 165,
        _ => return None,
    };
    (y >= line).then_some(if x < 105 { 0 } else { 1 })
}

fn append_rig(frames: &mut Vec<Pixmap>) -> Result<(), String> {
    let source = frames[96].clone();
    let mut parts = Vec::new();
    for _ in 0..6 {
        parts.push(Pixmap::new(source.width(), source.height()).ok_or("关节图层创建失败")?);
    }
    let mut torso = source.clone();
    let w = source.width() as usize;
    for y in 0..source.height() as usize {
        for x in 0..w {
            let Some(part) = joint_at(x as i32, y as i32) else {
                continue;
            };
            let i = y * w + x;
            parts[part].pixels_mut()[i] = source.pixels()[i];
            torso.pixels_mut()[i] = PremultipliedColorU8::TRANSPARENT;
            // 延长被躯干遮住的根部，转动时仍覆盖关节接缝。
            if y > 0 && joint_at(x as i32, y as i32 - 1).is_none() {
                let overlap = if part < 2 { 12 } else { 6 };
                for j in 1..=overlap {
                    if source.pixels()[i - j * w].alpha() < 120 {
                        break;
                    }
                    parts[part].pixels_mut()[i - j * w] = source.pixels()[i];
                }
            }
        }
    }
    // 相邻发束有一段共同的底色。头发分开时仍然看得到下层发丝。
    for y in 139..171 {
        for x in 105..114 {
            let i = y * w + x;
            if source.pixels()[i].alpha() > 150 {
                parts[0].pixels_mut()[i] = source.pixels()[i];
            }
        }
    }
    // 闭眼与微笑只改变面部，发丝与四肢在切换表情时保持同一原点。
    for (index, dx, dy) in [(96, 0, 0), (97, -1, 0), (98, 0, 1), (99, 0, 0)] {
        let mut face = torso.clone();
        if index != 96 {
            let alt = &frames[index];
            for y in 85..146 {
                for x in 71..128 {
                    if ((x - 100) as f32 / 30.).powi(2) + ((y - 116) as f32 / 32.).powi(2) > 1. {
                        continue;
                    }
                    let i = y as usize * w + x as usize;
                    if torso.pixels()[i].alpha() > 245 {
                        face.pixels_mut()[i] = alt.pixel((x + dx) as u32, (y + dy) as u32).unwrap();
                    }
                }
            }
        }
        frames.push(face);
    }
    // 裁到各关节的局部包围盒，避免每次重绘都对六张全幅透明图采样。
    for (layer, (x, y, w, h)) in parts.into_iter().zip(RIG_CROPS) {
        frames.push(
            layer
                .clone_rect(IntRect::from_xywh(x, y, w, h).ok_or("无效关节范围")?)
                .ok_or("关节越界")?,
        );
    }
    Ok(())
}

fn append_sheets(frames: &mut Vec<Pixmap>, sheets: &[&[u8]]) -> Result<(), String> {
    for bytes in sheets {
        let atlas = Pixmap::decode_png(bytes).map_err(|e| e.to_string())?;
        let (w, h) = (atlas.width(), atlas.height());
        for row in 0..4 {
            for col in 0..4 {
                let x = col * w / 4;
                let y = row * h / 4;
                let rect = IntRect::from_xywh(
                    x as i32,
                    y as i32,
                    (col + 1) * w / 4 - x,
                    (row + 1) * h / 4 - y,
                )
                .unwrap();
                let mut cell = atlas.clone_rect(rect).ok_or("扩展动作切片缺失")?;
                // 跑步图集带有半透明底色，清除后透明区域不会截获点击。
                let cutoff = if (162..178).contains(&frames.len()) {
                    185
                } else {
                    36
                };
                for rgba in cell.data_mut().as_chunks_mut::<4>().0 {
                    if rgba[3] < cutoff {
                        rgba.fill(0);
                    }
                }
                let scale = 0.66;
                let mut small = Pixmap::new(
                    (cell.width() as f32 * scale).ceil() as u32,
                    (cell.height() as f32 * scale).ceil() as u32,
                )
                .unwrap();
                small.draw_pixmap(
                    0,
                    0,
                    cell.as_ref(),
                    &PixmapPaint {
                        quality: FilterQuality::Bilinear,
                        ..Default::default()
                    },
                    Transform::from_scale(scale, scale),
                    None,
                );
                frames.push(small);
            }
        }
    }
    Ok(())
}

// 计算非透明区域的水平重心与最底端像素，用于逐帧消除抖动和漂移。
fn opaque_metrics(pixmap: &Pixmap) -> (i32, i32) {
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    let mut sum_x = 0i64;
    let mut count = 0i64;
    let mut max_y = 0i32;
    for y in 0..h {
        let row = &pixmap.pixels()[y * w..(y + 1) * w];
        for (x, p) in row.iter().enumerate() {
            if p.alpha() > 140 {
                sum_x += x as i64;
                count += 1;
                max_y = y as i32;
            }
        }
    }
    if count == 0 {
        (w as i32 / 2, h as i32 - 12)
    } else {
        ((sum_x / count) as i32, max_y)
    }
}

fn clamp_premul(pixmap: &mut Pixmap) {
    for pixel in pixmap.data_mut().as_chunks_mut::<4>().0 {
        let [r, g, b, a] = *pixel;
        *pixel = if a < 20 {
            [0, 0, 0, 0]
        } else {
            [r.min(a), g.min(a), b.min(a), a]
        };
    }
}

// 未来悬垂拎起的 6 个独立关节分区（256x256 坐标）：左右发束、左右臂、左右小腿。
fn future_joint_at(x: i32, y: i32) -> Option<usize> {
    if y >= 176 && (140..210).contains(&x) {
        return Some(if x < 168 { 4 } else { 5 });
    }
    if (122..162).contains(&x) && (142..212).contains(&y) {
        return Some(3);
    }
    if (84..122).contains(&x) && (136..212).contains(&y) {
        return Some(2);
    }
    if x < 96 && y >= 122 {
        return Some(if x < 64 { 0 } else { 1 });
    }
    None
}

// 追加未来的高清待机母版+眼部注册（5帧）、高清核心互动（9帧）与 6 关节悬垂拎起（10帧）。
fn append_future_hd(frames: &mut Vec<Pixmap>) -> Result<(), String> {
    // 1. 高清站立母版（864x1152 -> 432x576 超采样）
    let stand_src = Pixmap::decode_png(include_bytes!("pets/未来/reference/stand.png"))
        .map_err(|e| e.to_string())?;
    let mut stand = Pixmap::new(432, 576).ok_or("未来高清母版创建失败")?;
    stand.draw_pixmap(
        0,
        0,
        stand_src.as_ref(),
        &PixmapPaint {
            quality: FilterQuality::Bicubic,
            ..Default::default()
        },
        Transform::from_scale(432. / stand_src.width() as f32, 576. / stand_src.height() as f32),
        None,
    );
    clamp_premul(&mut stand);
    frames.push(stand.clone());

    // 2. 眼部表情注册到高清站立母版（闭眼、半闭、左看、右看），身体头发 100% 锁定不动。
    let eyes_sheet = Pixmap::decode_png(include_bytes!("pets/未来/expressions/eyes.png"))
        .map_err(|e| e.to_string())?;
    let ew = eyes_sheet.width() / 2;
    let eh = eyes_sheet.height() / 2;
    // (cell_idx, left_eye_x, right_eye_x, eye_y, scale)
    for (idx, lx, rx, ey, scale) in [
        (0usize, 196.5f32, 314.0f32, 326.0f32, 0.50f32),
        (1, 199.7, 311.0, 327.0, 0.51),
        (2, 190.1, 307.6, 326.0, 0.50),
        (3, 203.1, 319.9, 325.5, 0.50),
    ] {
        let cell = eyes_sheet
            .clone_rect(
                IntRect::from_xywh((idx as i32 % 2) * ew as i32, (idx as i32 / 2) * eh as i32, ew, eh)
                    .unwrap(),
            )
            .ok_or("未来眼部切片缺失")?;
        let mut face = stand.clone();
        for (tx, ty, sx) in [(186.4f32, 188.8f32, lx), (245.0, 188.4, rx)] {
            let mut layer = face.clone();
            layer.draw_pixmap(
                0,
                0,
                cell.as_ref(),
                &PixmapPaint {
                    quality: FilterQuality::Bilinear,
                    ..Default::default()
                },
                Transform::from_row(scale, 0., 0., scale, tx - scale * sx, ty - scale * ey),
                None,
            );
            for py in (ty as usize - 24)..=(ty as usize + 22) {
                for px in (tx as usize - 28)..=(tx as usize + 28) {
                    let r = ((px as f32 - tx) / 28.).powi(2) + ((py as f32 - ty) / 22.).powi(2);
                    let u = ((1. - r) * 3.5).clamp(0., 1.);
                    let mix = u * u * (3. - 2. * u);
                    let start = (py * face.width() as usize + px) * 4;
                    for n in start..start + 4 {
                        face.data_mut()[n] = (face.data()[n] as f32 * (1. - mix)
                            + layer.data()[n] as f32 * mix)
                            .round() as u8;
                    }
                }
            }
        }
        clamp_premul(&mut face);
        frames.push(face);
    }

    // 3. 3x3 高清核心互动（走动×3、摸头×3、招手×2、蹲落×1），每格 341x341 并自动对齐脚底与重心。
    let core_sheet = Pixmap::decode_png(include_bytes!("pets/未来/actions/core_hd.png"))
        .map_err(|e| e.to_string())?;
    let cw = core_sheet.width() / 3;
    let ch = core_sheet.height() / 3;
    for row in 0..3 {
        for col in 0..3 {
            let cropped = core_sheet
                .clone_rect(
                    IntRect::from_xywh((col * cw) as i32, (row * ch) as i32, cw, ch).unwrap(),
                )
                .ok_or("未来核心动作切片缺失")?;
            let (cx, max_y) = opaque_metrics(&cropped);
            let mut cell = Pixmap::new(341, 341).ok_or("未来核心帧创建失败")?;
            cell.draw_pixmap(
                (170 - cx).clamp(-36, 36),
                (326 - max_y).clamp(-28, 42),
                cropped.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
            clamp_premul(&mut cell);
            frames.push(cell);
        }
    }

    // 4. 2x2 高清悬垂拎起 -> 拆分为 4 套锁定躯干表情 + 6 个独立物理关节层（256x256）。
    let dangle_sheet = Pixmap::decode_png(include_bytes!("pets/未来/actions/dangle_hd.png"))
        .map_err(|e| e.to_string())?;
    let dw = dangle_sheet.width() / 2;
    let dh = dangle_sheet.height() / 2;
    let mut exprs = Vec::with_capacity(4);
    for idx in 0..4 {
        let cropped = dangle_sheet
            .clone_rect(
                IntRect::from_xywh((idx % 2) * dw as i32, (idx / 2) * dh as i32, dw, dh).unwrap(),
            )
            .ok_or("未来拎起切片缺失")?;
        let mut small = Pixmap::new(256, 256).ok_or("未来拎起缩放失败")?;
        small.draw_pixmap(
            0,
            0,
            cropped.as_ref(),
            &PixmapPaint {
                quality: FilterQuality::Bicubic,
                ..Default::default()
            },
            Transform::from_scale(256. / dw as f32, 256. / dh as f32),
            None,
        );
        clamp_premul(&mut small);
        exprs.push(small);
    }
    let source = exprs[0].clone();
    let mut parts = Vec::with_capacity(6);
    for _ in 0..6 {
        parts.push(Pixmap::new(256, 256).ok_or("未来关节层创建失败")?);
    }
    let mut torso = source.clone();
    for y in 0..256usize {
        for x in 0..256usize {
            let Some(part) = future_joint_at(x as i32, y as i32) else {
                continue;
            };
            let i = y * 256 + x;
            parts[part].pixels_mut()[i] = source.pixels()[i];
            torso.pixels_mut()[i] = PremultipliedColorU8::TRANSPARENT;
            // 向上延伸根部重叠像素，关节大角度摆动时不露缝。
            if y > 0 && future_joint_at(x as i32, y as i32 - 1).is_none() {
                let overlap = if part < 2 { 10 } else { 7 };
                for j in 1..=overlap {
                    if y < j || source.pixels()[i - j * 256].alpha() < 120 {
                        break;
                    }
                    parts[part].pixels_mut()[i - j * 256] = source.pixels()[i];
                }
            }
        }
    }
    // 4 套表情复用同一躯干与发丝底图，仅替换面部椭圆区域。
    for (idx, alt) in exprs.iter().enumerate() {
        let mut face = torso.clone();
        if idx != 0 {
            for y in 62..136usize {
                for x in 54..134usize {
                    let r = ((x as f32 - 94.) / 38.).powi(2) + ((y as f32 - 102.) / 34.).powi(2);
                    if r > 1. {
                        continue;
                    }
                    let u = ((1. - r) * 4.).clamp(0., 1.);
                    let mix = u * u * (3. - 2. * u);
                    let i = y * 256 + x;
                    if torso.pixels()[i].alpha() > 220 {
                        let start = i * 4;
                        for n in start..start + 4 {
                            face.data_mut()[n] = (face.data()[n] as f32 * (1. - mix)
                                + alt.data()[n] as f32 * mix)
                                .round() as u8;
                        }
                    }
                }
            }
            clamp_premul(&mut face);
        }
        frames.push(face);
    }
    for part in parts {
        frames.push(part);
    }

    // 5. 全部 14 张 3x3 高清动作图集（hd_01..hd_14，每格 341x341，共 126 帧）
    for (sheet_idx, bytes) in [
        include_bytes!("pets/未来/actions/hd_01.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_02.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_03.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_04.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_05.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_06.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_07.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_08.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_09.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_10.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_11.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_12.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_13.png").as_slice(),
        include_bytes!("pets/未来/actions/hd_14.png").as_slice(),
    ]
    .into_iter()
    .enumerate()
    {
        let sheet = Pixmap::decode_png(bytes).map_err(|e| e.to_string())?;
        let cw = sheet.width() / 3;
        let ch = sheet.height() / 3;
        for row in 0..3 {
            // 悬空、下落、跳跃、探头、急刹车、气球漂浮保留行内相对位移；其余全部接地逐帧对齐脚底与重心。
            let airborne = matches!(
                (sheet_idx, row),
                (0, 1)
                    | (0, 2)
                    | (1, 2)
                    | (8, 2)
                    | (9, 2)
                    | (10, 0)
                    | (10, 1)
                    | (10, 2)
                    | (13, 0)
                    | (13, 1)
            );
            let mut raw = Vec::with_capacity(3);
            let mut metrics = Vec::with_capacity(3);
            for col in 0..3 {
                let cropped = sheet
                    .clone_rect(
                        IntRect::from_xywh((col * cw) as i32, (row * ch) as i32, cw, ch).unwrap(),
                    )
                    .ok_or("未来高清动作切片缺失")?;
                metrics.push(opaque_metrics(&cropped));
                raw.push(cropped);
            }
            let median_cx = {
                let mut v: Vec<i32> = metrics.iter().map(|m| m.0).collect();
                v.sort_unstable();
                v[1]
            };
            let median_y = {
                let mut v: Vec<i32> = metrics.iter().map(|m| m.1).collect();
                v.sort_unstable();
                v[1]
            };
            for (cropped, (cx, max_y)) in raw.into_iter().zip(metrics) {
                let (dx, dy) = if airborne {
                    ((170 - median_cx).clamp(-36, 36), (326 - median_y).clamp(-28, 36))
                } else {
                    ((170 - cx).clamp(-36, 36), (326 - max_y).clamp(-28, 42))
                };
                let mut cell = Pixmap::new(341, 341).ok_or("未来高清动作帧创建失败")?;
                cell.draw_pixmap(
                    dx,
                    dy,
                    cropped.as_ref(),
                    &PixmapPaint::default(),
                    Transform::identity(),
                    None,
                );
                clamp_premul(&mut cell);
                frames.push(cell);
            }
        }
    }
    Ok(())
}
