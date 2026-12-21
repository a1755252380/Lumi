//! 本地人体辅助检测。只保存几何轨迹，不提取身体特征，不能据此确认身份。
use crate::{
    camera::CapturedFrame,
    detector::{self, Detection},
    tracking::Motion,
};
use ort::{session::Session, value::Tensor};
use std::time::{Duration, Instant};

const SIZE: usize = 416;
const MODEL: &[u8] = include_bytes!("models/yolox_nano.onnx");

fn load() -> ort::Result<Session> {
    Session::builder(detector::environment()?)?
        .with_intra_threads(2)?
        .with_log_level(ort::logging::LogLevel::Error)?
        .commit_from_memory(MODEL)
}

fn detect(session: &mut Session, frame: &CapturedFrame) -> ort::Result<Vec<Detection>> {
    let (sw, sh) = (frame.width as usize, frame.height as usize);
    if sw == 0 || sh == 0 || frame.rgb.len() != sw * sh * 3 {
        return Err(ort::Error::new("人体检测输入无效"));
    }
    let scale = SIZE as f32 / sw.max(sh) as f32;
    let plane = SIZE * SIZE;
    // YOLOX 原始 BGR 值，等比缩放并在右下填充 114，输出尚未解码。
    let mut pixels = vec![114f32; 3 * plane];
    for y in 0..(sh as f32 * scale) as usize {
        let row = (y as f32 / scale) as usize * sw;
        for x in 0..(sw as f32 * scale) as usize {
            let i = (row + (x as f32 / scale) as usize) * 3;
            for c in 0..3 {
                pixels[c * plane + y * SIZE + x] = frame.rgb[i + 2 - c] as f32;
            }
        }
    }
    let input = Tensor::from_array(([1usize, 3, SIZE, SIZE], pixels))?;
    let output = session.run(ort::inputs!["images"=>input])?;
    let (_, data) = output[0].try_extract_tensor::<f32>()?;
    if data.len() != 3549 * 85 {
        return Err(ort::Error::new("人体模型输出尺寸不符"));
    }
    Ok(decode(data, sw as f32 * scale, sh as f32 * scale))
}
fn decode(data: &[f32], width: f32, height: f32) -> Vec<Detection> {
    let mut boxes = vec![];
    let mut rows = data.as_chunks::<85>().0.iter();
    for stride in [8, 16, 32] {
        let n = SIZE / stride;
        let s = stride as f32;
        for idx in 0..n * n {
            let Some(row) = rows.next() else { break };
            let score = row[4] * row[5]; // COCO 第 0 类为 person
            if !score.is_finite() || score < 0.48 {
                continue;
            }
            let x = (row[0] + (idx % n) as f32) * s;
            let y = (row[1] + (idx / n) as f32) * s;
            let w = row[2].exp() * s / 2.;
            let h = row[3].exp() * s / 2.;
            let x1 = ((x - w) / width).clamp(0., 1.);
            let x2 = ((x + w) / width).clamp(0., 1.);
            let y1 = ((y - h) / height).clamp(0., 1.);
            let y2 = ((y + h) / height).clamp(0., 1.);
            if x2 - x1 > 0.04 && y2 - y1 > 0.13 {
                boxes.push(Detection {
                    x1,
                    y1,
                    x2,
                    y2,
                    score,
                    points: Default::default(),
                    in_roi: false,
                });
            }
        }
    }
    detector::nms(boxes, 0.5)
}

struct Body {
    rect: Detection,
    motion: Motion,
    face: Option<usize>,
    owner_at: Option<Instant>,
    offset: (f32, f32),
    initial: f32,
    seen: Instant,
}
fn area(d: &Detection) -> f32 {
    (d.x2 - d.x1) * (d.y2 - d.y1)
}
#[derive(Default)]
pub struct BodyGuard {
    session: Option<Session>,
    last: Option<Instant>,
    face_count: usize,
    tracks: Vec<Body>,
    pub unavailable: bool,
}
impl BodyGuard {
    pub fn update(&mut self, frame: &CapturedFrame, faces: &[Detection], now: Instant) {
        let interval = if self.unavailable {
            5000
        } else if self.tracks.iter().any(|b| b.face.is_none()) {
            120
        } else {
            200
        };
        if (self.unavailable || self.face_count == faces.len())
            && self
                .last
                .is_some_and(|at| now.duration_since(at) < Duration::from_millis(interval))
        {
            return;
        }
        self.last = Some(now);
        self.face_count = faces.len();
        let result = (|| {
            if self.session.is_none() {
                self.session = Some(load()?);
            }
            detect(
                self.session
                    .as_mut()
                    .ok_or_else(|| ort::Error::new("人体检测不可用"))?,
                frame,
            )
        })();
        match result {
            Ok(boxes) => {
                self.unavailable = false;
                self.associate(boxes, faces, now);
            }
            Err(e) => {
                if !self.unavailable {
                    eprintln!("人体检测降级为人脸守护 {e}");
                }
                self.unavailable = true;
                self.tracks.clear();
                self.session = None;
            }
        }
    }
    fn associate(&mut self, boxes: Vec<Detection>, faces: &[Detection], now: Instant) {
        let mut old = std::mem::take(&mut self.tracks);
        for rect in boxes.into_iter().take(12) {
            let prior = old
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    let dt = now.duration_since(t.seen);
                    if dt > Duration::from_millis(650) || detector::iou(&t.rect, &rect) < 0.18 {
                        return None;
                    }
                    t.motion.cost(&t.rect, &rect, dt).map(|c| (i, c))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| old.swap_remove(i));
            let mut body = prior.unwrap_or_else(|| Body {
                motion: Motion::default(),
                owner_at: None,
                offset: (0., 0.),
                initial: area(&rect),
                face: None,
                seen: now,
                rect: rect.clone(),
            });
            body.motion
                .observe(&body.rect, &rect, now.duration_since(body.seen));
            let (x, y) = body.rect.center();
            body.offset = (rect.center().0 - x, rect.center().1 - y);
            body.seen = now;
            body.rect = rect;
            body.face = None;
            self.tracks.push(body);
        }
        // 一张脸只能解释一个人体，重叠时优先选择中心和头部位置最接近的框。
        for (index, face) in faces.iter().enumerate() {
            let (x, y) = face.center();
            let candidate = self
                .tracks
                .iter_mut()
                .filter(|t| t.face.is_none())
                .filter_map(|t| {
                    let r = &t.rect;
                    let dx = (x - r.center().0).abs() / (r.x2 - r.x1);
                    let dy = (y - r.y1) / (r.y2 - r.y1);
                    (dx < 0.56
                        && (-0.10..0.72).contains(&dy)
                        && face.x2 - face.x1 < (r.x2 - r.x1) * 1.2)
                        .then_some((t, dx + (dy - 0.22).abs()))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1));
            if let Some((t, _)) = candidate {
                t.face = Some(index);
            }
        }
        for b in &mut self.tracks {
            let unseen = b.face.is_none() && !b.recent_owner(now);
            b.motion.evidence(now, unseen);
            if !unseen {
                b.initial = area(&b.rect);
            }
        }
    }
    pub fn confirm(&mut self, index: usize, now: Instant) {
        // 仅同一帧的 SFace 本人结果能够绑定人体。缓存检测不能给新面孔续期。
        for b in &mut self.tracks {
            if b.seen == now && b.face == Some(index) {
                b.owner_at = Some(now);
            }
        }
    }
    pub fn reject(&mut self, index: usize) {
        for b in &mut self.tracks {
            if b.face == Some(index) {
                b.owner_at = None;
            }
        }
    }
    /// 丢脸时只平移候选框，不能刷新最后一次人脸确认时间或重复应用缓存位移。
    pub fn project(&self, face: &mut Detection, now: Instant) {
        if self.following(now) && self.tracks[0].seen == now {
            let (dx, dy) = self.tracks[0].offset;
            face.x1 += dx;
            face.x2 += dx;
            face.y1 += dy;
            face.y2 += dy;
        }
    }
    pub fn following(&self, now: Instant) -> bool {
        self.tracks.len() == 1 && self.tracks[0].face.is_none() && self.tracks[0].recent_owner(now)
    }
    pub fn evidence(&self) -> Option<(u32, Instant, bool)> {
        self.tracks
            .iter()
            .filter_map(|b| {
                Some((
                    b.motion.hits,
                    b.motion.since?,
                    area(&b.rect) > b.initial * 1.25,
                ))
            })
            .min_by_key(|v| v.1)
    }
    pub fn unmatched(&self) -> impl Iterator<Item = &Detection> {
        self.tracks
            .iter()
            .filter(|t| t.face.is_none())
            .map(|t| &t.rect)
    }
}
impl Body {
    fn recent_owner(&self, now: Instant) -> bool {
        self.owner_at
            .is_some_and(|at| now.duration_since(at) <= Duration::from_millis(2200))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: f32, w: f32, h: f32) -> Detection {
        Detection {
            x1: x,
            x2: x + w,
            y1: 0.1,
            y2: 0.1 + h,
            score: 0.95,
            points: Default::default(),
            in_roi: false,
        }
    }
    #[test]
    fn model_handles_empty_frame() {
        let mut guard = BodyGuard::default();
        guard.update(
            &CapturedFrame {
                width: 640,
                height: 360,
                rgb: vec![0; 640 * 360 * 3],
            },
            &[],
            Instant::now(),
        );
        assert!(!guard.unavailable && guard.tracks.is_empty());
    }
    #[test]
    fn lost_face_is_only_followed_temporarily() {
        let mut guard = BodyGuard::default();
        let t = Instant::now();
        guard.associate(vec![rect(0.1, 0.5, 0.8)], &[rect(0.25, 0.2, 0.3)], t);
        guard.confirm(0, t);
        for n in 1..=12 {
            let at = t + Duration::from_millis(n * 200);
            guard.associate(vec![rect(0.12, 0.5, 0.8)], &[], at);
            assert_eq!(guard.following(at), n <= 11);
            if n == 1 {
                let mut f = rect(0.25, 0.2, 0.3);
                guard.project(&mut f, at);
                guard.project(&mut f, at + Duration::from_millis(10));
                assert!((f.x1 - 0.27).abs() < 0.001);
            }
            assert_eq!(guard.evidence().is_some(), n > 11);
        }
    }
    #[test]
    fn second_body_can_approach_without_visible_face() {
        let mut guard = BodyGuard::default();
        let t = Instant::now();
        for n in 0..=3 {
            let at = t + Duration::from_millis(n * 180);
            guard.associate(
                vec![rect(0.1, 0.5, 0.8), rect(0.57, 0.2 + n as f32 * 0.03, 0.6)],
                &[rect(0.25, 0.2, 0.3)],
                at,
            );
            guard.confirm(0, at);
            assert_eq!(guard.unmatched().count(), 1);
        }
        assert_eq!(guard.evidence(), Some((4, t, true)));
        guard.associate(
            vec![rect(0.1, 0.5, 0.8)],
            &[rect(0.25, 0.2, 0.3)],
            t + Duration::from_millis(740),
        );
        assert!(guard.evidence().is_none());
    }
}
