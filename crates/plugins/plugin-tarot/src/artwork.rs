use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use slint::{Image, Rgba8Pixel, SharedPixelBuffer};

use crate::deck::TarotCard;

/// Resolves candidate local card directories (`assets/cards/`).
/// Supports both installed plugin layout (`<exe_dir>/assets/cards`)
/// and local cargo dev layout (`crates/plugins/plugin-tarot/assets/cards`).
pub fn local_card_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            dirs.push(parent.join("assets").join("cards"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("assets").join("cards"));
        dirs.push(
            cwd.join("crates")
                .join("plugins")
                .join("plugin-tarot")
                .join("assets")
                .join("cards"),
        );
    }
    dirs
}

/// Synchronously checks local `assets/cards/` and `card-cache/` for instant zero-latency load.
pub fn try_load_local_card_image(card: &TarotCard, cache_dir: Option<&PathBuf>) -> Option<Image> {
    if let Some((w, h, rgba)) = try_load_local_rgba(card, cache_dir) {
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
        let pixels: Vec<Rgba8Pixel> = rgba
            .chunks_exact(4)
            .map(|c| Rgba8Pixel::new(c[0], c[1], c[2], c[3]))
            .collect();
        buf.make_mut_slice().copy_from_slice(&pixels);
        return Some(Image::from_rgba8(buf));
    }
    None
}

fn try_load_local_rgba(card: &TarotCard, cache_dir: Option<&PathBuf>) -> Option<(u32, u32, Vec<u8>)> {
    // Layer 1: User-placed / bundled `assets/cards/<id>.jpg|.png`
    for dir in local_card_dirs() {
        if let Some(decoded) = try_read_card_in_dir(&dir, &card.id) {
            return Some(decoded);
        }
    }

    // Layer 2: Plugin runtime cache `data_dir/card-cache/<id>.jpg|.png`
    if let Some(dir) = cache_dir {
        if let Some(decoded) = try_read_card_in_dir(dir, &card.id) {
            return Some(decoded);
        }
    }

    None
}

fn try_read_card_in_dir(dir: &Path, card_id: &str) -> Option<(u32, u32, Vec<u8>)> {
    for ext in ["jpg", "jpeg", "png", "webp"] {
        let path = dir.join(format!("{}.{}", card_id, ext));
        if let Ok(bytes) = fs::read(&path) {
            if let Some(decoded) = decode_image_bytes(&bytes) {
                return Some(decoded);
            }
        }
    }
    None
}

/// Renders a crisp offline procedural symbolic artwork buffer matching the
/// suit/arcana fallback SVG aesthetic in lumi_1909_78.html.
pub fn render_fallback_image(card: &TarotCard, dark_mode: bool) -> Image {
    let w: u32 = 240;
    let h: u32 = 312;
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    let data = buf.make_mut_slice();

    let (bg_c, bg_e, stroke, dim) = if dark_mode {
        (
            [35u8, 42, 70],
            [12u8, 14, 25],
            [235u8, 205, 148],
            [130u8, 110, 74],
        )
    } else {
        (
            [255u8, 250, 240],
            [229u8, 213, 181],
            [122u8, 87, 36],
            [170u8, 138, 92],
        )
    };

    let cx = w as f32 / 2.0;
    let cy = h as f32 * 0.44;
    let max_d = (cx * cx + cy * cy).sqrt();

    for y in 0..h {
        for x in 0..w {
            let fx = x as f32;
            let fy = y as f32;
            let d = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() / max_d;
            let t = d.min(1.0);
            let mut r = (bg_c[0] as f32 * (1.0 - t) + bg_e[0] as f32 * t) as u8;
            let mut g = (bg_c[1] as f32 * (1.0 - t) + bg_e[1] as f32 * t) as u8;
            let mut b = (bg_c[2] as f32 * (1.0 - t) + bg_e[2] as f32 * t) as u8;

            let in_side = (x == 18 || x == w - 19) && y >= 96 && y <= h - 18;
            let in_bot = y == h - 18 && x >= 18 && x <= w - 19;
            let arch_d = ((fx - cx).powi(2) + (fy - 96.0).powi(2)).sqrt();
            let in_arch = fy <= 96.0 && (arch_d - (cx - 18.0)).abs() < 1.5;

            if in_side || in_bot || in_arch {
                r = dim[0];
                g = dim[1];
                b = dim[2];
            }

            let dx = fx - cx;
            let dy = fy - (h as f32 * 0.48);
            let dist = (dx * dx + dy * dy).sqrt();
            let hit = if card.is_major {
                let ring = (dist - 50.0).abs() < 2.0 || (dist - 32.0).abs() < 1.4;
                let star = (dx.abs() / 56.0).powf(0.55) + (dy.abs() / 56.0).powf(0.55) < 0.88
                    && (dx.abs() / 56.0).powf(0.55) + (dy.abs() / 56.0).powf(0.55) > 0.72;
                ring || star
            } else {
                match card.suit {
                    "wands" => {
                        let staff = dx.abs() < 3.0 && dy > -64.0 && dy < 76.0;
                        let tip = (dx.abs() + (dy + 72.0).abs()) < 14.0
                            && (dx.abs() + (dy + 72.0).abs()) > 10.5;
                        staff || tip
                    }
                    "cups" => {
                        let bowl = dy >= -48.0
                            && dy <= 12.0
                            && ((dx / 46.0).powi(2) + ((dy + 48.0) / 60.0).powi(2) - 1.0).abs()
                                < 0.09;
                        let rim = (dy + 48.0).abs() < 2.0 && dx.abs() <= 46.0;
                        let stem = dx.abs() < 2.4 && dy > 12.0 && dy < 66.0;
                        let base = (dy - 66.0).abs() < 2.4 && dx.abs() <= 32.0;
                        bowl || rim || stem || base
                    }
                    "swords" => {
                        let blade = dx.abs() < 5.0 && dy > -80.0 && dy < 38.0 && dx.abs() > 2.2;
                        let guard = (dy - 38.0).abs() < 2.5 && dx.abs() <= 38.0;
                        let hilt = dx.abs() < 2.5 && dy >= 38.0 && dy <= 76.0;
                        let pommel = ((dx * dx + (dy - 82.0).powi(2)).sqrt() - 7.0).abs() < 2.0;
                        blade || guard || hilt || pommel
                    }
                    _ => (dist - 54.0).abs() < 2.6 || (dist - 40.0).abs() < 1.6,
                }
            };

            if hit {
                r = stroke[0];
                g = stroke[1];
                b = stroke[2];
            }

            data[(y * w + x) as usize] = Rgba8Pixel::new(r, g, b, 255);
        }
    }

    Image::from_rgba8(buf)
}

/// 4-Layer 1909 RWS artwork loader:
/// 1. Local `assets/cards/<id>.jpg|.png`
/// 2. Runtime disk cache `data_dir/card-cache/<id>.jpg`
/// 3. Online fetch (Wikimedia -> Sacred-Texts, respecting Windows system proxy) + auto-cache
/// 4. Returns `None` so caller keeps the procedural fallback image.
pub fn fetch_rws_rgba(card: &TarotCard, cache_dir: Option<&PathBuf>) -> Option<(u32, u32, Vec<u8>)> {
    if let Some(local) = try_load_local_rgba(card, cache_dir) {
        return Some(local);
    }

    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(6))
        .timeout_read(Duration::from_secs(12))
        .try_proxy_from_env(true)
        .build();

    let urls = [card.wiki_url.as_str(), card.st_url.as_str()];
    for url in urls {
        if let Ok(resp) = agent
            .get(url)
            .set(
                "User-Agent",
                "LumiTarotPlugin/1.1 (+https://github.com/a1755252380/Lumi)",
            )
            .call()
        {
            let mut bytes = Vec::new();
            if resp.into_reader().read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
                if let Some(decoded) = decode_image_bytes(&bytes) {
                    if let Some(dir) = cache_dir {
                        let _ = fs::create_dir_all(dir);
                        let _ = fs::write(dir.join(format!("{}.jpg", card.id)), &bytes);
                    }
                    return Some(decoded);
                }
            }
        }
    }

    None
}

fn decode_image_bytes(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, rgba.into_raw()))
}
