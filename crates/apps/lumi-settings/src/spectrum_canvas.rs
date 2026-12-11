use lumi_core::config::{MAX_SPECTRUM_BARS, Visualizer};
use slint::{Image, Rgba8Pixel, SharedPixelBuffer};
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Rect,
    SpreadMode, Stroke, Transform,
};

const WIDTH: u32 = 640;
const HEIGHT: u32 = 136;

pub struct SpectrumCanvas {
    frame: Pixmap,
}

impl SpectrumCanvas {
    pub fn new() -> Self {
        Self { frame: Pixmap::new(WIDTH, HEIGHT).expect("valid preview dimensions") }
    }

    pub fn draw(&mut self, visualizer: &Visualizer, t: f32, dark: bool) -> Image {
        self.frame.fill(Color::TRANSPARENT);
        let style = visualizer.style.as_str();
        let (primary, secondary) = palette(visualizer, dark);
        let width = WIDTH as f32;
        let height = HEIGHT as f32;
        let borderless = visualizer.is_borderless();
        let mirrored = matches!(style, "mirror_bars" | "mirror_dots" | "mirror_ribbon");
        let count = visualizer.bar_count.clamp(8, MAX_SPECTRUM_BARS);
        let baseline = if style == "floating_bars" { height * 0.75 } else { height - 3.0 };
        let opacity = if borderless { visualizer.opacity } else { 0.9 };
        let extent = if borderless { (visualizer.height_px / 190.0).clamp(0.4, 1.75) * 70.0 } else { 86.0 };
        let energy = |x: f32| {
            let wave = (x * 14.0 + t * 3.4).sin() * 0.5 + 0.5;
            let pulse = (x * 23.0 - t * 6.0).cos() * 0.5 + 0.5;
            let outer = (x * 6.4 - t * 2.0).cos().abs();
            let gain = if borderless || mirrored { visualizer.sensitivity / 1.25 } else { 1.0 };
            (0.13 + wave * 0.54 + pulse * 0.17 + outer * 0.14) * gain
        };
        let feather = |x: f32| {
            if borderless && visualizer.edge_feather_ratio > 0.0 {
                let v = (x.min(1.0 - x) / visualizer.edge_feather_ratio).clamp(0.0, 1.0);
                v * v * (3.0 - 2.0 * v)
            } else { 1.0 }
        };

        match style {
            "mirror_bars" | "mirror_dots" | "mirror_ribbon" => {
                let step = width / count as f32;
                let bar_width = (step * 0.56).min(14.0);
                let extent = height * 0.5 - 6.0;
                for (direction, alpha) in [(-1.0, visualizer.opacity), (1.0, visualizer.opacity * 0.62)] {
                    let baseline = height * 0.5 + direction * 2.0;
                    let bar_height = |x| energy(x).clamp(0.0, 1.0) * extent;
                    if style == "mirror_ribbon" {
                        let points = (0..=96).map(|i| {
                            let x = i as f32 / 96.0;
                            let taper = (x.min(1.0 - x) * 10.0).min(1.0);
                            (x * width, baseline + direction * bar_height(x) * taper)
                        }).collect::<Vec<_>>();
                        stroke_wave(&mut self.frame, &points, primary, alpha, 1.8);
                        continue;
                    }
                    for index in 0..count {
                        let nx = (index as f32 + 0.5) / count as f32;
                        let x = nx * width;
                        let height = bar_height(nx);
                        if style == "mirror_dots" {
                            let dot = (bar_width * 0.5).min(2.3);
                            let spacing = (dot * 2.7).max(4.0);
                            for level in 0..(height / spacing).ceil() as u32 {
                                let y = baseline + direction * (dot + level as f32 * spacing);
                                glow(&mut self.frame, x, y, dot, dot, primary, alpha);
                            }
                        } else {
                            let tip = baseline + direction * height;
                            rect(&mut self.frame, x - bar_width * 0.5, tip.min(baseline), bar_width, height, primary, alpha);
                        }
                    }
                }
            }
            "aurora_wave" | "wave" | "aurora_tide" | "twin_ribbons" => {
                let layers = if style == "aurora_tide" { 3 } else { 2 };
                for layer in 0..layers {
                    let samples = (0..=96).map(|i| {
                        let x = i as f32 / 96.0;
                        let phase = layer as f32 * 1.45;
                        let waves = 0.58 + 0.31 * (x * 13.0 + phase + t * (1.9 + phase * 0.3)).sin();
                        let y = baseline - waves * energy(x).min(1.0) * extent * feather(x) * (0.82 + 0.12 * layer as f32);
                        (x * width, y.max(3.0))
                    }).collect::<Vec<_>>();
                    let hue = if layer % 2 == 0 { primary } else { secondary };
                    if style != "twin_ribbons" {
                        fill_wave(&mut self.frame, &samples, baseline, hue, opacity * (0.44 + 0.12 * layer as f32));
                    }
                    stroke_wave(&mut self.frame, &samples, hue, opacity * 0.82, if style == "twin_ribbons" { 2.1 } else { 1.5 });
                }
            }
            "breathing_halo" => {
                for i in 0..7 {
                    let phase = t * 1.6 + i as f32 * 1.1;
                    let x = (i as f32 + 0.5) / 7.0 + phase.sin() * 0.033;
                    let hue = if i % 2 == 0 { primary } else { secondary };
                    glow(&mut self.frame, x * width, baseline, 78.0 + phase.cos() * 16.0,
                         (extent * 0.8).clamp(22.0, 94.0), hue, opacity * feather(x) * 0.83);
                }
            }
            "dune_particles" => {
                let samples = (0..=48).map(|i| {
                    let x = i as f32 / 48.0;
                    (x * width, baseline - energy(x).min(1.0) * extent * 0.33 * feather(x))
                }).collect::<Vec<_>>();
                fill_wave(&mut self.frame, &samples, baseline, secondary, opacity * 0.48);
                for i in 0..36 {
                    let seed = i as f32;
                    let x = ((seed * 0.618_034).fract() + t * 0.022).fract();
                    let float = ((seed * 0.414_214).fract() + t * (0.11 + (seed * 0.3).sin() * 0.03)).fract();
                    let y = baseline - float * extent.min(124.0) - 3.0;
                    let radius = 2.0 + seed.rem_euclid(6.0) * 0.95;
                    glow(&mut self.frame, x * width, y, radius, radius,
                         if i % 2 == 0 { primary } else { secondary },
                         opacity * (1.0 - float * 0.68) * feather(x));
                }
            }
            _ => {
                let step = width / count as f32;
                let bar_width = (step * 0.60).min(18.0);
                for index in 0..count {
                    let nx = (index as f32 + 0.5) / count as f32;
                    let x = nx * width - bar_width / 2.0;
                    let bar_height = (energy(nx).min(1.0) * extent).max(2.0).min(baseline - 2.0);
                    let alpha = opacity * feather(nx);
                    let hue = if style == "minimal_bars" && index > count / 2 { secondary } else { primary };
                    if style == "neon_glow" || style == "neon_bars" {
                        glow(&mut self.frame, x + bar_width / 2.0, baseline - bar_height / 2.0,
                             bar_width * 2.4, bar_height * 0.68, hue, alpha * 0.58);
                    }
                    if style == "led_matrix" {
                        for row in 0..(bar_height / 7.0) as u32 {
                            rect(&mut self.frame, x, baseline - (row + 1) as f32 * 7.0, bar_width, 4.4, hue, alpha);
                        }
                    } else if style == "minimal_bars" {
                        gradient_bar(&mut self.frame, x, baseline - bar_height, bar_width, bar_height, hue, alpha);
                        rect(&mut self.frame, x, (baseline - bar_height - 5.0).max(0.0), bar_width, 2.0, secondary, alpha);
                    } else {
                        rect(&mut self.frame, x, baseline - bar_height, bar_width, bar_height, hue, alpha);
                        if style == "floating_bars" {
                            let y = baseline + 4.0;
                            gradient_bar(&mut self.frame, x, y, bar_width, (bar_height * 0.35).min(height - y), hue, alpha * 0.34);
                        }
                    }
                }
            }
        }

        let mut pixels = SharedPixelBuffer::<Rgba8Pixel>::new(WIDTH, HEIGHT);
        pixels.make_mut_bytes().copy_from_slice(self.frame.data());
        Image::from_rgba8_premultiplied(pixels)
    }
}

fn palette(config: &Visualizer, dark: bool) -> ([u8; 3], [u8; 3]) {
    if let Some(rgb) = config.color_rgb {
        return (rgb, rgb.map(|value| (f32::from(value) * 0.76 + 255.0 * 0.24).round() as u8));
    }
    if !config.is_borderless() && config.palette == "auto" {
        return (if dark { [111, 224, 198] } else { [28, 133, 160] }, [104, 147, 248]);
    }
    match (config.palette.as_str(), dark) {
        ("warm_twilight", true) => ([255, 174, 114], [250, 117, 146]),
        ("warm_twilight", false) => ([200, 82, 44], [211, 78, 115]),
        ("mint_breeze", true) => ([112, 240, 193], [77, 204, 232]),
        ("mint_breeze", false) => ([26, 155, 119], [38, 147, 171]),
        ("violet_mist", true) => ([194, 157, 255], [233, 148, 218]),
        ("violet_mist", false) => ([123, 79, 187], [187, 86, 166]),
        (_, true) => ([118, 209, 255], [114, 155, 255]),
        (_, false) => ([51, 137, 209], [78, 103, 205]),
    }
}

fn shade(rgb: [u8; 3], alpha: f32) -> Color {
    let [r, g, b] = rgb;
    Color::from_rgba8(r, g, b, (alpha.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn rect(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], alpha: f32) {
    if let Some(bounds) = Rect::from_xywh(x, y, w, h) {
        let mut paint = Paint::default();
        paint.set_color(shade(rgb, alpha));
        pixmap.fill_rect(bounds, &paint, Transform::identity(), None);
    }
}

fn gradient_bar(pixmap: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, rgb: [u8; 3], alpha: f32) {
    if let Some(bounds) = Rect::from_xywh(x, y, w, h)
        && let Some(shader) = linear(y, y + h, rgb, alpha)
    {
        let paint = Paint { shader, ..Paint::default() };
        pixmap.fill_rect(bounds, &paint, Transform::identity(), None);
    }
}

fn linear(top: f32, bottom: f32, rgb: [u8; 3], alpha: f32) -> Option<tiny_skia::Shader<'static>> {
    LinearGradient::new(
        Point::from_xy(0.0, top), Point::from_xy(0.0, bottom),
        vec![GradientStop::new(0.0, shade(rgb, alpha)), GradientStop::new(1.0, shade(rgb, 0.0))],
        SpreadMode::Pad, Transform::identity(),
    )
}

fn glow(pixmap: &mut Pixmap, x: f32, y: f32, rx: f32, ry: f32, rgb: [u8; 3], alpha: f32) {
    let center = Point::from_xy(0.0, 0.0);
    let Some(shader) = tiny_skia::RadialGradient::new(
        center, 0.0, center, 1.0,
        vec![GradientStop::new(0.0, shade(rgb, alpha)), GradientStop::new(1.0, shade(rgb, 0.0))],
        SpreadMode::Pad, Transform::identity(),
    ) else { return; };
    let path = PathBuilder::from_circle(0.0, 0.0, 1.0).expect("unit circle");
    let paint = Paint { shader, ..Paint::default() };
    let transform = Transform::from_scale(rx, ry).post_translate(x, y);
    pixmap.fill_path(&path, &paint, FillRule::Winding, transform, None);
}

fn polyline(points: &[(f32, f32)]) -> PathBuilder {
    let mut path = PathBuilder::new();
    path.move_to(points[0].0, points[0].1);
    for &(x, y) in &points[1..] {
        path.line_to(x, y);
    }
    path
}

fn fill_wave(pixmap: &mut Pixmap, points: &[(f32, f32)], baseline: f32, rgb: [u8; 3], alpha: f32) {
    let mut path = polyline(points);
    path.line_to(points[points.len() - 1].0, baseline);
    path.line_to(points[0].0, baseline);
    path.close();
    let top = points.iter().map(|p| p.1).fold(baseline, f32::min);
    if let (Some(path), Some(shader)) = (path.finish(), linear(top, baseline, rgb, alpha)) {
        let paint = Paint { shader, ..Paint::default() };
        pixmap.fill_path(&path, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

fn stroke_wave(pixmap: &mut Pixmap, points: &[(f32, f32)], rgb: [u8; 3], alpha: f32, width: f32) {
    if let Some(path) = polyline(points).finish() {
        let mut paint = Paint::default();
        paint.set_color(shade(rgb, alpha));
        let stroke = Stroke { width, line_cap: tiny_skia::LineCap::Round, line_join: tiny_skia::LineJoin::Round, ..Stroke::default() };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_style_draws_a_distinct_visible_preview() {
        let mut canvas = SpectrumCanvas::new();
        let mut frames = std::collections::HashSet::new();
        for style in [
            "bars", "neon_glow", "led_matrix", "aurora_wave", "floating_bars",
            "minimal_bars", "breathing_halo", "aurora_tide", "dune_particles", "twin_ribbons",
            "mirror_bars", "mirror_dots", "mirror_ribbon",
        ] {
            let visualizer = Visualizer { style: style.into(), ..Default::default() };
            canvas.draw(&visualizer, 1.0, true);
            assert!(canvas.frame.data().chunks_exact(4).any(|pixel| pixel[3] != 0), "{style}");
            assert!(frames.insert(canvas.frame.data().to_vec()), "duplicate preview for {style}");
        }
    }

    #[test]
    fn mirror_previews_draw_both_halves_in_the_selected_color() {
        let mut canvas = SpectrumCanvas::new();
        let middle = (WIDTH * HEIGHT / 2 * 4) as usize;
        for style in ["mirror_bars", "mirror_dots", "mirror_ribbon"] {
            let visualizer = Visualizer {
                style: style.into(),
                color_rgb: Some([0, 255, 0]),
                ..Default::default()
            };
            canvas.draw(&visualizer, 0.5, true);
            let (top, bottom) = canvas.frame.data().split_at(middle);
            for half in [top, bottom] {
                assert!(half.chunks_exact(4).any(|pixel| pixel[1] > 0 && pixel[3] > 0), "{style}");
                assert!(half.chunks_exact(4).all(|pixel| pixel[0] == 0 && pixel[2] == 0), "{style}");
            }
        }
    }
}
