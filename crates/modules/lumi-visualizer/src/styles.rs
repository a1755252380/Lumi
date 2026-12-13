use lumi_core::config::{MAX_SPECTRUM_BARS, Visualizer};
use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::{
    config::{ColorPalette, VisualizerConfig},
    palette::{Rgba, ThemeMode},
    renderer::{CanvasBackend, RenderViewport, VisualizerRenderer},
    state::{BorderlessState, sample_band},
};

const BANDS: usize = 64;
const DEFAULT_ACCENT: [f32; 3] = [0.48, 0.86, 0.75];

pub struct VisualizerState {
    pub bars: [f32; BANDS],
    pub peaks: [f32; BANDS],
    pub active: bool,
    pub accent: [f32; 3],
    target_accent: [f32; 3],
    album_color: Option<[u8; 3]>,
    idle_phase: f32,
    fall_speed: [f32; BANDS],
    borderless: Option<BorderlessState>,
}

impl Default for VisualizerState {
    fn default() -> Self {
        Self {
            bars: [0.0; BANDS],
            peaks: [0.0; BANDS],
            active: false,
            accent: DEFAULT_ACCENT,
            target_accent: DEFAULT_ACCENT,
            album_color: None,
            idle_phase: 0.0,
            fall_speed: [0.0; BANDS],
            borderless: None,
        }
    }
}

impl VisualizerState {
    pub fn update_idle(&mut self, dt: f32, config: &Visualizer) {
        if config.idle_breathing {
            self.idle_phase = (self.idle_phase + dt * 1.2) % std::f32::consts::TAU;
        } else {
            self.idle_phase = 0.0;
        }
        let bins = std::array::from_fn(|index| {
            let x = index as f32 / (BANDS - 1) as f32;
            (0.035 + 0.064 * (self.idle_phase + x * 9.0).sin().powi(2))
                * (0.45 + 0.55 * (std::f32::consts::PI * x).sin())
        });
        self.update_bars(bins, 0.08);
        self.active = false;
        self.update_borderless(&bins, if config.idle_breathing { dt } else { 0.08 }, config);
    }

    pub fn update_borderless(&mut self, bins: &[f32], dt: f32, config: &Visualizer) {
        if let Some(config) = VisualizerConfig::from_core(config) {
            self.borderless
                .get_or_insert_with(|| BorderlessState::new(config.bar_count))
                .update(bins, dt, &config);
        } else {
            self.borderless = None;
        }
    }

    pub fn update_bars(&mut self, bars: [f32; BANDS], dt_secs: f32) {
        let dt = if dt_secs.is_finite() {
            dt_secs.clamp(0.0, 0.1)
        } else {
            0.0
        };
        let attack = 1.0 - (-dt * 35.0).exp();
        for (index, target) in bars.into_iter().enumerate() {
            let target = if target.is_finite() {
                target.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let bar = &mut self.bars[index];
            *bar = if target > *bar {
                *bar + (target - *bar) * attack
            } else {
                (*bar - 2.4 * dt).max(target)
            };
            let peak = &mut self.peaks[index];
            let speed = &mut self.fall_speed[index];
            if *bar >= *peak {
                *peak = *bar;
                *speed = 0.0;
            } else {
                *speed += 5.0 * dt;
                *peak = (*peak - *speed * dt).max(*bar);
            }
        }

        let blend = 1.0 - (-dt * 5.0).exp();
        for (channel, target) in self.accent.iter_mut().zip(self.target_accent) {
            *channel += (target - *channel) * blend;
        }
        self.active = true;
    }

    pub fn set_idle(&mut self) {
        self.bars.fill(0.0);
        self.peaks.fill(0.0);
        self.fall_speed.fill(0.0);
        self.active = false;
        self.borderless = None;
    }

    pub fn set_target_accent(&mut self, album_rgb: Option<[u8; 3]>, config: &Visualizer) {
        self.album_color = album_rgb;
        let rgb = album_rgb
            .filter(|_| config.sync_album_color)
            .or(config.color_rgb);
        self.target_accent = rgb.map_or(DEFAULT_ACCENT, |rgb| {
            rgb.map(|channel| f32::from(channel) / 255.0)
        });
    }

    pub fn resample_bars(&self, count: usize) -> Vec<(f32, f32)> {
        self.resampled(count.clamp(8, MAX_SPECTRUM_BARS as usize)).collect()
    }

    fn resampled(&self, count: usize) -> impl Iterator<Item = (f32, f32)> + '_ {
        (0..count).map(move |index| {
            (
                sample_band(&self.bars, index, count),
                sample_band(&self.peaks, index, count),
            )
        })
    }
}

fn color(rgb: [f32; 3], alpha: f32) -> D2D1_COLOR_F {
    let [r, g, b] = rgb;
    D2D1_COLOR_F { r, g, b, a: alpha }
}

fn pill(left: f32, top: f32, right: f32, bottom: f32) -> D2D1_ROUNDED_RECT {
    let radius = ((right - left).min(bottom - top) / 2.0).clamp(0.0, 4.0);
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left,
            top,
            right,
            bottom,
        },
        radiusX: radius,
        radiusY: radius,
    }
}

pub fn draw_visualizer(
    canvas: &Canvas,
    width: f32,
    height: f32,
    state: &VisualizerState,
    config: &Visualizer,
    light_mode: bool,
) -> Result<()> {
    let mode = if light_mode { ThemeMode::Light } else { ThemeMode::Dark };
    let preset = ColorPalette::preset(&config.palette);
    let custom = config.color_rgb;
    let album = state.album_color.filter(|_| config.sync_album_color && preset.is_none());
    if let Some(mut config) = VisualizerConfig::from_core(config) {
        config.color_rgb = custom.or(album);
        if let Some(state) = &state.borderless {
            let mut backend = Direct2d { canvas, result: Ok(()) };
            VisualizerRenderer::render(&mut backend, RenderViewport { width, height }, state, &config, mode);
            return backend.result;
        }
        return Ok(());
    }
    Ok(())
}

pub fn draw_drag_frame(canvas: &Canvas, width: f32, height: f32) -> Result<()> {
    if width < 10.0 || height < 10.0 {
        return Ok(());
    }
    let mut frame = pill(1.0, 1.0, width - 1.0, height - 1.0);
    frame.radiusX = 8.0;
    frame.radiusY = 8.0;
    canvas.solid_round_rect(frame, color([0.08, 0.12, 0.17], 0.18))?;
    canvas.stroke_round_rect(frame, color([0.65, 0.84, 1.0], 0.62), 1.0)?;
    let edge = color([0.65, 0.84, 1.0], 0.9);
    for x in [4.0, width - 4.0] {
        for y in [4.0, height - 4.0] {
            canvas.solid_round_rect(pill(x - 2.5, y - 2.5, x + 2.5, y + 2.5), edge)?;
        }
    }
    let label = pill(12.0, 10.0, width.min(181.0) - 2.0, 31.0_f32.min(height - 2.0));
    if width >= 181.0 && label.rect.bottom > label.rect.top {
        canvas.solid_round_rect(label, color([0.08, 0.12, 0.17], 0.8))?;
        canvas.label_regular(
            "拖动框内移动 · 边缘缩放",
            label.rect,
            12.0,
            color([0.9, 0.96, 1.0], 1.0),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_styles_draw_visible_pixels_when_playing_and_idle() -> Result<()> {
        use lumi_render::offscreen::OffscreenSurface;

        let width = 480;
        let height = 190;
        let surface = OffscreenSurface::new(width, height)?;
        let mut pixels = vec![0; (width * height * 4) as usize];
        for style in Visualizer::SPECTRUM_STYLES {
            let config = Visualizer { style: style.into(), idle_breathing: false, ..Default::default() };
            let mut state = VisualizerState::default();
            let bins = [0.35; BANDS];
            state.update_bars(bins, 0.04);
            state.update_borderless(&bins, 0.04, &config);
            for idle in [false, true] {
                if idle {
                    state.set_idle();
                    state.update_idle(0.04, &config);
                }
                surface.draw_rgba(96, &mut pixels, |canvas| {
                    draw_visualizer(canvas, width as f32, height as f32, &state, &config, false)
                }).unwrap_or_else(|error| panic!("{style}, idle={idle}: {error}"));
                assert!(pixels.chunks_exact(4).any(|pixel| pixel[3] > 0), "{style}, idle={idle}");
            }
        }
        Ok(())
    }

    #[test]
    fn resampling_preserves_maxima_and_clamps_the_requested_count() {
        let mut state = VisualizerState::default();
        state.bars[0] = 0.6;
        state.bars[62] = 0.75;
        state.peaks[1] = 0.82;
        state.peaks[63] = 0.97;
        let groups = state.resample_bars(0);
        assert_eq!(groups.len(), 8);
        assert_eq!(groups[0], (0.6, 0.82));
        assert_eq!(groups[7], (0.75, 0.97));
        assert_eq!(state.resample_bars(100).len(), 100);
        let dense = state.resample_bars(512);
        assert_eq!(dense.len(), MAX_SPECTRUM_BARS as usize);
        assert_eq!(dense[0], (state.bars[0], state.peaks[0]));
        assert_eq!(dense[dense.len() - 1], (state.bars[BANDS - 1], state.peaks[BANDS - 1]));
        assert_eq!(state.resample_bars(49).last(), Some(&(0.75, 0.97)));
    }

    #[test]
    fn accent_interpolates_and_converges_to_album_color() {
        let mut state = VisualizerState::default();
        state.set_target_accent(Some([255, 0, 128]), &Visualizer::default());
        state.update_bars([0.0; BANDS], 1.0 / 60.0);
        assert!(state.accent[0] > DEFAULT_ACCENT[0] && state.accent[0] < 1.0);
        for _ in 0..180 {
            state.update_bars([0.0; BANDS], 1.0 / 60.0);
        }
        for (value, target) in state.accent.into_iter().zip([1.0, 0.0, 128.0 / 255.0]) {
            assert!((value - target).abs() < 1e-5);
        }
    }

    #[test]
    fn custom_accent_is_used_without_album_sync_or_album_color() {
        let mut state = VisualizerState::default();
        let mut config = Visualizer {
            color_rgb: Some([0, 128, 255]),
            ..Default::default()
        };
        state.set_target_accent(None, &config);
        assert_eq!(state.target_accent, [0.0, 128.0 / 255.0, 1.0]);
        config.sync_album_color = false;
        state.set_target_accent(Some([255, 255, 255]), &config);
        assert_eq!(state.target_accent, [0.0, 128.0 / 255.0, 1.0]);
        config.color_rgb = None;
        state.set_target_accent(None, &config);
        assert_eq!(state.target_accent, DEFAULT_ACCENT);
    }

    #[test]
    fn idle_clears_bars_and_peaks() {
        let mut state = VisualizerState::default();
        state.update_bars([0.8; BANDS], 1.0 / 60.0);
        assert!(state.active && state.bars[0] > 0.0 && state.peaks[0] > 0.0);
        state.set_idle();
        assert!(!state.active);
        assert_eq!(state.bars, [0.0; BANDS]);
        assert_eq!(state.peaks, [0.0; BANDS]);
    }
}

struct Direct2d<'a, 'd> {
    canvas: &'a Canvas<'d>,
    result: Result<()>,
}

impl Direct2d<'_, '_> {
    fn draw(&mut self, draw: impl FnOnce(&Canvas<'_>) -> Result<()>) {
        if self.result.is_ok() {
            self.result = draw(self.canvas);
        }
    }
}

fn rgba(color: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: color.r, g: color.g, b: color.b, a: color.a }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h },
        radiusX: radius, radiusY: radius,
    }
}

impl CanvasBackend for Direct2d<'_, '_> {
    fn clear_transparent(&mut self) {}

    fn fill_vertical_gradient_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, top: Rgba, bottom: Rgba) {
        self.draw(|canvas| canvas.linear_round_rect(
            rounded(x, y, w, h, radius),
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F {x, y}, endPoint: D2D_POINT_2F {x, y: y + h},
            },
            &[
                D2D1_GRADIENT_STOP {position: 0.0, color: rgba(top)},
                D2D1_GRADIENT_STOP {position: 1.0, color: rgba(bottom)},
            ],
        ));
    }

    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba) {
        self.draw(|canvas| canvas.solid_round_rect(rounded(x, y, w, h, radius), rgba(color)));
    }

    fn fill_radial_glow(&mut self, x: f32, y: f32, rx: f32, ry: f32, inner: Rgba, outer: Rgba) {
        self.draw(|canvas| canvas.radial_ellipse(D2D_POINT_2F {x, y}, rx, ry, rgba(inner), rgba(outer)));
    }

    fn fill_wave_polygon(&mut self, points: &[(f32, f32)], bottom_y: f32, top: Rgba, bottom: Rgba) {
        self.draw(|canvas| canvas.fill_linear_polygon(points, bottom_y, rgba(top), rgba(bottom)));
    }

    fn stroke_polyline(&mut self, points: &[(f32, f32)], width: f32, color: Rgba) {
        self.draw(|canvas| canvas.stroke_polyline(points, width, rgba(color)));
    }
}
