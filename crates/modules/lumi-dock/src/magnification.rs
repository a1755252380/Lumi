use std::f32::consts::PI;

pub(crate) fn viewport_scale(size: [f32; 2], limits: [f32; 2]) -> f32 {
    (limits[0] / size[0]).min(limits[1] / size[1]).clamp(0.001, 1.0)
}

pub(crate) fn cosine_scale(distance: f32, radius: f32, maximum: f32) -> f32 {
    let normalized = (distance.abs() / radius).min(1.0);
    1.0 + (maximum - 1.0) * 0.5 * (1.0 + (PI * normalized).cos())
}

pub(crate) fn grid_scale(
    cursor: (f32, f32),
    center: (f32, f32),
    cell_step: f32,
    maximum: f32,
) -> f32 {
    let distance = (cursor.0 - center.0).hypot(cursor.1 - center.1);
    cosine_scale(distance, cell_step * 1.85, maximum)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wave_peaks_at_hover_and_falls_off_symmetrically() {
        let scale = |distance| cosine_scale(distance, 2.4, 1.6);
        assert_eq!(scale(0.0), 1.6);
        assert!(scale(0.0) > scale(1.0) && scale(1.0) > scale(2.0));
        assert_eq!(scale(1.0), scale(-1.0));
        assert_eq!(scale(3.0), 1.0);
    }

    #[test]
    fn grid_wave_reaches_neighbors_on_both_axes() {
        let scale = |center| grid_scale((1.0, 0.0), center, 1.0, 1.4);
        assert_eq!(scale((1.0, 1.0)), scale((2.0, 0.0)));
        assert!(scale((1.0, 1.0)) > 1.05);
        assert!(scale((2.0, 1.0)) < scale((1.0, 1.0)));
        assert_eq!(scale((5.0, 1.0)), 1.0);
    }

    #[test]
    fn viewport_fits_both_axes_without_upscaling() {
        assert_eq!(viewport_scale([500.0, 100.0], [800.0, 120.0]), 1.0);
        assert_eq!(viewport_scale([500.0, 100.0], [400.0, 50.0]), 0.5);
    }
}
