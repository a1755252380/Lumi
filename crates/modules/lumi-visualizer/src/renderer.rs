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

    /// 绘制顶部圆角、底部贴边的垂直渐变矩形（用于极简光柱阵）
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

    /// 绘制圆角实心矩形（用于浮动峰值标与底层高光核）
    fn fill_rounded_rect(&mut self, x: f32, y: f32, w: f32, h: f32, radius: f32, color: Rgba);

    /// 绘制径向渐变光团（用于加深版呼吸光晕带与散景光粒）
    fn fill_radial_glow(
        &mut self,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        inner_color: Rgba,
        outer_color: Rgba,
    );

    /// 绘制闭合多边形垂直渐变填充（用于极光雾面潮汐与沙丘脊线）
    fn fill_wave_polygon(
        &mut self,
        points: &[(f32, f32)],
        bottom_y: f32,
        top_color: Rgba,
        bottom_color: Rgba,
    );

    /// 绘制平滑折线/曲线描边（用于双生流线丝带）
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
        let alpha_scale = config.opacity.clamp(0.0, 1.0);

        match config.style {
            VisualizerStyle::MinimalBars => {
                Self::render_minimal_bars(canvas, viewport, state, config, colors, alpha_scale);
            }
            VisualizerStyle::BreathingHalo => {
                Self::render_breathing_halo(canvas, viewport, state, config, colors, alpha_scale);
            }
            VisualizerStyle::AuroraTide => {
                Self::render_aurora_tide(canvas, viewport, state, config, colors, alpha_scale);
            }
            VisualizerStyle::DuneParticles => {
                Self::render_dune_particles(canvas, viewport, state, config, colors, alpha_scale);
            }
            VisualizerStyle::TwinRibbons => {
                Self::render_twin_ribbons(canvas, viewport, state, config, colors, alpha_scale);
            }
        }
    }

    /// 1. 极简光柱阵：圆角顶部垂直渐变光柱 + 柔和外发光 + 平滑下落横条峰值标
    fn render_minimal_bars<C: CanvasBackend>(
        canvas: &mut C,
        vp: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        colors: VisualizerColors,
        alpha_scale: f32,
    ) {
        let count = state.bars.len().max(1);
        let margin_x = vp.width * 0.04;
        let usable_w = (vp.width - margin_x * 2.0).max(1.0);
        let step = usable_w / count as f32;
        let bar_w = (step * 0.56).clamp(3.0, 14.0).min(step * 0.8);
        let radius = (bar_w * 0.48).min(6.0);
        let max_h = vp.height * 0.84;

        for (i, &val) in state.bars.iter().enumerate() {
            let norm_x = (i as f32 + 0.5) / count as f32;
            let feather = BorderlessState::edge_feather_weight(norm_x, config.edge_feather_ratio);
            if feather <= 0.01 {
                continue;
            }

            let h = (val * max_h).max(2.5);
            let x = margin_x + i as f32 * step + (step - bar_w) * 0.5;
            let y = vp.height - h;

            // 沿水平方向在主色与次色之间平滑过渡
            let base_hue = colors.primary.lerp(colors.secondary, norm_x);
            let top_col = base_hue.with_alpha(base_hue.a * feather * alpha_scale);
            let bottom_col = base_hue.with_alpha(0.04 * feather * alpha_scale);

            // 柔和底层辉光
            if val > 0.12 {
                canvas.fill_radial_glow(
                    x + bar_w * 0.5,
                    vp.height - h * 0.35,
                    bar_w * 2.4,
                    h * 0.65 + 10.0,
                    colors.glow.with_alpha(colors.glow.a * val * feather * alpha_scale),
                    colors.glow.with_alpha(0.0),
                );
            }

            // 光柱本体
            canvas.fill_vertical_gradient_rounded_rect(x, y, bar_w, h, radius, top_col, bottom_col);

            // 浮动峰值横条（平滑重力回落）
            let peak_val = state.peaks.get(i).copied().unwrap_or(val);
            if peak_val > 0.05 {
                let peak_y = (vp.height - peak_val * max_h - 5.0).max(2.0);
                let cap_h = 2.6;
                let cap_col = colors
                    .accent
                    .with_alpha(0.92 * feather * alpha_scale * (0.4 + 0.6 * peak_val));
                canvas.fill_rounded_rect(x, peak_y, bar_w, cap_h, cap_h * 0.5, cap_col);
            }
        }
    }

    /// 2. 呼吸光晕带（加深版）：全宽深邃漫射幕 + 5 组交错高浓度光团 + 贴底高光内核带
    fn render_breathing_halo<C: CanvasBackend>(
        canvas: &mut C,
        vp: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        colors: VisualizerColors,
        alpha_scale: f32,
    ) {
        let energy = (state.bass_energy * 0.55 + state.mid_energy * 0.3 + state.high_energy * 0.15)
            .clamp(0.0, 1.0);
        let t = state.elapsed_secs;

        // 层 A：全宽底层深邃漫射幕，拉开晕带纵深与浓度
        let backdrop_h = vp.height * (0.42 + energy * 0.45);
        canvas.fill_vertical_gradient_rounded_rect(
            0.0,
            vp.height - backdrop_h,
            vp.width,
            backdrop_h,
            0.0,
            colors.deep_backdrop.with_alpha(0.0),
            colors
                .deep_backdrop
                .with_alpha((0.55 + energy * 0.35) * alpha_scale),
        );

        // 层 B：5 组交错高浓度呼吸光团
        let blob_anchors = [0.16_f32, 0.33, 0.50, 0.67, 0.84];
        for (idx, &anchor_x) in blob_anchors.iter().enumerate() {
            let phase = t * (0.55 + idx as f32 * 0.12) + idx as f32 * 1.4;
            let drift_x = anchor_x + phase.sin() * 0.045;
            let feather =
                BorderlessState::edge_feather_weight(drift_x, config.edge_feather_ratio);

            // 从对应频段取局部能量
            let band_idx = ((idx * state.bars.len()) / blob_anchors.len())
                .min(state.bars.len().saturating_sub(1));
            let local_e = state.bars.get(band_idx).copied().unwrap_or(energy);
            let combined = (local_e * 0.65 + energy * 0.35).clamp(0.0, 1.0);

            let cx = drift_x * vp.width;
            let cy = vp.height + 12.0;
            let rx = vp.width * (0.18 + combined * 0.12);
            let ry = vp.height * (0.48 + combined * 0.58);

            let blob_col = if idx % 2 == 0 {
                colors.primary
            } else {
                colors.secondary
            };

            canvas.fill_radial_glow(
                cx,
                cy,
                rx,
                ry,
                blob_col.with_alpha((0.52 + combined * 0.42) * feather * alpha_scale),
                blob_col.with_alpha(0.0),
            );
        }

        // 层 C：贴底高光内核带，增强底部聚焦与饱满度
        let core_h = (18.0 + state.bass_energy * 26.0).min(vp.height * 0.32);
        canvas.fill_radial_glow(
            vp.width * 0.5,
            vp.height + 4.0,
            vp.width * 0.46,
            core_h,
            colors
                .accent
                .with_alpha((0.45 + state.bass_energy * 0.45) * alpha_scale),
            colors.accent.with_alpha(0.0),
        );
    }

    /// 3. 极光雾面潮汐：三层错位平滑波峰 + 垂直雾面渐变
    fn render_aurora_tide<C: CanvasBackend>(
        canvas: &mut C,
        vp: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        colors: VisualizerColors,
        alpha_scale: f32,
    ) {
        let layers = [
            (0.95_f32, 0.0_f32, colors.secondary, 0.42_f32),
            (0.75_f32, 1.3_f32, colors.primary, 0.62_f32),
            (0.52_f32, 2.6_f32, colors.accent, 0.50_f32),
        ];

        let samples = 64_usize;
        let mut pts = Vec::with_capacity(samples + 1);

        for (scale, phase_offset, color, layer_alpha) in layers {
            pts.clear();
            for s in 0..=samples {
                let norm_x = s as f32 / samples as f32;
                let feather =
                    BorderlessState::edge_feather_weight(norm_x, config.edge_feather_ratio);
                let idx = ((norm_x * (state.bars.len().saturating_sub(1)) as f32).round() as usize)
                    .min(state.bars.len().saturating_sub(1));
                let amp = state.bars.get(idx).copied().unwrap_or(0.0);
                let wave = ((norm_x * 6.0 + state.elapsed_secs * 1.4 + phase_offset).sin() * 0.5
                    + 0.5)
                    * 0.14;
                let h = (amp * 0.78 + wave) * vp.height * scale * feather;
                pts.push((norm_x * vp.width, vp.height - h));
            }

            canvas.fill_wave_polygon(
                &pts,
                vp.height,
                color.with_alpha(layer_alpha * alpha_scale),
                color.with_alpha(0.02 * alpha_scale),
            );
        }
    }

    /// 4. 浮光沙丘粒子：底部低幅微光沙丘 + 音频加速上浮的散景光粒
    fn render_dune_particles<C: CanvasBackend>(
        canvas: &mut C,
        vp: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        colors: VisualizerColors,
        alpha_scale: f32,
    ) {
        // 底部沙丘脊线
        let samples = 48_usize;
        let mut ridge = Vec::with_capacity(samples + 1);
        for s in 0..=samples {
            let norm_x = s as f32 / samples as f32;
            let feather = BorderlessState::edge_feather_weight(norm_x, config.edge_feather_ratio);
            let idx = ((norm_x * (state.bars.len().saturating_sub(1)) as f32).round() as usize)
                .min(state.bars.len().saturating_sub(1));
            let amp = state.bars.get(idx).copied().unwrap_or(0.0);
            let h = (0.08 + amp * 0.36) * vp.height * feather;
            ridge.push((norm_x * vp.width, vp.height - h));
        }

        canvas.fill_wave_polygon(
            &ridge,
            vp.height,
            colors.primary.with_alpha(0.32 * alpha_scale),
            colors.deep_backdrop.with_alpha(0.05 * alpha_scale),
        );

        // 漂浮散景粒子
        for p in &state.particles {
            let feather = BorderlessState::edge_feather_weight(p.x, config.edge_feather_ratio);
            let height_fade = (1.0 - p.y).clamp(0.0, 1.0);
            let twinkle = 0.65 + 0.35 * p.phase.sin();
            let a = p.alpha * feather * height_fade * twinkle * alpha_scale;
            if a <= 0.02 {
                continue;
            }

            let cx = p.x * vp.width;
            let cy = vp.height - p.y * vp.height * 0.92;
            let r = p.radius * (1.0 + state.bass_energy * 0.7);
            let col = colors.accent.lerp(colors.primary, p.y);
            canvas.fill_radial_glow(cx, cy, r * 2.2, r * 2.2, col.with_alpha(a), col.with_alpha(0.0));
        }
    }

    /// 5. 双生流线丝带：两条相位错开、带柔和辉光的连续流线
    fn render_twin_ribbons<C: CanvasBackend>(
        canvas: &mut C,
        vp: RenderViewport,
        state: &BorderlessState,
        config: &VisualizerConfig,
        colors: VisualizerColors,
        alpha_scale: f32,
    ) {
        let samples = 72_usize;
        let ribbons = [
            (0.0_f32, 0.72_f32, colors.primary, 2.8_f32),
            (std::f32::consts::FRAC_PI_2, 0.56_f32, colors.secondary, 2.2_f32),
        ];

        let mut pts = Vec::with_capacity(samples + 1);
        for (phase, amp_scale, col, width) in ribbons {
            pts.clear();
            for s in 0..=samples {
                let norm_x = s as f32 / samples as f32;
                let feather =
                    BorderlessState::edge_feather_weight(norm_x, config.edge_feather_ratio);
                let idx = ((norm_x * (state.bars.len().saturating_sub(1)) as f32).round() as usize)
                    .min(state.bars.len().saturating_sub(1));
                let band = state.bars.get(idx).copied().unwrap_or(0.0);
                let carrier = (norm_x * 9.0 + state.elapsed_secs * 2.2 + phase).sin() * 0.5 + 0.5;
                let h = (0.06 + band * 0.62 + carrier * 0.14 * (0.4 + state.mid_energy))
                    * vp.height
                    * amp_scale
                    * feather;
                pts.push((norm_x * vp.width, vp.height - h - 6.0));
            }

            // 外层辉光描边
            canvas.stroke_polyline(&pts, width * 3.2, col.with_alpha(0.22 * alpha_scale));
            // 核心流线描边
            canvas.stroke_polyline(&pts, width, col.with_alpha(0.92 * alpha_scale));
        }
    }
}
