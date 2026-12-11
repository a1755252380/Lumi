use std::{
    fs::File,
    io::{BufReader, Cursor, Read},
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::{Path, PathBuf},
    sync::Arc,
};

use lumi_core::event::ArtworkBitmap;
use lumi_sdk::slots::IconRef;
use image::{ImageReader, Limits};
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{GetFinalPathNameByHandleW, VOLUME_NAME_DOS},
};

const MAX_BYTES: u64 = 256 * 1024;

pub(crate) fn load(assets: &Path, icon: &IconRef) -> Option<Arc<ArtworkBitmap>> {
    let IconRef::Asset(relative) = icon else {
        return None;
    };
    icon.validate().ok()?;
    let path = assets.join(relative).canonicalize().ok()?;
    if !path.starts_with(assets) || !path.is_file() {
        return None;
    }
    let file = File::open(&path).ok()?;
    // 打开后再次核对文件句柄，防止在路径检查与打开之间替换目录联接或符号链接。
    let mut buffer = vec![0; 32_768];
    let len = unsafe {
        GetFinalPathNameByHandleW(HANDLE(file.as_raw_handle()), &mut buffer, VOLUME_NAME_DOS)
    } as usize;
    if len == 0
        || len >= buffer.len()
        || PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])) != path
    {
        return None;
    }
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    BufReader::new(file)
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_BYTES {
        return None;
    }
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    if !matches!(
        reader.format(),
        Some(image::ImageFormat::Png | image::ImageFormat::Jpeg)
    ) {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(256);
    limits.max_image_height = Some(256);
    limits.max_alloc = Some(1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    let mut pixels = image.into_raw();
    for rgba in pixels.chunks_exact_mut(4) {
        let [r, g, b, a] = [rgba[0], rgba[1], rgba[2], rgba[3]];
        let premultiply = |channel| ((u16::from(channel) * u16::from(a) + 127) / 255) as u8;
        rgba.copy_from_slice(&[premultiply(b), premultiply(g), premultiply(r), a]);
    }
    Some(Arc::new(ArtworkBitmap {
        width,
        height,
        pixels,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn assets_are_bounded_before_decode() {
        let package = tempfile::tempdir().unwrap();
        let assets = package.path().canonicalize().unwrap().join("assets");
        std::fs::create_dir(&assets).unwrap();
        let path = assets.join("badge.png");
        image::RgbaImage::from_pixel(1, 1, image::Rgba([250, 100, 50, 128]))
            .save(&path)
            .unwrap();
        let icon = IconRef::Asset("badge.png".into());
        assert_eq!(load(&assets, &icon).unwrap().pixels, [25, 50, 125, 128]);
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_len(MAX_BYTES + 1)
            .unwrap();
        assert!(load(&assets, &icon).is_none());
        assert!(load(&assets, &IconRef::Asset("../badge.png".into())).is_none());
    }
}
