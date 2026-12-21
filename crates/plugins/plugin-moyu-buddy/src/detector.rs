//! 级联视觉检测模块：L1 警戒区灰度帧差门控 + L2 ONNX Runtime YuNet 动态输入 人脸检测。
//!
//! 100% 本地推理，模型文件直接内嵌在插件二进制中，不依赖外部下载。

use std::time::{Duration, Instant};

use ort::{session::Session, value::Tensor};

use crate::config::NormalizedRoi;

// ort 每个进程只允许一个运行环境，两个模型共享环境但分别持有会话。
pub fn environment() -> ort::Result<&'static ort::environment::Environment> {
    static ENV: std::sync::OnceLock<Result<ort::environment::Environment, String>> =
        std::sync::OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_name("moyu-buddy")
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| ort::Error::new(e.clone()))
}
const YUNET_INPUT_SIZE: usize = 640;
const YUNET_MODEL_BYTES: &[u8] = include_bytes!("models/face_detection_yunet_2026may.onnx");

#[derive(Clone, Debug)]
pub struct Detection {
    /// 归一化坐标 `[0.0, 1.0]`，便于在任意尺寸预览窗口中精确绘制。
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    pub points: [[f32; 2]; 5],
    pub score: f32,
    pub in_roi: bool,
}

impl Detection {
    pub fn center(&self) -> (f32, f32) {
        ((self.x1 + self.x2) * 0.5, (self.y1 + self.y2) * 0.5)
    }
}

#[derive(Clone, Debug)]
pub struct FrameAnalysis {
    pub fresh: bool,
    pub motion_ratio: f32,
    pub detections: Vec<Detection>,
    pub infer_ms: f32,
    pub backend_name: &'static str,
}

impl FrameAnalysis {
    pub fn total_count(&self) -> u32 {
        self.detections.len() as u32
    }

    pub fn roi_count(&self) -> u32 {
        self.detections.iter().filter(|d| d.in_roi).count() as u32
    }
}

struct MotionGate {
    diff_threshold: u8,
    prev_dims: (u32, u32),
    prev_gray: Vec<u8>,
}

impl MotionGate {
    fn new(diff_threshold: u8) -> Self {
        Self {
            diff_threshold,
            prev_dims: (0, 0),
            prev_gray: Vec::new(),
        }
    }

    fn reset(&mut self) {
        self.prev_dims = (0, 0);
        self.prev_gray.clear();
    }

    /// 仅对 ROI 区域下采样 2×2 计算灰度帧差占比，耗时 < 0.3ms。
    fn compute(&mut self, rgb: &[u8], width: u32, height: u32, roi: NormalizedRoi) -> f32 {
        let (rx1, ry1, rx2, ry2) = roi.to_pixels(width, height);
        let sw = ((rx2 - rx1) / 2).max(1);
        let sh = ((ry2 - ry1) / 2).max(1);
        let mut gray = Vec::with_capacity((sw * sh) as usize);

        for gy in 0..sh {
            let y = (ry1 + gy * 2).min(height - 1);
            let row_off = (y * width) as usize;
            for gx in 0..sw {
                let x = (rx1 + gx * 2).min(width - 1);
                let idx = (row_off + x as usize) * 3;
                if idx + 2 < rgb.len() {
                    let r = rgb[idx] as u32;
                    let g = rgb[idx + 1] as u32;
                    let b = rgb[idx + 2] as u32;
                    gray.push(((r * 77 + g * 150 + b * 29) >> 8) as u8);
                } else {
                    gray.push(0);
                }
            }
        }

        if self.prev_dims != (sw, sh) || self.prev_gray.len() != gray.len() {
            self.prev_dims = (sw, sh);
            self.prev_gray = gray;
            return 1.0;
        }

        let mut changed = 0usize;
        for (&a, &b) in self.prev_gray.iter().zip(gray.iter()) {
            if a.abs_diff(b) > self.diff_threshold {
                changed += 1;
            }
        }
        self.prev_gray = gray;
        changed as f32 / self.prev_gray.len().max(1) as f32
    }
}

pub struct CascadeDetector {
    motion_gate: MotionGate,
    session: Option<Session>,
    input_buf: Vec<f32>,
    last_l2_at: Option<Instant>,
    last_detections: Vec<Detection>,
    pub backend_name: &'static str,
}

impl CascadeDetector {
    pub fn new() -> Self {
        let session = Self::build_yunet_session().ok();
        let backend_name = if session.is_some() {
            "ONNX人脸"
        } else {
            "纯运动检测"
        };
        Self {
            motion_gate: MotionGate::new(22),
            session,
            input_buf: vec![0.0_f32; 3 * YUNET_INPUT_SIZE * YUNET_INPUT_SIZE],
            last_l2_at: None,
            last_detections: Vec::new(),
            backend_name,
        }
    }

    fn build_yunet_session() -> ort::Result<Session> {
        Session::builder(environment()?)?
            .with_intra_threads(2)?
            .commit_from_memory(YUNET_MODEL_BYTES)
    }

    pub fn reset_motion(&mut self) {
        self.motion_gate.reset();
        self.last_l2_at = None;
        self.last_detections.clear();
    }

    #[allow(clippy::too_many_arguments)]
    pub fn analyze(
        &mut self,
        rgb: &[u8],
        width: u32,
        height: u32,
        roi: NormalizedRoi,
        score_threshold: f32,
        motion_threshold: f32,
        force_interval: Duration,
        now: Instant,
    ) -> FrameAnalysis {
        let roi = roi.clamped();
        let motion_ratio = self.motion_gate.compute(rgb, width, height, roi);
        let overdue = self
            .last_l2_at
            .is_none_or(|t| now.duration_since(t) >= force_interval);
        let need_l2 = self.session.is_some() && (motion_ratio >= motion_threshold || overdue);

        let mut fresh = false;
        let mut infer_ms = 0.0;
        if need_l2 {
            let t0 = Instant::now();
            if let Ok(dets) = self.run_yunet(rgb, width, height, roi, score_threshold) {
                fresh = true;
                self.last_detections = dets;
            } else {
                self.last_detections.clear();
            }
            infer_ms = t0.elapsed().as_secs_f32() * 1000.0;
            self.last_l2_at = Some(now);
        } else if self.session.is_none() {
            fresh = true;
            if motion_ratio >= motion_threshold {
                self.last_detections = vec![Detection {
                    x1: roi.x1,
                    y1: roi.y1,
                    x2: roi.x2,
                    y2: roi.y2,
                    points: Default::default(),
                    score: (motion_ratio * 10.0).min(1.0),
                    in_roi: true,
                }];
            } else {
                self.last_detections.clear();
            }
        } else {
            for det in &mut self.last_detections {
                det.in_roi = is_center_in_roi(det, roi);
            }
        }

        FrameAnalysis {
            fresh,
            motion_ratio,
            detections: self.last_detections.clone(),
            infer_ms,
            backend_name: self.backend_name,
        }
    }

    fn run_yunet(
        &mut self,
        rgb: &[u8],
        src_w: u32,
        src_h: u32,
        roi: NormalizedRoi,
        score_threshold: f32,
    ) -> ort::Result<Vec<Detection>> {
        // 右下补齐至 32 倍数，逆映射按有效区域计算。
        let sw = src_w.max(1) as usize;
        let sh = src_h.max(1) as usize;
        let max = sw.max(sh).max(YUNET_INPUT_SIZE);
        let w = (sw * YUNET_INPUT_SIZE / max).max(1);
        let h = (sh * YUNET_INPUT_SIZE / max).max(1);
        let dst = w.next_multiple_of(32);
        let height = h.next_multiple_of(32);
        let plane = dst * height;
        self.input_buf.resize(3 * plane, 0.);
        self.input_buf.fill(0.);
        for dy in 0..h {
            let src_row = dy * sh / h * sw;
            let dst_row = dy * dst;
            for dx in 0..w {
                let sx = dx * sw / w;
                let s_idx = (src_row + sx) * 3;
                let p_idx = dst_row + dx;
                if s_idx + 2 < rgb.len() {
                    let r = rgb[s_idx] as f32;
                    let g = rgb[s_idx + 1] as f32;
                    let b = rgb[s_idx + 2] as f32;
                    self.input_buf[p_idx] = b;
                    self.input_buf[plane + p_idx] = g;
                    self.input_buf[plane * 2 + p_idx] = r;
                }
            }
        }

        let input_tensor = Tensor::from_array(([1usize, 3, height, dst], self.input_buf.clone()))?;
        let session = self.session.as_mut().expect("checked session");
        let outputs = session.run(ort::inputs!["input" => input_tensor])?;

        let mut raw_boxes: Vec<Detection> = Vec::new();
        let scales = [
            (8usize, "cls_8", "obj_8", "bbox_8"),
            (16usize, "cls_16", "obj_16", "bbox_16"),
            (32usize, "cls_32", "obj_32", "bbox_32"),
        ];

        for (stride, cls_name, obj_name, bbox_name) in scales {
            let (_, cls) = outputs[cls_name].try_extract_tensor::<f32>()?;
            let (_, obj) = outputs[obj_name].try_extract_tensor::<f32>()?;
            let (_, bbox) = outputs[bbox_name].try_extract_tensor::<f32>()?;
            let name = format!("kps_{stride}");
            let (_, points) = outputs[name.as_str()].try_extract_tensor::<f32>()?;
            let begin = raw_boxes.len();
            decode_yunet_scale(
                [w, h],
                points,
                stride,
                cls,
                obj,
                bbox,
                score_threshold,
                roi,
                &mut raw_boxes,
            );
            for det in &mut raw_boxes[begin..] {
                for [x, y] in &mut det.points {
                    *x *= sw as f32 / w as f32;
                    *y *= sh as f32 / h as f32;
                }
            }
        }

        Ok(nms(raw_boxes, 0.30))
    }
}

#[allow(clippy::too_many_arguments)]
fn decode_yunet_scale(
    [width, height]: [usize; 2],
    kps: &[f32],
    stride: usize,
    cls: &[f32],
    obj: &[f32],
    bbox: &[f32],
    score_threshold: f32,
    roi: NormalizedRoi,
    out: &mut Vec<Detection>,
) {
    let cols = width.next_multiple_of(32) / stride;
    let rows = height.next_multiple_of(32) / stride;

    let stride_f = stride as f32;

    for r in 0..rows {
        for c in 0..cols {
            let idx = r * cols + c;
            if idx * 10 + 9 >= kps.len()
                || idx >= cls.len()
                || idx >= obj.len()
                || idx * 4 + 3 >= bbox.len()
            {
                continue;
            }
            let score = (cls[idx].clamp(0.0, 1.0) * obj[idx].clamp(0.0, 1.0)).sqrt();
            if score < score_threshold {
                continue;
            }
            let cx = (c as f32 + bbox[idx * 4]) * stride_f;
            let cy = (r as f32 + bbox[idx * 4 + 1]) * stride_f;
            let w = bbox[idx * 4 + 2].exp() * stride_f;
            let h = bbox[idx * 4 + 3].exp() * stride_f;

            let x1 = ((cx - w * 0.5) / width as f32).clamp(0.0, 1.0);
            let y1 = ((cy - h * 0.5) / height as f32).clamp(0.0, 1.0);
            let x2 = ((cx + w * 0.5) / width as f32).clamp(0.0, 1.0);
            let y2 = ((cy + h * 0.5) / height as f32).clamp(0.0, 1.0);
            if x2 <= x1 + 0.01 || y2 <= y1 + 0.01 {
                continue;
            }
            let mut det = Detection {
                points: std::array::from_fn(|i| {
                    [
                        (c as f32 + kps[idx * 10 + i * 2]) * stride_f,
                        (r as f32 + kps[idx * 10 + i * 2 + 1]) * stride_f,
                    ]
                }),
                x1,
                y1,
                x2,
                y2,
                score,
                in_roi: false,
            };
            det.in_roi = is_center_in_roi(&det, roi);
            out.push(det);
        }
    }
}

fn is_center_in_roi(det: &Detection, roi: NormalizedRoi) -> bool {
    let (cx, cy) = det.center();
    cx >= roi.x1 && cx <= roi.x2 && cy >= roi.y1 && cy <= roi.y2
}

pub fn iou(a: &Detection, b: &Detection) -> f32 {
    let ix1 = a.x1.max(b.x1);
    let iy1 = a.y1.max(b.y1);
    let ix2 = a.x2.min(b.x2);
    let iy2 = a.y2.min(b.y2);
    let inter = (ix2 - ix1).max(0.0) * (iy2 - iy1).max(0.0);
    if inter <= 0.0 {
        return 0.0;
    }
    let area_a = (a.x2 - a.x1).max(0.0) * (a.y2 - a.y1).max(0.0);
    let area_b = (b.x2 - b.x1).max(0.0) * (b.y2 - b.y1).max(0.0);
    inter / (area_a + area_b - inter).max(1e-6)
}

pub(crate) fn nms(mut boxes: Vec<Detection>, iou_threshold: f32) -> Vec<Detection> {
    boxes.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept = Vec::new();
    for cand in boxes {
        if kept.iter().all(|k| iou(k, &cand) < iou_threshold) {
            kept.push(cand);
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_yunet_model_loads_and_runs() {
        let mut det = CascadeDetector::new();
        assert_eq!(det.backend_name, "ONNX人脸", "内嵌 YuNet 模型未能加载");
        // 纯色画面不应检出人脸，但推理链路必须完整跑通
        let (w, h) = (640u32, 360u32);
        let rgb = vec![96u8; (w * h * 3) as usize];
        let analysis = det.analyze(
            &rgb,
            w,
            h,
            NormalizedRoi::default(),
            0.65,
            0.012,
            Duration::from_millis(0),
            Instant::now(),
        );
        assert!(analysis.fresh);
        let cached = det.analyze(
            &rgb,
            w,
            h,
            NormalizedRoi::default(),
            0.65,
            0.012,
            Duration::from_secs(10),
            Instant::now(),
        );
        assert!(!cached.fresh);
        assert_eq!(analysis.total_count(), 0);
        assert!(analysis.infer_ms > 0.0, "L2 推理未执行");
    }

    #[test]
    fn nms_suppresses_overlapping_boxes() {
        let a = Detection {
            x1: 0.2,
            y1: 0.2,
            x2: 0.5,
            y2: 0.5,
            points: Default::default(),
            score: 0.92,
            in_roi: true,
        };
        let b = Detection {
            x1: 0.22,
            y1: 0.21,
            x2: 0.51,
            y2: 0.51,
            points: Default::default(),
            score: 0.80,
            in_roi: true,
        };
        let c = Detection {
            x1: 0.65,
            y1: 0.2,
            x2: 0.9,
            y2: 0.5,
            points: Default::default(),
            score: 0.85,
            in_roi: false,
        };
        let kept = nms(vec![b, c, a], 0.3);
        assert_eq!(kept.len(), 2);
        assert!((kept[0].score - 0.92).abs() < 1e-5);
        assert!((kept[1].score - 0.85).abs() < 1e-5);
    }
}
