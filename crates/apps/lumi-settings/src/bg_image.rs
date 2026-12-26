//! 设置中心自定义背景照片异步解码与分级模糊管线。
//! 所有文件读取、缩放和模糊均在工作线程完成，禁止阻塞 UI 线程。

use std::path::Path;

use image::imageops::{self, FilterType};
use slint::{Rgba8Pixel, SharedPixelBuffer};

/// 单张自定义背景照片文件大小上限（32 MB），防止误选超大文件导致内存飙升。
const MAX_BACKGROUND_BYTES: u64 = 32 * 1024 * 1024;
const RAW_MAX_WIDTH: u32 = 1600;
const RAW_MAX_HEIGHT: u32 = 1000;
const SOFT_MAX_WIDTH: u32 = 480;
const SOFT_MAX_HEIGHT: u32 = 300;
const FROSTED_MAX_WIDTH: u32 = 320;
const FROSTED_MAX_HEIGHT: u32 = 200;

/// 跨线程传递的 RGBA8 像素缓冲。
#[derive(Clone)]
pub struct RawRgba {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

impl RawRgba {
    pub fn to_slint_image(&self) -> slint::Image {
        let buf = SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
            &self.pixels,
            self.width,
            self.height,
        );
        slint::Image::from_rgba8(buf)
    }
}

/// 解码并预生成三档画质的背景图，分别服务原图/液态玻璃轻柔模糊/亚克力与无界重度磨砂。
pub struct LoadedBackground {
    pub path: String,
    pub filename: String,
    pub raw: RawRgba,
    pub soft_blur: RawRgba,
    pub frosted_blur: RawRgba,
}

fn fit_dimensions(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (1, 1);
    }
    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    (
        ((w as f32 * scale).round() as u32).max(1),
        ((h as f32 * scale).round() as u32).max(1),
    )
}

fn into_raw(img: image::RgbaImage) -> RawRgba {
    let (width, height) = img.dimensions();
    RawRgba {
        width,
        height,
        pixels: img.into_raw(),
    }
}

/// 在工作线程安全读取并预处理用户导入的自定义背景照片。
pub fn load_background_image(path: &Path) -> Result<LoadedBackground, String> {
    let meta = std::fs::metadata(path).map_err(|_| "所选图片文件不存在或无法读取".to_string())?;
    if !meta.is_file() {
        return Err("请选择有效的图片文件".to_string());
    }
    if meta.len() == 0 {
        return Err("图片文件为空，请重新选择".to_string());
    }
    if meta.len() > MAX_BACKGROUND_BYTES {
        return Err("图片文件超过 32 MB，请选择更小的照片".to_string());
    }

    let reader = image::ImageReader::open(path)
        .map_err(|_| "无法打开所选图片文件".to_string())?
        .with_guessed_format()
        .map_err(|_| "无法识别图片格式，请使用 PNG/JPG/WebP/BMP".to_string())?;
    let decoded = reader
        .decode()
        .map_err(|_| "图片解码失败，文件可能已损坏或格式不受支持".to_string())?;

    let (src_w, src_h) = (decoded.width(), decoded.height());
    let (raw_w, raw_h) = fit_dimensions(src_w, src_h, RAW_MAX_WIDTH, RAW_MAX_HEIGHT);
    let raw_img = if raw_w != src_w || raw_h != src_h {
        decoded.resize_exact(raw_w, raw_h, FilterType::Triangle).to_rgba8()
    } else {
        decoded.to_rgba8()
    };

    let (soft_w, soft_h) = fit_dimensions(raw_w, raw_h, SOFT_MAX_WIDTH, SOFT_MAX_HEIGHT);
    let soft_small = imageops::resize(&raw_img, soft_w, soft_h, FilterType::Triangle);
    let soft_blur = imageops::blur(&soft_small, 4.5);

    let (frost_w, frost_h) = fit_dimensions(raw_w, raw_h, FROSTED_MAX_WIDTH, FROSTED_MAX_HEIGHT);
    let frost_small = imageops::resize(&soft_small, frost_w, frost_h, FilterType::Triangle);
    let frosted_blur = imageops::blur(&frost_small, 11.0);

    let filename = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("自定义背景")
        .to_string();

    Ok(LoadedBackground {
        path: path.to_string_lossy().into_owned(),
        filename,
        raw: into_raw(raw_img),
        soft_blur: into_raw(soft_blur),
        frosted_blur: into_raw(frosted_blur),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn loads_and_generates_three_background_variants() {
        let dir = std::env::temp_dir().join(format!("lumi-bg-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("sample_photo.png");
        let img = ImageBuffer::from_fn(640, 400, |x, y| {
            Rgba([
                ((x * 255) / 640) as u8,
                ((y * 255) / 400) as u8,
                180,
                255,
            ])
        });
        img.save(&file).unwrap();

        let loaded = load_background_image(&file).unwrap();
        assert_eq!(loaded.filename, "sample_photo.png");
        assert_eq!((loaded.raw.width, loaded.raw.height), (640, 400));
        assert!(loaded.soft_blur.width <= SOFT_MAX_WIDTH);
        assert!(loaded.frosted_blur.width <= FROSTED_MAX_WIDTH);
        assert_eq!(
            loaded.raw.pixels.len(),
            (loaded.raw.width * loaded.raw.height * 4) as usize
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_missing_and_corrupt_files() {
        let missing = std::env::temp_dir().join("lumi-bg-nonexistent-12345.png");
        assert!(load_background_image(&missing).is_err());

        let corrupt = std::env::temp_dir().join(format!("lumi-bg-corrupt-{}.png", std::process::id()));
        std::fs::write(&corrupt, b"not a valid image").unwrap();
        assert!(load_background_image(&corrupt).is_err());
        let _ = std::fs::remove_file(&corrupt);
    }
}
