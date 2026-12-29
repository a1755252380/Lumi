//! Windows 原生离线 OCR（Windows.Media.Ocr WinRT）
//! 0 MB 额外模型体积，纯离线运行；对小图进行 CatmullRom 放大、灰度去彩边、暗底反色与留白填充以提升识别率。

use crate::capture::CapturedFrame;
use crate::models;
use crate::ocr_rapid::RapidOcrManager;
use crate::storage_paths::PluginDirs;
use std::io;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone)]
pub struct OcrOutcome {
    pub text: String,
    pub latency_ms: u64,
    pub engine_label: &'static str,
}

/// 预处理裁剪帧：按高度自适应放大/超限缩放、去 ClearType 彩边、暗底反色、对比度拉伸与四周留白。
pub fn prepare_for_ocr(frame: &CapturedFrame, max_dim: u32) -> (u32, u32, Vec<u8>) {
    if frame.width == 0 || frame.height == 0 || max_dim == 0 {
        return (0, 0, Vec::new());
    }
    let expected = (frame.width as usize) * (frame.height as usize) * 4;
    if frame.rgba.len() < expected {
        return (0, 0, Vec::new());
    }

    let pad = 24u32;
    let fit_max = max_dim.saturating_sub(pad * 2).max(16);

    let (tw, th) = if frame.width > max_dim || frame.height > max_dim {
        let ratio = (max_dim as f32 / frame.width as f32).min(max_dim as f32 / frame.height as f32);
        (
            ((frame.width as f32 * ratio).round() as u32).clamp(1, max_dim),
            ((frame.height as f32 * ratio).round() as u32).clamp(1, max_dim),
        )
    } else {
        let desired_scale: u32 = if frame.height < 48 {
            3
        } else if frame.height < 120 || frame.width < 320 {
            2
        } else {
            1
        };
        if desired_scale > 1 {
            let max_s = (fit_max as f32 / frame.width as f32)
                .min(fit_max as f32 / frame.height as f32)
                .max(1.0);
            let s = (desired_scale as f32).min(max_s);
            (
                ((frame.width as f32 * s).round() as u32).clamp(1, max_dim),
                ((frame.height as f32 * s).round() as u32).clamp(1, max_dim),
            )
        } else {
            (frame.width, frame.height)
        }
    };

    let resized_rgba = if tw != frame.width || th != frame.height {
        if let Some(src) =
            image::RgbaImage::from_raw(frame.width, frame.height, frame.rgba[..expected].to_vec())
        {
            image::imageops::resize(&src, tw, th, image::imageops::FilterType::CatmullRom)
                .into_raw()
        } else {
            return (frame.width, frame.height, frame.rgba[..expected].to_vec());
        }
    } else {
        frame.rgba[..expected].to_vec()
    };

    // 采样边框与中点像素估算背景亮度（区分浅底黑字与暗底白字）
    let sample_points = [
        (0u32, 0u32),
        (tw.saturating_sub(1), 0),
        (0, th.saturating_sub(1)),
        (tw.saturating_sub(1), th.saturating_sub(1)),
        (tw / 2, 0),
        (tw / 2, th.saturating_sub(1)),
        (0, th / 2),
        (tw.saturating_sub(1), th / 2),
    ];
    let mut luma_sum = 0.0f32;
    for &(sx, sy) in &sample_points {
        let off = ((sy as usize) * (tw as usize) + (sx as usize)) * 4;
        let r = resized_rgba[off] as f32;
        let g = resized_rgba[off + 1] as f32;
        let b = resized_rgba[off + 2] as f32;
        luma_sum += 0.299 * r + 0.587 * g + 0.114 * b;
    }
    let avg_bg = luma_sum / sample_points.len() as f32;
    let invert = avg_bg < 110.0;
    let norm_bg = if invert { 255.0 - avg_bg } else { avg_bg };

    let use_pad = tw.saturating_add(pad * 2) <= max_dim && th.saturating_add(pad * 2) <= max_dim;
    let actual_pad = if use_pad { pad } else { 0 };
    let ow = tw + actual_pad * 2;
    let oh = th + actual_pad * 2;

    // 简单对比度拉伸（保留抗锯齿灰度边缘，避免二值化破坏笔画）
    let stretch = |mut v: f32| -> u8 {
        if invert {
            v = 255.0 - v;
        }
        let low = 24.0f32;
        let high = (norm_bg - 10.0).max(160.0);
        let mapped = ((v - low) / (high - low) * 255.0).clamp(0.0, 255.0);
        mapped.round() as u8
    };
    let pad_byte = stretch(avg_bg);

    let mut out = vec![pad_byte; (ow as usize) * (oh as usize) * 4];
    for px in out.chunks_exact_mut(4) {
        px[3] = 255;
    }

    for y in 0..th {
        let src_row = (y as usize) * (tw as usize) * 4;
        let dst_row = ((y + actual_pad) as usize) * (ow as usize) * 4 + (actual_pad as usize) * 4;
        for x in 0..tw {
            let s = src_row + (x as usize) * 4;
            let d = dst_row + (x as usize) * 4;
            let r = resized_rgba[s] as f32;
            let g = resized_rgba[s + 1] as f32;
            let b = resized_rgba[s + 2] as f32;
            let v = stretch(0.299 * r + 0.587 * g + 0.114 * b);
            out[d] = v;
            out[d + 1] = v;
            out[d + 2] = v;
            out[d + 3] = 255;
        }
    }

    (ow, oh, out)
}

#[cfg(windows)]
mod win_ocr {
    use super::*;
    use std::time::Instant;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};
    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};

    fn collect_lines(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> io::Result<String> {
        let result = engine
            .RecognizeAsync(bitmap)
            .and_then(|op| op.get())
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("OCR recognize: {e}")))?;

        let lines = result
            .Lines()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

        let mut collected = Vec::new();
        for i in 0..lines.Size().unwrap_or(0) {
            if let Ok(line) = lines.GetAt(i) {
                if let Ok(txt) = line.Text() {
                    let s = txt.to_string();
                    if !s.trim().is_empty() {
                        collected.push(s);
                    }
                }
            }
        }
        Ok(normalize_ocr_lines(&collected))
    }

    fn build_candidate_engines() -> io::Result<Vec<OcrEngine>> {
        let mut engines = Vec::new();
        let mut seen_tags = Vec::new();

        if let Ok(primary) = OcrEngine::TryCreateFromUserProfileLanguages() {
            if let Ok(lang) = primary.RecognizerLanguage() {
                if let Ok(tag) = lang.LanguageTag() {
                    seen_tags.push(tag.to_string().to_lowercase());
                }
            }
            engines.push(primary);
        }

        if let Ok(langs) = OcrEngine::AvailableRecognizerLanguages() {
            let count = langs.Size().unwrap_or(0);
            let mut preferred = Vec::new();
            let mut others = Vec::new();
            for i in 0..count {
                if let Ok(lang) = langs.GetAt(i) {
                    let tag = lang
                        .LanguageTag()
                        .map(|t| t.to_string().to_lowercase())
                        .unwrap_or_default();
                    if seen_tags.contains(&tag) {
                        continue;
                    }
                    if tag.starts_with("zh") || tag.starts_with("en") {
                        preferred.push((tag, lang));
                    } else {
                        others.push((tag, lang));
                    }
                }
            }
            for (tag, lang) in preferred.into_iter().chain(others) {
                if let Ok(eng) = OcrEngine::TryCreateFromLanguage(&lang) {
                    seen_tags.push(tag);
                    engines.push(eng);
                    if engines.len() >= 2 {
                        break;
                    }
                }
            }
        }

        if engines.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "系统未安装 Windows OCR 语言包，请在系统设置→时间和语言中添加中文或英文语言包",
            ));
        }
        Ok(engines)
    }

    pub fn recognize_rgba(frame: &CapturedFrame) -> io::Result<OcrOutcome> {
        let started = Instant::now();
        // 在工作线程初始化 MTA，确保 WinRT 异步 OCR 不会被 UI 线程消息泵阻塞
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }

        let engines = build_candidate_engines()?;
        let max_dim = OcrEngine::MaxImageDimension().unwrap_or(2600).max(512);
        let (pw, ph, rgba) = prepare_for_ocr(frame, max_dim);
        if pw == 0 || ph == 0 || rgba.is_empty() {
            return Ok(OcrOutcome {
                text: String::new(),
                latency_ms: started.elapsed().as_millis() as u64,
                engine_label: "WinRT OCR",
            });
        }

        let stream = InMemoryRandomAccessStream::new()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let writer = DataWriter::CreateDataWriter(&stream)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        writer
            .WriteBytes(&rgba)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Rgba8,
            pw as i32,
            ph as i32,
        )
        .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("SoftwareBitmap: {e}")))?;

        let mut last_err = None;
        for engine in &engines {
            match collect_lines(engine, &bitmap) {
                Ok(text) if !text.trim().is_empty() => {
                    return Ok(OcrOutcome {
                        text,
                        latency_ms: started.elapsed().as_millis() as u64,
                        engine_label: "WinRT OCR",
                    });
                }
                Ok(_) => {}
                Err(e) => last_err = Some(e),
            }
        }

        if let Some(e) = last_err {
            return Err(e);
        }
        Ok(OcrOutcome {
            text: String::new(),
            latency_ms: started.elapsed().as_millis() as u64,
            engine_label: "WinRT OCR",
        })
    }
}

pub fn normalize_ocr_lines(lines: &[String]) -> String {
    let mut out = String::new();
    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if idx > 0 && !out.is_empty() {
            let prev_cjk = out.chars().last().map(is_cjk).unwrap_or(false);
            let next_cjk = trimmed.chars().next().map(is_cjk).unwrap_or(false);
            if !(prev_cjk && next_cjk) {
                out.push(' ');
            }
        }
        out.push_str(trimmed);
    }
    out
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0x3000..=0x303F | 0xFF00..=0xFFEF)
}

/// 仅统计汉字字符，避免 OCR 误识别的单个中文标点（如 `《`）导致整段英文被误判为中文。
pub fn is_hanzi(c: char) -> bool {
    matches!(c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF)
}

pub fn contains_cjk(text: &str) -> bool {
    let mut hanzi = 0usize;
    let mut latin = 0usize;
    for c in text.chars() {
        if is_hanzi(c) {
            hanzi += 1;
        } else if c.is_ascii_alphabetic() {
            latin += 1;
        }
    }
    hanzi > 0 && (latin == 0 || hanzi * 3 >= latin)
}

#[cfg(windows)]
pub fn recognize(frame: &CapturedFrame) -> io::Result<OcrOutcome> {
    win_ocr::recognize_rgba(frame)
}

#[cfg(not(windows))]
pub fn recognize(_frame: &CapturedFrame) -> io::Result<OcrOutcome> {
    Ok(OcrOutcome {
        text: String::new(),
        latency_ms: 0,
        engine_label: "WinRT OCR",
    })
}

/// 优先使用已启用且已安装的 RapidOCR PP-OCRv4 (ONNX)，不可用或失败时回退至 Windows 原生 OCR。
pub fn recognize_auto(
    frame: &CapturedFrame,
    dirs: Option<&PluginDirs>,
    rapid_enabled: bool,
    rapid_mgr: &Arc<Mutex<RapidOcrManager>>,
) -> io::Result<OcrOutcome> {
    if rapid_enabled {
        if let Some(d) = dirs.filter(|d| models::is_rapid_ocr_installed(d)) {
            let model_dir = models::rapid_ocr_dir(d);
            if let Ok(mut mgr) = rapid_mgr.lock() {
                match mgr.recognize(&model_dir, frame) {
                    Ok(out) => return Ok(out),
                    Err(e) => {
                        eprintln!("[snap-translate] RapidOCR failed, fallback to WinRT: {e}");
                    }
                }
            }
        }
    }
    recognize(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contains_cjk_ignores_stray_cjk_punctuation() {
        assert!(!contains_cjk("《 Increase brother please"));
        assert!(!contains_cjk("Increase brother please"));
        assert!(contains_cjk("你好世界"));
        assert!(contains_cjk("Hello 世界"));
    }

    #[test]
    fn prepare_for_ocr_upscales_and_pads_small_crop() {
        let frame = CapturedFrame {
            origin_x: 0,
            origin_y: 0,
            width: 40,
            height: 20,
            rgba: vec![245; 40 * 20 * 4],
        };
        let (w, h, rgba) = prepare_for_ocr(&frame, 2600);
        assert_eq!((w, h), (40 * 3 + 48, 20 * 3 + 48));
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
    }

    #[test]
    fn prepare_for_ocr_inverts_dark_background() {
        let mut rgba = Vec::with_capacity(40 * 20 * 4);
        for _ in 0..(40 * 20) {
            rgba.extend_from_slice(&[20, 20, 20, 255]);
        }
        let frame = CapturedFrame {
            origin_x: 0,
            origin_y: 0,
            width: 40,
            height: 20,
            rgba,
        };
        let (_w, _h, out) = prepare_for_ocr(&frame, 2600);
        // 暗底反色后背景应接近白色
        assert!(out[0] > 200);
    }

    #[test]
    fn prepare_for_ocr_downscales_oversized_crop() {
        let frame = CapturedFrame {
            origin_x: 0,
            origin_y: 0,
            width: 4000,
            height: 2000,
            rgba: vec![255; 4000 * 2000 * 4],
        };
        let (w, h, rgba) = prepare_for_ocr(&frame, 2600);
        assert!(w <= 2600 && h <= 2600);
        assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
    }
}
