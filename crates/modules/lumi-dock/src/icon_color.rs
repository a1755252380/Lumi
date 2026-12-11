/// Extract a saturation-weighted accent from premultiplied BGRA8 pixels.
pub(crate) fn extract_dominant_rgb_bgra(bgra: &[u8], width: u32, height: u32) -> [u8; 3] {
    let pixel_count = (width as usize).saturating_mul(height as usize);
    if bgra.len() / 4 < pixel_count || pixel_count == 0 {
        return [56, 189, 248];
    }

    let mut r_acc = 0.0_f64;
    let mut g_acc = 0.0_f64;
    let mut b_acc = 0.0_f64;
    let mut weight_acc = 0.0_f64;

    // Limit the number of samples for large icons.
    let step = (pixel_count / 256).max(1);

    for idx in (0..pixel_count).step_by(step) {
        let offset = idx * 4;
        let a = f64::from(bgra[offset + 3]) / 255.0;
        if a < 0.35 {
            continue;
        }
        let [r, g, b] = [bgra[offset + 2], bgra[offset + 1], bgra[offset]]
            .map(|value| (f64::from(value) / a).min(255.0));

        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        let saturation = if max_c > 1.0 {
            (max_c - min_c) / max_c
        } else {
            0.0
        };
        let luminance = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;

        // Favor saturated colors over near-black and near-white pixels.
        let lum_weight = 1.0 - (2.0 * luminance - 1.0).abs().powi(2);
        let weight = a * (0.15 + saturation * 2.2) * lum_weight.max(0.15);

        r_acc += r * weight;
        g_acc += g * weight;
        b_acc += b * weight;
        weight_acc += weight;
    }

    if weight_acc <= f64::EPSILON {
        return [56, 189, 248];
    }

    [
        (r_acc / weight_acc).round().clamp(0.0, 255.0) as u8,
        (g_acc / weight_acc).round().clamp(0.0, 255.0) as u8,
        (b_acc / weight_acc).round().clamp(0.0, 255.0) as u8,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_premultiplied_bgra_and_ignores_transparent_pixels() {
        let pixels = [20, 40, 100, 128, 255, 0, 0, 0];
        assert_eq!(extract_dominant_rgb_bgra(&pixels, 2, 1), [199, 80, 40]);
        assert_eq!(extract_dominant_rgb_bgra(&pixels, 3, 1), [56, 189, 248]);
    }
}
