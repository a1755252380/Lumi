//! 两个聊天窗口共用本机头像。只保存居中裁剪的缩略图，原图路径和元数据不进入聊天记录。
use super::{AppConfig, ChatHost};
use image::{ImageFormat, ImageReader, RgbaImage};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use std::{
    io::{Cursor, ErrorKind},
    path::Path,
};

fn decode(path: &Path) -> Result<RgbaImage, &'static str> {
    let mut reader = ImageReader::open(path)
        .map_err(|_| "无法打开头像图片")?
        .with_guessed_format()
        .map_err(|_| "无法识别图片格式")?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    let image = reader
        .decode()
        .map_err(|_| "图片过大或无法解码，请重新选择")?;
    Ok(image
        .resize_to_fill(128, 128, image::imageops::FilterType::Triangle)
        .into_rgba8())
}

fn update(path: &Path, action: &str) -> Result<Option<RgbaImage>, &'static str> {
    match action {
        "reset" => {
            match std::fs::remove_file(path) {
                Ok(()) => (),
                Err(e) if e.kind() == ErrorKind::NotFound => (),
                Err(_) => return Err("恢复头像失败，请重试"),
            }
            Ok(None)
        }
        "pick" => {
            let Some(source) = crate::native::pick_chat_avatar() else {
                return read(path);
            };
            let image = decode(&source)?;
            let mut bytes = Cursor::new(Vec::new());
            image
                .write_to(&mut bytes, ImageFormat::Png)
                .map_err(|_| "头像转换失败")?;
            AppConfig::atomic_write(path, bytes.get_ref()).map_err(|_| "头像保存失败，请重试")?;
            Ok(Some(image))
        }
        _ => read(path),
    }
}

fn read(path: &Path) -> Result<Option<RgbaImage>, &'static str> {
    if !path.try_exists().map_err(|_| "头像读取失败")? {
        return Ok(None);
    }
    decode(path).map(Some)
}

fn run<H: ChatHost>(ui: &H, mine: Option<bool>, action: String) {
    if ui.chat().get_avatar_busy() {
        return;
    }
    ui.chat().set_avatar_busy(true);
    ui.chat().set_avatar_problem(Default::default());
    let weak = ui.as_weak();
    let task = std::thread::Builder::new().spawn(move || {
        let root = AppConfig::data_dir();
        let results = [false, true]
            .into_iter()
            .filter(|&side| mine.is_none_or(|m| m == side))
            .map(|side| {
                let path = root.join(if side {
                    "chat-avatar-me.png"
                } else {
                    "chat-avatar-lumi.png"
                });
                (side, update(&path, &action))
            })
            .collect::<Vec<_>>();
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let chat = ui.chat();
            chat.set_avatar_busy(false);
            for (side, result) in results {
                match result {
                    Err(e) => chat.set_avatar_problem(e.into()),
                    Ok(value) => {
                        let image = value
                            .map(|rgba| {
                                Image::from_rgba8(
                                    SharedPixelBuffer::<Rgba8Pixel>::clone_from_slice(
                                        rgba.as_raw(),
                                        rgba.width(),
                                        rgba.height(),
                                    ),
                                )
                            })
                            .unwrap_or_default();
                        if side {
                            chat.set_my_avatar(image);
                        } else {
                            chat.set_lumi_avatar(image);
                        }
                    }
                }
            }
        });
    });
    if task.is_err() {
        ui.chat().set_avatar_busy(false);
        ui.chat()
            .set_avatar_problem("无法启动头像任务，请重试".into());
    }
}

pub(super) fn load<H: ChatHost>(ui: &H) {
    run(ui, None, "load".into());
}

pub(super) fn bind<H: ChatHost>(ui: &H) {
    let weak = ui.as_weak();
    ui.chat().on_avatar_action(move |mine, action| {
        if let Some(ui) = weak.upgrade() {
            run(&ui, Some(mine), action.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn loads_and_resets_thumbnail() {
        let path =
            std::env::temp_dir().join(format!("lumi-avatar-test-{}.png", std::process::id()));
        super::RgbaImage::new(32, 64).save(&path).unwrap();
        assert_eq!(
            super::read(&path).unwrap().unwrap().dimensions(),
            (128, 128)
        );
        super::update(&path, "reset").unwrap();
        assert!(super::read(&path).unwrap().is_none());
    }
}
