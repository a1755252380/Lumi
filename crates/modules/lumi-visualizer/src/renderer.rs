use crate::config::{VisualizerConfig, VisualizerStyle};
use crate::palette::{Rgba, ThemeMode, VisualizerColors};
use crate::state::BorderlessState;

/// 渲染视口尺寸（逻辑像素）
#[derive(Debug, Clone, Copy)]
pub struct RenderViewport {
    pub width: f32,
    pub height: f32,
}

/// 与底层渲染后端解耦的 2D 绘制接口（可直接对接 `lumi-render` 的 Direct2D 画布）
pub trait CanvasBackend {
    /// 清空画布为完全透明
    fn clear_transparent(&mut self);

    /// 绘制垂直渐变圆角矩形
    #[allow(clippy::too_many_arguments)]
    fn fill_vertical_gradient_rounded_rect(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        top_color: Rgba,
        bottom_color: Rgba,
    );

    /// 绘制圆角实心矩形
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba);

    /// 绘制径向渐变光团
    fn fill_radial_glow(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        inner_color: Rgba,
        outer_color: Rgba,
    );

    /// 绘制闭合多边形垂直渐变填充
    fn fill_wave_polygon(
        &mut self,
        points: &[(f32, f32)],
        bottom_y: f32,
        top_color: Rgba,
        bottom_color: Rgba,
    );

    /// 绘制平滑折线/曲线描边
    fn stroke_polyline(&mut self, points: &[(f32, f32)], stroke_width: f32, color: Rgba);
}

/// 无界桌面底部频谱渲染器
pub struct VisualizerRenderer;

impl VisualizerRenderer {
    pub fn render<C: CanvasBackend>(
        canvas: &mut C,
        viewport: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        theme: ThemeMode,
    ) {
        canvas.clear_transparent();
        if !config.enabled || viewport.width <= 1.0 || viewport.height <= 1.0 {
            return;
        }

        let colors = config.color_rgb.map_or_else(
            || VisualizerColors::resolve(config.palette, theme),
            VisualizerColors::custom,
        );
        let alpha_scale = (config.opacity * config.presence_scale.sqrt()).clamp(0.0, 1.0);

        use VisualizerStyle::*;
        let (w, h) = (viewport.width, viewport.height);
        let t = state.elapsed_secs;
        let style = config.style;
        let ink = |color: Rgba, a: f32| color.with_alpha(a * alpha_scale);
        let edge = |x: f32| BorderlessState::edge_feather_weight(x, config.edge_feather_ratio);
        let (primary, secondary, accent) = (colors.primary, colors.secondary, colors.accent);
        let axis = h * match style {
            LiquidTimeline => 0.56,
            MirrorLake => 0.61,
            FrostedPillars => 0.76,
            AuroraMirror => 0.54,
            SymphonyWings | MirroredStrings => 0.5,
            _ => 0.985,
        };
        let glow = |canvas: &mut C, y: f32, power: f32| {
            canvas.fill_radial_glow(
                w * 0.5,
                y,
                w * 0.5,
                h * 0.16,
                ink(colors.glow, power),
                ink(colors.glow, 0.0),
            );
            canvas.fill_radial_glow(
                w * 0.5,
                y,
                w * 0.48,
                1.35,
                ink(accent, power * 1.7),
                ink(accent, 0.0),
            );
        };
        if matches!(style, FrostedPillars | MirroredStrings) {
            let count = state.bars.len();
            let step = w * 0.94 / count as f32;
            glow(canvas, axis, 0.2);
            for (i, &level) in state.bars.iter().enumerate() {
                let u = (i as f32 + 0.5) / count as f32;
                let x = w * (0.03 + 0.94 * u);
                // 密集柱保留每个频段的独立高度，仅共用邻近色阶以复用渐变画刷。
                let shade = if count > 64 {
                    ((u * 32.).floor() + 0.5) / 32.
                } else {
                    u
                };
                let a = edge(shade);
                let hue = primary.lerp(secondary, shade);
                let energy = ((0.04 + level * 0.94) * config.presence_scale).min(1.) * a;
                if style == FrostedPillars {
                    let width = (step * 0.66).min(h * 0.15);
                    let left = x - width * 0.5;
                    let len = (energy * h * 0.72).max(1.0);
                    let r = (width * 0.5).min(len * 0.5);
                    canvas.fill_vertical_gradient_rounded_rect(
                        left,
                        axis - len,
                        width,
                        len,
                        r,
                        ink(hue, 0.94 * a),
                        ink(colors.deep_backdrop, 0.23 * a),
                    );
                    canvas.fill_vertical_gradient_rounded_rect(
                        left,
                        axis + 2.,
                        width,
                        len * 0.28,
                        r.min(len * 0.14),
                        ink(hue, 0.28 * a),
                        ink(hue, 0.),
                    );
                    canvas.fill_rounded_rect(
                        left + width * 0.2,
                        axis - len + r * 0.4,
                        width * 0.6,
                        1.2,
                        0.6,
                        ink(accent, 0.84 * a),
                    );
                } else {
                    let len = h * 0.46 * energy;
                    let r = (step * 0.15).clamp(0.7, 2.4);
                    canvas.fill_rounded_rect(
                        x - 0.65,
                        axis - len,
                        1.3,
                        len * 2.,
                        0.65,
                        ink(hue, a * 0.88),
                    );
                    for y in [axis - len, axis + len] {
                        canvas.fill_radial_glow(
                            x,
                            y,
                            r * 3.,
                            r * 3.,
                            ink(hue, a * 0.6),
                            ink(hue, 0.),
                        );
                        canvas.fill_rounded_rect(x - r, y - r, 2. * r, 2. * r, r, ink(accent, a));
                    }
                }
            }
            return;
        }

        let layers = match style {
            LiquidTimeline => 7,
            AcousticContours => 6,
            MirrorLake => 2,
            _ => 3,
        };
        const MAX_STEPS: usize = 384;
        let steps = ((w / 3.) as usize).clamp(160, MAX_STEPS).next_multiple_of(2);
        // 上限固定为 385 个采样点，所有波形层共享同一块栈缓冲，不在帧循环申请堆内存。
        let mut points = [(0.0, 0.0); MAX_STEPS + 1];
        let curve = &mut points[..=steps];
        for layer in (0..layers).rev() {
            let k = layer as f32;
            let depth = k / (layers - 1) as f32;
            let hue = primary.lerp(secondary, depth);
            let bands = if layer == 0 {
                &state.bars
            } else {
                &state.trails[layer - 1]
            };
            for (i, point) in curve.iter_mut().enumerate() {
                let u = i as f32 / steps as f32;
                let x = if style == SymphonyWings {
                    (2. * u - 1.).abs()
                } else {
                    u
                };
                let phase = x * 12.0 - t * (0.85 + depth * 0.36) + k * 0.82;
                let drift = phase.sin() * 0.65 + (phase * 1.7 + depth).cos() * 0.35;
                let level = smooth_band(bands, x);
                let env = edge(u);
                let amp = ((0.055 + 0.89 * level) * config.presence_scale).min(0.96)
                    * (1. - depth * 0.25);
                let displacement = match style {
                    LiquidTimeline => amp * 0.44 * drift,
                    AcousticContours => 0.035 + depth * 0.39 + amp * 0.55 + drift * 0.026,
                    SymphonyWings => amp * 0.51 * (0.8 + 0.2 * drift) * (1. - x * x),
                    MirrorLake => amp * 0.59 * (0.94 + 0.06 * drift),
                    SilkHorizon => amp * 0.84 + 0.045 * (1. + drift),
                    AuroraMirror => amp * 0.54 * (0.86 + 0.14 * drift),
                    _ => amp * (0.8 + 0.18 * drift) + 0.05 * depth,
                };
                *point = (u * w, axis - h * env * displacement);
            }
            match style {
                AuroraCurtain | AuroraMirror => {
                    canvas.fill_wave_polygon(curve, axis, ink(hue, 0.), ink(hue, 0.52));
                    if style == AuroraMirror {
                        reflect(curve, axis, 0.83);
                        canvas.fill_wave_polygon(curve, axis, ink(hue, 0.), ink(hue, 0.32));
                    }
                }
                LiquidTimeline => {
                    canvas.stroke_polyline(curve, 5., ink(hue, 0.08));
                    canvas.stroke_polyline(curve, 1.25, ink(hue, 0.68 - depth * 0.32));
                }
                AcousticContours => {
                    canvas.stroke_polyline(curve, 1.15, ink(hue, 0.85 - depth * 0.54))
                }
                _ => {
                    canvas.fill_wave_polygon(curve, axis, ink(hue, 0.38), ink(hue, 0.025));
                    canvas.stroke_polyline(
                        curve,
                        1.35,
                        ink(if layer == 0 { accent } else { hue }, 0.87 - depth * 0.42),
                    );
                    if matches!(style, MirrorLake | SymphonyWings) {
                        let lake = style == MirrorLake;
                        reflect(curve, axis, if lake { 0.59 } else { 1. });
                        if lake {
                            for (x, y) in curve.iter_mut() {
                                *y += ((*x / w * 85. + t * 2.).sin() * 0.07) * (*y - axis);
                            }
                        }
                        canvas.fill_wave_polygon(
                            curve,
                            axis,
                            ink(hue, if lake { 0.04 } else { 0.38 }),
                            ink(hue, if lake { 0.32 } else { 0.025 }),
                        );
                        canvas.stroke_polyline(
                            curve,
                            1.35,
                            ink(
                                if layer == 0 { accent } else { hue },
                                if lake { 0.21 } else { 0.87 - depth * 0.42 },
                            ),
                        );
                    }
                }
            }
        }
        if matches!(style, AuroraCurtain | AuroraMirror) {
            for (i, &level) in state.bars.iter().enumerate() {
                let x = (i as f32 + 0.5) / state.bars.len() as f32;
                let len = h
                    * ((0.06 + level * 0.7) * config.presence_scale).min(0.9)
                    * if style == AuroraMirror { 0.6 } else { 1. };
                canvas.fill_radial_glow(
                    x * w,
                    axis,
                    w * 1.6 / state.bars.len() as f32,
                    len,
                    ink(primary, edge(x) * 0.26),
                    ink(primary, 0.),
                );
            }
        }
        if style == MirrorLake {
            let outer = ink(primary, 0.);
            let rx = w * 0.053;
            for d in 0..11 {
                let depth = d as f32 / 11.;
                let y = axis + h * (0.024 + depth * 0.32);
                let inner = ink(accent, (1. - depth) * 0.46);
                for k in 0..4 {
                    let i = k * 11 + d;
                    let u = 0.5 + 0.42 * (i as f32 * 7.83 + t * 0.24).sin();
                    canvas.fill_radial_glow(w * u, y, rx, 1.1, inner, outer);
                }
            }
        }
        if style != AcousticContours {
            glow(canvas, axis, 0.29 + 0.22 * state.bass_energy);
        }
    }
}

fn reflect(curve: &mut [(f32, f32)], axis: f32, scale: f32) {
    for (_, y) in curve {
        *y = axis + (axis - *y) * scale;
    }
}

/// 先对相邻频段做低通，再用三次样条插值，避免宽屏上出现折角。
fn smooth_band(bands: &[f32], x: f32) -> f32 {
    let pos = x * (bands.len() - 1) as f32;
    let i = pos as isize;
    let sample = |offset: isize| bands[(i + offset).clamp(0, bands.len() as isize - 1) as usize];
    let t = pos.fract();
    let s = 1. - t;
    (sample(-1) * s * s * s
        + sample(0) * (4. - 6. * t * t + 3. * t * t * t)
        + sample(1) * (4. - 6. * s * s + 3. * s * s * s)
        + sample(2) * t * t * t)
        / 6.
}

#[cfg(test)]
#[test]
fn spectrum_cached_frames() -> windows::core::Result<()> {
    use crate::{VisualizerState, draw_visualizer};
    use lumi_core::config::Visualizer;
    use lumi_render::offscreen::OffscreenSurface;

    let surface = OffscreenSurface::new(960, 190)?;
    let mut pixels = vec![0; 960 * 190 * 4];
    for style in Visualizer::SPECTRUM_STYLES {
        let config = Visualizer {
            enabled: true,
            style: style.into(),
            ..Default::default()
        };
        let mut state = VisualizerState::default();
        let bins = std::array::from_fn(|i| ((i * 17) % 64) as f32 / 64.);
        state.update_bars(bins, 0.04);
        state.update_borderless(&bins, 0.04, &config);

        let mut dark = Vec::new();
        for light in [false, false, true, false] {
            surface.draw_rgba(96, &mut pixels, |canvas| {
                draw_visualizer(canvas, 960., 190., &state, &config, light)
            })?;
            if dark.is_empty() {
                dark.clone_from(&pixels);
            } else if !light {
                // 同一设备重复绘制时，渐变的 8 位通道可能有一级舍入差。
                assert!(
                    dark.iter().zip(&pixels).all(|(a, b)| a.abs_diff(*b) <= 1),
                    "{style} changed after reuse or theme switch"
                );
            }
        }
    }
    Ok(())
}
