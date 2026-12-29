use std::fs;
use std::path::{Path, PathBuf};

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

/// 只在后台读取本地牌面，资源缺失或损坏时由界面保留符纹底图。
pub fn load_card_rgba(card: &TarotCard) -> Option<(u32, u32, Vec<u8>)> {
    local_card_dirs()
        .iter()
        .find_map(|dir| try_read_card_in_dir(dir, &card.id))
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
                        let bowl = (-48.0..=12.0).contains(&dy)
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
                        let hilt = dx.abs() < 2.5 && (38.0..=76.0).contains(&dy);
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

fn decode_image_bytes(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Some((w, h, rgba.into_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_deck_decodes_without_network_or_cache() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/cards");
        let deck = crate::deck::build_base_deck();
        assert_eq!(deck.len(), 78);
        let mut ids = std::collections::HashSet::new();
        for card in &deck {
            assert!(ids.insert(&card.id));
            let (w, h, _) = try_read_card_in_dir(&dir, &card.id)
                .unwrap_or_else(|| panic!("缺少或无法解码牌面 {}", card.id));
            assert!(h > w && w > 0, "{}", card.id);
            assert!(load_card_rgba(card).is_some(), "{}", card.id);
        }
    }
}
