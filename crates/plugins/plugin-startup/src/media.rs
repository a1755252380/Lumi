use crate::{backup, UiCommand};
use lumi_sdk::storage::{atomic_write, data_dir};
use std::{
    fs,
    io::{self, Cursor, Read},
    path::Path,
    sync::Arc,
};
pub enum Asset {
    Background(Option<(u32, u32, Vec<u8>)>),
    Sound(Option<Arc<[u8]>>),
}
fn decode(path: &Path, sound: bool) -> io::Result<(Asset, Vec<u8>)> {
    let mut data = vec![];
    fs::File::open(path)?
        .take(32 * 1024 * 1024 + 1)
        .read_to_end(&mut data)?;
    if data.len() > 32 * 1024 * 1024 {
        return Err(io::Error::other("文件超过 32 MiB"));
    }
    let asset = if sound {
        let mut decoder = rodio::Decoder::new(Cursor::new(data.clone()))
            .map_err(|_| io::Error::other("请选择 WAV 或 MP3 音频"))?;
        if decoder.next().is_none() {
            return Err(io::Error::other("音频无有效采样"));
        }
        Asset::Sound(Some(Arc::from(data.clone())))
    } else {
        let reader = image::ImageReader::new(Cursor::new(&data)).with_guessed_format()?;
        let (w, h) = reader.into_dimensions().map_err(io::Error::other)?;
        if u64::from(w) * u64::from(h) > 25_000_000 {
            return Err(io::Error::other("图片超过 2500 万像素"));
        }
        let img = image::load_from_memory(&data).map_err(io::Error::other)?;
        let img = if w > 2560 || h > 1440 {
            img.thumbnail(2560, 1440)
        } else {
            img
        }
        .into_rgba8();
        Asset::Background(Some((img.width(), img.height(), img.into_raw())))
    };
    Ok((asset, data))
}
/// 资源复制到数据目录，避免登录时依赖可移动盘。解码、校验和读写都在后台完成。
pub fn update(action: i32, tx: &std::sync::mpsc::Sender<UiCommand>) -> io::Result<()> {
    let sound = action % 2 == 1;
    let dest = data_dir()?.join(if sound {
        "startup_sound.bin"
    } else {
        "startup_background.bin"
    });
    let asset = if action >= 4 {
        if !dest.try_exists()? {
            return Ok(());
        }
        decode(&dest, sound)?.0
    } else if action >= 2 {
        if dest.try_exists()? {
            fs::remove_file(dest)?
        }
        if sound {
            Asset::Sound(None)
        } else {
            Asset::Background(None)
        }
    } else {
        let filter = if sound {
            "WAV / MP3\0*.wav;*.mp3\0\0"
        } else {
            "PNG / JPEG\0*.png;*.jpg;*.jpeg\0\0"
        };
        let Some(path) = backup::pick(false, filter)? else {
            return Ok(());
        };
        let (asset, data) = decode(&path, sound)?;
        atomic_write(&dest, &data)?;
        asset
    };
    let _ = tx.send(UiCommand::Asset(asset, action < 4));
    Ok(())
}

#[test]
fn bounded_decoding() {
    let dir = std::env::temp_dir().join(format!(
        "media-{}-{}",
        std::process::id(),
        chrono::Local::now().timestamp_micros()
    ));
    fs::create_dir(&dir).unwrap();
    let p = dir.join("image.png");
    image::RgbaImage::new(10, 10).save(&p).unwrap();
    assert!(decode(&p, false).is_ok());
    let mut wav=b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x04\0\0\0".to_vec();
    wav.extend_from_slice(&[0; 4]);
    fs::write(&p, wav).unwrap();
    assert!(decode(&p, true).is_ok());
    fs::write(&p, b"invalid").unwrap();
    assert!(decode(&p, false).is_err());
    assert!(decode(&p, true).is_err());
    fs::remove_dir_all(dir).unwrap();
}
