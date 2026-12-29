//! Windows 原生离线 OCR（Windows.Media.Ocr WinRT）
//! 0 MB 额外模型体积，纯离线运行；已适配 windows 0.58 的 4 参数 SoftwareBitmap 接口。

use crate::capture::CapturedFrame;
use std::io;

#[derive(Debug, Clone)]
pub struct OcrOutcome {
    pub text: String,
    pub latency_ms: u64,
}

#[cfg(windows)]
mod win_ocr {
    use super::*;
    use std::time::Instant;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream};

    pub fn recognize_rgba(frame: &CapturedFrame) -> io::Result<OcrOutcome> {
        let started = Instant::now();
        let engine = OcrEngine::TryCreateFromUserProfileLanguages()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("OcrEngine init: {e}")))?;

        let stream = InMemoryRandomAccessStream::new()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let writer = DataWriter::CreateDataWriter(&stream)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        writer
            .WriteBytes(&frame.rgba)
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let buffer = writer
            .DetachBuffer()
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;

        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(
            &buffer,
            BitmapPixelFormat::Rgba8,
            frame.width as i32,
            frame.height as i32,
        )
        .map_err(|e| io::Error::new(io::ErrorKind::Other, format!("SoftwareBitmap: {e}")))?;

        let result = engine
            .RecognizeAsync(&bitmap)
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

        let cleaned = normalize_ocr_lines(&collected);
        Ok(OcrOutcome {
            text: cleaned,
            latency_ms: started.elapsed().as_millis() as u64,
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
    })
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
}
