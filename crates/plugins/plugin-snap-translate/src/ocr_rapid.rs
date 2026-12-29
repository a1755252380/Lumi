//! 按需下载的本地 RapidOCR PP-OCRv4 (ONNX) 高精度 OCR 引擎。
//! 仅在用户显式下载并启用后才懒加载 ONNX Runtime 会话，闲置自动释放内存。

use crate::capture::CapturedFrame;
use crate::ocr::{self, OcrOutcome};
use ort::{session::Session, value::Tensor};
use std::collections::VecDeque;
use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const DET_FILENAME: &str = "ch_PP-OCRv4_det_infer.onnx";
const REC_FILENAME: &str = "ch_PP-OCRv4_rec_infer.onnx";
const DET_PAD: u32 = 16;
const DET_MAX_SIDE: u32 = 960;
const DET_THRESH: f32 = 0.3;
const DET_BOX_THRESH: f32 = 0.5;
const DET_UNCLIP_RATIO: f32 = 1.6;
const REC_HEIGHT: u32 = 48;
const REC_MAX_WIDTH: u32 = 2048;

fn environment() -> ort::Result<&'static ort::environment::Environment> {
    static ENV: OnceLock<Result<ort::environment::Environment, String>> = OnceLock::new();
    ENV.get_or_init(|| {
        ort::init()
            .with_name("snap-translate")
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| ort::Error::new(e.clone()))
}

struct LoadedRapidOcr {
    det: Session,
    rec: Session,
    dict: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TextBox {
    pub x1: u32,
    pub y1: u32,
    pub x2: u32,
    pub y2: u32,
}

impl LoadedRapidOcr {
    fn load(model_dir: &Path) -> io::Result<Self> {
        let env = environment().map_err(|e| io::Error::other(format!("ORT init: {e}")))?;
        let det_path = model_dir.join(DET_FILENAME);
        let rec_path = model_dir.join(REC_FILENAME);
        let det = (|| -> ort::Result<Session> {
            Session::builder(env)?
                .with_intra_threads(2)?
                .with_log_level(ort::logging::LogLevel::Error)?
                .commit_from_file(&det_path)
        })()
        .map_err(|e| io::Error::other(format!("加载 OCR 检测模型失败: {e}")))?;
        let rec = (|| -> ort::Result<Session> {
            Session::builder(env)?
                .with_intra_threads(2)?
                .with_log_level(ort::logging::LogLevel::Error)?
                .commit_from_file(&rec_path)
        })()
        .map_err(|e| io::Error::other(format!("加载 OCR 识别模型失败: {e}")))?;

        let raw_dict = {
            let meta = rec
                .metadata()
                .map_err(|e| io::Error::other(format!("读取 OCR 模型元数据失败: {e}")))?;
            meta.custom("character")
                .ok_or_else(|| io::Error::other("OCR 识别模型缺少内置字典元数据 (character)"))?
        };

        let mut dict = Vec::with_capacity(7000);
        dict.push(String::new()); // CTC blank at index 0
        for line in raw_dict.lines() {
            dict.push(line.to_string());
        }
        dict.push(" ".to_string()); // space token

        Ok(Self { det, rec, dict })
    }

    fn recognize_frame(&mut self, frame: &CapturedFrame) -> io::Result<OcrOutcome> {
        let started = Instant::now();
        if frame.width == 0 || frame.height == 0 {
            return Ok(OcrOutcome {
                text: String::new(),
                latency_ms: 0,
                engine_label: "RapidOCR PP-OCRv4",
            });
        }

        let (pw, ph, padded) = pad_rgba(frame, DET_PAD);
        let mut boxes = self.detect_boxes(&padded, pw, ph)?;
        if boxes.is_empty() {
            boxes.push(TextBox {
                x1: 0,
                y1: 0,
                x2: pw,
                y2: ph,
            });
        }
        sort_boxes_reading_order(&mut boxes);

        let mut lines = Vec::with_capacity(boxes.len());
        for b in boxes {
            if b.x2 <= b.x1 || b.y2 <= b.y1 {
                continue;
            }
            if let Ok(text) = self.recognize_box(&padded, pw, b) {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    lines.push(trimmed.to_string());
                }
            }
        }

        Ok(OcrOutcome {
            text: ocr::normalize_ocr_lines(&lines),
            latency_ms: started.elapsed().as_millis() as u64,
            engine_label: "RapidOCR PP-OCRv4",
        })
    }

    fn detect_boxes(&mut self, rgba: &[u8], w: u32, h: u32) -> io::Result<Vec<TextBox>> {
        let scale = (DET_MAX_SIDE as f32 / w.max(h) as f32).min(1.0);
        let dw = (((w as f32 * scale) / 32.0).round() as u32 * 32).clamp(32, DET_MAX_SIDE);
        let dh = (((h as f32 * scale) / 32.0).round() as u32 * 32).clamp(32, DET_MAX_SIDE);

        let src = image::RgbaImage::from_raw(w, h, rgba.to_vec())
            .ok_or_else(|| io::Error::other("无效的 OCR 输入图像"))?;
        let resized = if dw != w || dh != h {
            image::imageops::resize(&src, dw, dh, image::imageops::FilterType::Triangle)
        } else {
            src
        };

        let plane = (dw as usize) * (dh as usize);
        let mut input = vec![0.0f32; 3 * plane];
        // PaddleOCR DBNet 使用 BGR 顺序 + ImageNet 均值/方差
        let mean = [0.485f32, 0.456f32, 0.406f32];
        let std = [0.229f32, 0.224f32, 0.225f32];
        let raw = resized.as_raw();
        for i in 0..plane {
            let r = raw[i * 4] as f32 / 255.0;
            let g = raw[i * 4 + 1] as f32 / 255.0;
            let b = raw[i * 4 + 2] as f32 / 255.0;
            input[i] = (b - mean[0]) / std[0];
            input[plane + i] = (g - mean[1]) / std[1];
            input[plane * 2 + i] = (r - mean[2]) / std[2];
        }

        let tensor = Tensor::from_array(([1usize, 3, dh as usize, dw as usize], input))
            .map_err(|e| io::Error::other(format!("构建检测张量失败: {e}")))?;
        let outputs = self
            .det
            .run(ort::inputs![tensor])
            .map_err(|e| io::Error::other(format!("OCR 检测推理失败: {e}")))?;
        let (shape, prob) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| io::Error::other(format!("提取检测结果失败: {e}")))?;
        if shape.len() < 4 || prob.len() < plane {
            return Ok(Vec::new());
        }

        let raw_boxes = extract_text_boxes(&prob[..plane], dw, dh, w, h);
        Ok(raw_boxes)
    }

    fn recognize_box(&mut self, rgba: &[u8], img_w: u32, b: TextBox) -> io::Result<String> {
        let cw = b.x2 - b.x1;
        let ch = b.y2 - b.y1;
        if cw == 0 || ch == 0 {
            return Ok(String::new());
        }
        let mut crop = vec![0u8; (cw as usize) * (ch as usize) * 4];
        for row in 0..ch {
            let src_off = (((b.y1 + row) as usize) * (img_w as usize) + (b.x1 as usize)) * 4;
            let dst_off = (row as usize) * (cw as usize) * 4;
            let len = (cw as usize) * 4;
            crop[dst_off..dst_off + len].copy_from_slice(&rgba[src_off..src_off + len]);
        }

        let src = image::RgbaImage::from_raw(cw, ch, crop)
            .ok_or_else(|| io::Error::other("无效的文字行裁剪"))?;
        let rec_w = ((cw as f32 * (REC_HEIGHT as f32 / ch as f32)).ceil() as u32)
            .clamp(REC_HEIGHT, REC_MAX_WIDTH);
        let resized =
            image::imageops::resize(&src, rec_w, REC_HEIGHT, image::imageops::FilterType::CatmullRom);

        let plane = (rec_w as usize) * (REC_HEIGHT as usize);
        let mut input = vec![0.0f32; 3 * plane];
        let raw = resized.as_raw();
        for i in 0..plane {
            let r = raw[i * 4] as f32 / 255.0;
            let g = raw[i * 4 + 1] as f32 / 255.0;
            let b = raw[i * 4 + 2] as f32 / 255.0;
            input[i] = (b - 0.5) / 0.5;
            input[plane + i] = (g - 0.5) / 0.5;
            input[plane * 2 + i] = (r - 0.5) / 0.5;
        }

        let tensor = Tensor::from_array(([1usize, 3, REC_HEIGHT as usize, rec_w as usize], input))
            .map_err(|e| io::Error::other(format!("构建识别张量失败: {e}")))?;
        let outputs = self
            .rec
            .run(ort::inputs![tensor])
            .map_err(|e| io::Error::other(format!("OCR 识别推理失败: {e}")))?;
        let (shape, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| io::Error::other(format!("提取识别结果失败: {e}")))?;
        if shape.len() != 3 {
            return Err(io::Error::other("OCR 识别输出维度异常"));
        }
        let steps = shape[1].max(0) as usize;
        let classes = shape[2].max(0) as usize;
        Ok(ctc_greedy_decode(logits, steps, classes, &self.dict))
    }
}

fn pad_rgba(frame: &CapturedFrame, pad: u32) -> (u32, u32, Vec<u8>) {
    let bg = if frame.rgba.len() >= 4 {
        [frame.rgba[0], frame.rgba[1], frame.rgba[2], 255]
    } else {
        [255, 255, 255, 255]
    };
    let pw = frame.width + pad * 2;
    let ph = frame.height + pad * 2;
    let mut out = vec![0u8; (pw as usize) * (ph as usize) * 4];
    for px in out.chunks_exact_mut(4) {
        px.copy_from_slice(&bg);
    }
    let src_stride = (frame.width as usize) * 4;
    let dst_stride = (pw as usize) * 4;
    for y in 0..frame.height as usize {
        let src_off = y * src_stride;
        let dst_off = (y + pad as usize) * dst_stride + (pad as usize) * 4;
        out[dst_off..dst_off + src_stride].copy_from_slice(&frame.rgba[src_off..src_off + src_stride]);
    }
    (pw, ph, out)
}

pub(crate) fn extract_text_boxes(
    prob: &[f32],
    dw: u32,
    dh: u32,
    orig_w: u32,
    orig_h: u32,
) -> Vec<TextBox> {
    let mut visited = vec![false; (dw as usize) * (dh as usize)];
    let mut queue = VecDeque::new();
    let mut boxes = Vec::new();
    let sx = orig_w as f32 / dw as f32;
    let sy = orig_h as f32 / dh as f32;

    for y in 0..dh {
        for x in 0..dw {
            let idx = (y as usize) * (dw as usize) + (x as usize);
            if visited[idx] || prob[idx] < DET_THRESH {
                continue;
            }
            visited[idx] = true;
            queue.push_back((x, y));

            let (mut min_x, mut min_y, mut max_x, mut max_y) = (x, y, x, y);
            let mut sum = 0.0f32;
            let mut count = 0usize;

            while let Some((cx, cy)) = queue.pop_front() {
                let cidx = (cy as usize) * (dw as usize) + (cx as usize);
                sum += prob[cidx];
                count += 1;
                min_x = min_x.min(cx);
                min_y = min_y.min(cy);
                max_x = max_x.max(cx);
                max_y = max_y.max(cy);

                let neighbors = [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ];
                for (nx, ny) in neighbors {
                    if nx < dw && ny < dh {
                        let nidx = (ny as usize) * (dw as usize) + (nx as usize);
                        if !visited[nidx] && prob[nidx] >= DET_THRESH {
                            visited[nidx] = true;
                            queue.push_back((nx, ny));
                        }
                    }
                }
            }

            let bw = (max_x - min_x + 1) as f32;
            let bh = (max_y - min_y + 1) as f32;
            if bw < 3.0 || bh < 3.0 || (sum / count as f32) < DET_BOX_THRESH {
                continue;
            }
            // DBNet 近似 unclip 扩边，避免裁剪掉字符边缘
            let d = (bw * bh) * DET_UNCLIP_RATIO / (2.0 * (bw + bh));
            let x1 = ((min_x as f32 - d) * sx).floor().max(0.0) as u32;
            let y1 = ((min_y as f32 - d) * sy).floor().max(0.0) as u32;
            let x2 = (((max_x + 1) as f32 + d) * sx).ceil().min(orig_w as f32) as u32;
            let y2 = (((max_y + 1) as f32 + d) * sy).ceil().min(orig_h as f32) as u32;
            if x2 > x1 + 2 && y2 > y1 + 2 {
                boxes.push(TextBox { x1, y1, x2, y2 });
            }
        }
    }

    sort_boxes_reading_order(&mut boxes);
    boxes
}

pub(crate) fn sort_boxes_reading_order(boxes: &mut [TextBox]) {
    boxes.sort_by(|a, b| {
        let ha = (a.y2.saturating_sub(a.y1)) as f32;
        let hb = (b.y2.saturating_sub(b.y1)) as f32;
        let ca = a.y1 as f32 + ha * 0.5;
        let cb = b.y1 as f32 + hb * 0.5;
        let line_tol = ha.min(hb) * 0.5;
        if (ca - cb).abs() <= line_tol {
            a.x1.cmp(&b.x1)
        } else {
            ca.partial_cmp(&cb).unwrap_or(std::cmp::Ordering::Equal)
        }
    });
}

pub(crate) fn ctc_greedy_decode(
    logits: &[f32],
    steps: usize,
    classes: usize,
    dict: &[String],
) -> String {
    let mut out = String::new();
    let mut prev_idx = 0usize;
    for t in 0..steps {
        let start = t * classes;
        let end = start + classes;
        if end > logits.len() {
            break;
        }
        let slice = &logits[start..end];
        let mut best_idx = 0usize;
        let mut best_val = f32::NEG_INFINITY;
        for (i, &v) in slice.iter().enumerate() {
            if v > best_val {
                best_val = v;
                best_idx = i;
            }
        }
        if best_idx != 0 && best_idx != prev_idx {
            if let Some(ch) = dict.get(best_idx) {
                out.push_str(ch);
            }
        }
        prev_idx = best_idx;
    }
    out
}

pub struct RapidOcrManager {
    session: Option<LoadedRapidOcr>,
    last_used: Option<Instant>,
}

impl Default for RapidOcrManager {
    fn default() -> Self {
        Self::new()
    }
}

impl RapidOcrManager {
    pub fn new() -> Self {
        Self {
            session: None,
            last_used: None,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.session.is_some()
    }

    pub fn unload_now(&mut self) {
        self.session = None;
        self.last_used = None;
    }

    pub fn reap_if_idle(&mut self, idle_secs: u64) -> bool {
        if let Some(last) = self.last_used {
            if self.session.is_some() && last.elapsed() >= Duration::from_secs(idle_secs) {
                self.unload_now();
                return true;
            }
        }
        false
    }

    pub fn recognize(&mut self, model_dir: &Path, frame: &CapturedFrame) -> io::Result<OcrOutcome> {
        if self.session.is_none() {
            self.session = Some(LoadedRapidOcr::load(model_dir)?);
        }
        self.last_used = Some(Instant::now());
        self.session
            .as_mut()
            .expect("rapid ocr loaded")
            .recognize_frame(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctc_greedy_decode_collapses_blanks_and_repeats() {
        let dict = vec![
            "".to_string(),
            "H".to_string(),
            "i".to_string(),
            "!".to_string(),
        ];
        // steps: H, H, blank, H, i, i, !
        let indices = [1usize, 1, 0, 1, 2, 2, 3];
        let mut logits = vec![0.0f32; indices.len() * 4];
        for (t, &idx) in indices.iter().enumerate() {
            logits[t * 4 + idx] = 10.0;
        }
        assert_eq!(ctc_greedy_decode(&logits, indices.len(), 4, &dict), "HHi!");
    }

    #[test]
    fn connected_components_extracts_and_sorts_text_boxes() {
        let (w, h) = (64u32, 48u32);
        let mut prob = vec![0.0f32; (w * h) as usize];
        // Second line box first in scan? No, put two boxes on the same line reversed order
        for y in 6..16 {
            for x in 36..54 {
                prob[(y * w + x) as usize] = 0.9;
            }
            for x in 6..24 {
                prob[(y * w + x) as usize] = 0.9;
            }
        }
        let boxes = extract_text_boxes(&prob, w, h, w, h);
        assert_eq!(boxes.len(), 2);
        assert!(boxes[0].x1 < boxes[1].x1);
    }
}
