//! SFace INT8 使用 RGB 原值，归一化已在模型内完成。
use crate::{camera::CapturedFrame, detector::Detection};
use ort::{session::Session, value::Tensor};
pub(crate) const TEMPLATE: [[f32; 2]; 5] = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];
pub fn load() -> ort::Result<Session> {
    Session::builder(crate::detector::environment()?)?
        .with_intra_threads(2)?
        .with_log_level(ort::logging::LogLevel::Error)?
        .commit_from_memory(include_bytes!(
            "models/face_recognition_sface_2021dec_int8.onnx"
        ))
}
pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn mean(points: &[[f32; 2]; 5]) -> [f32; 2] {
    std::array::from_fn(|i| points.iter().map(|p| p[i]).sum::<f32>() / 5.)
}
// 直接拟合从目标模板到原图的相似变换，避免正向映射的空洞。
pub fn align(frame: &CapturedFrame, d: &Detection) -> Option<Vec<u8>> {
    let [u, v] = mean(&TEMPLATE);
    let [cx, cy] = mean(&d.points);
    let (mut a, mut b, mut norm) = (0., 0., 0.);
    for ([x, y], [i, j]) in TEMPLATE.into_iter().zip(d.points) {
        let (x, y, i, j) = (x - u, y - v, i - cx, j - cy);
        a += x * i + y * j;
        b += x * j - y * i;
        norm += x * x + y * y;
    }
    a /= norm;
    b /= norm;
    let scale = a.hypot(b);
    if !scale.is_finite() || scale < 0.31 || a <= 0. || d.score < 0.72 {
        return None;
    }
    let map = |x: f32, y: f32| {
        (
            cx + a * (x - u) - b * (y - v),
            cy + b * (x - u) + a * (y - v),
        )
    };
    for ([x, y], [i, j]) in TEMPLATE.into_iter().zip(d.points) {
        let (sx, sy) = map(x, y);
        if (sx - i).hypot(sy - j) > scale * 12. {
            return None;
        }
    }
    let mut image = vec![0; 112 * 112 * 3];
    let mut valid = 0;
    for y in 0..112 {
        for x in 0..112 {
            let (sx, sy) = map(x as f32, y as f32);
            if sx < 0. || sy < 0. || sx >= frame.width as f32 - 1. || sy >= frame.height as f32 - 1.
            {
                continue;
            }
            let (fx, fy) = (sx.fract(), sy.fract());
            let stride = frame.width as usize * 3;
            let offset = sy as usize * stride + sx as usize * 3;
            for c in 0..3 {
                let at = |k: usize| frame.rgb[offset + c + k] as f32;
                let line = |k| at(k) * (1. - fx) + at(k + 3) * fx;
                image[(y * 112 + x) * 3 + c] =
                    (line(0) * (1. - fy) + line(stride) * fy).round() as u8;
            }
            valid += 1;
        }
    }
    (valid > 9400 && clarity(&image) > 1.5).then_some(image)
}
/// 在中心区域比较绿色通道梯度，忽略补边，避免保存失焦或纯色样本。
pub fn clarity(image: &[u8]) -> f32 {
    if image.len() != 112 * 112 * 3 {
        return 0.;
    }
    let mut sum = 0u32;
    for y in 16..96 {
        for x in 16..96 {
            let i = (y * 112 + x) * 3 + 1;
            sum +=
                image[i].abs_diff(image[i + 3]) as u32 + image[i].abs_diff(image[i + 336]) as u32;
        }
    }
    sum as f32 / 12800.
}
pub fn extract(session: &mut Session, rgb: &[u8]) -> ort::Result<Option<Vec<f32>>> {
    let chw: Vec<f32> = (0..3)
        .flat_map(|c| rgb.as_chunks::<3>().0.iter().map(move |p| p[c] as f32))
        .collect();
    let t = Tensor::from_array(([1usize, 3, 112, 112], chw))?;
    let out = session.run(ort::inputs!["data"=>t])?;
    let (_, f) = out[0].try_extract_tensor::<f32>()?;
    let norm = dot(f, f).sqrt();
    Ok((f.len() == 128 && norm.is_finite() && norm > 1e-6)
        .then(|| f.iter().map(|v| v / norm).collect()))
}
#[test]
fn sface_embedded() {
    let mut session = load().unwrap();
    let f = extract(&mut session, &vec![110; 112 * 112 * 3])
        .unwrap()
        .unwrap();
    assert!((dot(&f, &f) - 1.).abs() < 1e-4);
}
