//! 非可信封面只解码 PNG 和旧版 JPEG，SVG 只用于编译期可信素材。解码与缩放均在工作线程完成。
use super::*;
use std::{io::Read, path::PathBuf};

enum Source {
    Package(PathBuf),
    Market(String, String),
}

impl Source {
    fn load(self) -> Option<Vec<u8>> {
        match self {
            Self::Market(url, hash) => lumi_plugin_host::store::fetch_cover(&url, &hash).ok(),
            Self::Package(dir) => {
                let root = dir.canonicalize().ok()?;
                let path = root.join("assets/cover.png").canonicalize().ok()?;
                if !path.starts_with(root) || !path.is_file() {
                    return None;
                }
                let mut data = Vec::new();
                std::fs::File::open(path)
                    .ok()?
                    .take(4194305)
                    .read_to_end(&mut data)
                    .ok()?;
                (data.len() <= 4194304).then_some(data)
            }
        }
    }
}

fn thumbnail(data: &[u8]) -> Option<image::RgbaImage> {
    use image::{ImageFormat, ImageReader};
    let format = image::guess_format(data).ok()?;
    if !matches!(format, ImageFormat::Png | ImageFormat::Jpeg) {
        return None;
    }
    let mut reader = ImageReader::with_format(io::Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(2304);
    limits.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(limits);
    let img = reader.decode().ok()?;
    Some(img.thumbnail(768, 432).into_rgba8())
}

pub(super) fn installed(ui: &SettingsCenter, entries: &[Entry]) {
    let jobs = entries
        .iter()
        .filter_map(|entry| {
            let file = &entry.icon.as_ref()?.cover.as_ref()?["file"];
            if file != "assets/cover.png" || !lumi_sdk::valid_id(&entry.id) {
                return None;
            }
            let dir = if entry.package_dir.is_absolute() {
                entry.package_dir.clone()
            } else {
                lumi_core::config::AppConfig::data_dir()
                    .join("plugins")
                    .join(&entry.id)
            };
            Some((entry.id.clone(), Source::Package(dir)))
        })
        .collect();
    start(ui, false, jobs);
}

pub(super) fn market(ui: &SettingsCenter, entries: &[StorePlugin]) {
    let jobs = entries
        .iter()
        .filter_map(|entry| {
            let file = &entry.icon.cover.as_ref()?["file"];
            Some((
                entry.id.clone(),
                Source::Market(
                    file["url"].as_str()?.into(),
                    file["sha256"].as_str()?.into(),
                ),
            ))
        })
        .collect();
    start(ui, true, jobs);
}

fn start(ui: &SettingsCenter, market: bool, jobs: Vec<(String, Source)>) {
    let ext = ui.global::<Extensions>();
    let generation = if market {
        let n = ext.get_market_generation().wrapping_add(1);
        ext.set_market_generation(n);
        n
    } else {
        let n = ext.get_installed_generation().wrapping_add(1);
        ext.set_installed_generation(n);
        n
    };
    if jobs.is_empty() {
        return;
    }
    let weak = ui.as_weak();
    thread::spawn(move || {
        for (id, source) in jobs {
            let Some(img) = source.load().and_then(|data| thumbnail(&data)) else {
                continue;
            };
            // 换源、升级或卸载后旧任务不能写回新列表。
            let (tx, rx) = mpsc::channel();
            if weak
                .upgrade_in_event_loop(move |ui| {
                    let ext = ui.global::<Extensions>();
                    if generation
                        != (if market {
                            ext.get_market_generation()
                        } else {
                            ext.get_installed_generation()
                        })
                    {
                        return;
                    }
                    let cover = Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
                        img.as_raw(),
                        img.width(),
                        img.height(),
                    ));
                    macro_rules! update {
                        ($model:expr) => {{
                            let list = $model;
                            if let Some(i) = list.iter().position(|r| r.id == id.as_str())
                                && let Some(mut row) = list.row_data(i)
                            {
                                row.cover_image = cover.clone();
                                list.set_row_data(i, row);
                            }
                        }};
                    }
                    if market {
                        update!(ext.get_store_entries());
                        update!(ext.get_store_rows());
                        update!(ext.get_upgrades());
                    } else {
                        update!(ext.get_entries());
                        update!(ext.get_entry_rows());
                    }
                    if ext.get_detail_open() && (ext.get_active_tab() == 1) == market {
                        let mut detail = ext.get_detail_plugin();
                        if detail.id == id.as_str() {
                            detail.cover_image = cover;
                            ext.set_detail_plugin(detail);
                        }
                    }
                    let _ = tx.send(());
                })
                .is_err()
                || rx.recv_timeout(Duration::from_secs(5)).is_err()
            {
                break;
            }
        }
    });
}

#[cfg(test)]
pub(super) fn preview(id: &str) -> Image {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../plugins/plugin-{id}"));
    let img = thumbnail(&Source::Package(dir).load().unwrap()).unwrap();
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(
        img.as_raw(),
        img.width(),
        img.height(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_large_cover_and_rejects_invalid_data() {
        let data = include_bytes!("../../../../plugins/plugin-snap-translate/assets/cover.png");
        assert_eq!(thumbnail(data).unwrap().dimensions(), (768, 432));
        assert!(thumbnail(b"broken").is_none());
    }
}
