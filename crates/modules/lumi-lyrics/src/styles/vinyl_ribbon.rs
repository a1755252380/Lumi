use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
            D2D1_INTERPOLATION_MODE_LINEAR,
        },
        DirectWrite::{DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL},
    },
    core::Result,
};

use crate::{
    LyricsFrameInput, LyricsFrameOutput,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots, parse_alignment},
    tokenize::compute_sweep_progress,
};

/// 唱片旋转速度（度/秒），约 15 秒一圈。
const SPIN_DEG_PER_SEC: f32 = 24.0;
const FADE_DURATION_SECS: f32 = 0.16;
const DT_CAP_SECS: f32 = 0.05;

/// 黑胶丝带歌词（Carrier A 专用纯展示风格，严禁任何播放控制按钮或热区）：
/// - 左侧：可旋转迷你黑胶唱片（有封面时复用 `canvas.artwork_bitmap`；无封面时绘制凹槽黑胶兜底）。
///   仅在 `is_playing` 时旋转与呼吸，暂停时角度冻结且淡入完成后保持 0 FPS。
/// - 中间：逐字/逐词扫色主行 + 可选译文 + 间奏三点呼吸指示器。
/// - 右侧：纯展示圆形进度环（背景轨 + `-90°` 起算的专辑主色弧线）。
#[derive(Default)]
pub struct VinylRibbonRenderer {
    last_index: Option<usize>,
    fade_secs: f32,
    rotation_deg: f32,
}

impl VinylRibbonRenderer {
    pub fn rotation_deg(&self) -> f32 {
        self.rotation_deg
    }
}

/// 推进黑胶旋转角；仅在播放中推进，暂停时原样冻结。
pub(crate) fn advance_rotation(current_deg: f32, dt_secs: f32, is_playing: bool) -> f32 {
    if !is_playing {
        return current_deg;
    }
    let dt = if dt_secs.is_finite() {
        dt_secs.clamp(0.0, DT_CAP_SECS)
    } else {
        0.0
    };
    (current_deg + dt * SPIN_DEG_PER_SEC).rem_euclid(360.0)
}

/// 计算右侧进度环的顺时针扫掠角度（0.0 ~ 360.0）。
pub(crate) fn progress_ring_sweep_deg(
    pos_secs: f32,
    duration_secs: Option<f32>,
    fallback_progress: f32,
) -> f32 {
    let ratio = match duration_secs {
        Some(dur) if dur.is_finite() && dur > 0.0 && pos_secs.is_finite() => {
            (pos_secs / dur).clamp(0.0, 1.0)
        }
        _ if fallback_progress.is_finite() => fallback_progress.clamp(0.0, 1.0),
        _ => 0.0,
    };
    ratio * 360.0
}

/// 绘制无封面时的凹槽黑胶兜底图案。
fn draw_fallback_vinyl_disc(
    canvas: &Canvas<'_>,
    center: D2D_POINT_2F,
    radius: f32,
    accent: D2D1_COLOR_F,
    opacity: f32,
) -> Result<()> {
    let base = D2D1_COLOR_F {
        r: 0.08,
        g: 0.09,
        b: 0.12,
        a: (0.96 * opacity).clamp(0.0, 1.0),
    };
    canvas.fill_circle(center, radius, base)?;

    // 柔和旋转高光弧，使暂停与旋转时均能辨识唱片角度
    let sheen = D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: (0.12 * opacity).clamp(0.0, 1.0),
    };
    canvas.stroke_arc(center, radius * 0.72, -35.0, 55.0, 1.6, sheen)?;
    canvas.stroke_arc(center, radius * 0.72, 145.0, 55.0, 1.4, sheen)?;

    // 同心凹槽纹理
    let groove = D2D1_COLOR_F {
        r: 0.90,
        g: 0.94,
        b: 1.0,
        a: (0.09 * opacity).clamp(0.0, 1.0),
    };
    for ratio in [0.86_f32, 0.72, 0.58] {
        canvas.stroke_circle(center, radius * ratio, 0.75, groove)?;
    }

    // 唱片中心标签
    let mut label = accent;
    label.a = (0.78 * opacity).clamp(0.0, 1.0);
    canvas.fill_circle(center, radius * 0.36, label)?;
    let label_rim = D2D1_COLOR_F {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: (0.22 * opacity).clamp(0.0, 1.0),
    };
    canvas.stroke_circle(center, radius * 0.36, 0.8, label_rim)?;
    Ok(())
}

impl LyricStyleRenderer for VinylRibbonRenderer {
    fn id(&self) -> &'static str {
        "vinyl_ribbon"
    }

    fn draw(
        &mut self,
        canvas: &Canvas<'_>,
        input: &LyricsFrameInput<'_>,
        out: &mut LyricsFrameOutput,
    ) -> Result<()> {
        let Some(lyrics) = input.lyrics else {
            return Ok(());
        };
        let Some(active) = lyrics.active_index_at(input.pos_secs) else {
            return Ok(());
        };

        let dt = if input.dt_secs.is_finite() {
            input.dt_secs.clamp(0.0, DT_CAP_SECS)
        } else {
            0.0
        };

        if self.last_index != Some(active) {
            self.last_index = Some(active);
            self.fade_secs = 0.0;
        } else if self.fade_secs < FADE_DURATION_SECS {
            self.fade_secs = (self.fade_secs + dt).min(FADE_DURATION_SECS);
        }

        let ease = (self.fade_secs / FADE_DURATION_SECS).clamp(0.0, 1.0);
        self.rotation_deg = advance_rotation(self.rotation_deg, dt, input.is_playing);

        // 仅在切行淡入未完成或播放中持续请求重绘；暂停且淡入完成时维持 0 FPS。
        if ease < 1.0 || input.is_playing {
            out.animating = true;
        }

        let palette = LyricPalette::resolve_for(input);
        let align = parse_alignment(input.align);
        let pad_x = 14.0_f32;
        let pad_y = 8.0_f32;
        let inner_h = (input.height - pad_y * 2.0).max(24.0);
        let cy = input.height * 0.5;

        // 1. 左侧旋转迷你黑胶唱片
        let disc_r = (inner_h * 0.44).clamp(14.0, 34.0);
        let disc_center = D2D_POINT_2F {
            x: pad_x + disc_r + 2.0,
            y: cy,
        };

        // 播放时唱片外圈柔和呼吸光环
        let mut pulse_ring = palette.accent;
        pulse_ring.a *= if input.is_playing {
            let pulse = (input.elapsed_secs * 2.4).sin() * 0.5 + 0.5;
            0.26 + 0.34 * pulse
        } else {
            0.20
        };
        canvas.stroke_circle(disc_center, disc_r + 2.5, 1.2, pulse_ring)?;

        let rotation = self.rotation_deg;
        let opacity = input.opacity.clamp(0.0, 1.0);
        canvas.with_circle_clip(disc_center, disc_r, || {
            canvas.with_rotation(disc_center.x, disc_center.y, rotation, || {
                let mut drew_art = false;
                if let Some(art) = input.artwork
                    && let Ok(bitmap) = canvas.artwork_bitmap(art)
                {
                    let bounds = D2D_RECT_F {
                        left: disc_center.x - disc_r,
                        top: disc_center.y - disc_r,
                        right: disc_center.x + disc_r,
                        bottom: disc_center.y + disc_r,
                    };
                    unsafe {
                        canvas.d2d_context().DrawBitmap(
                            &bitmap,
                            Some(&bounds),
                            opacity,
                            D2D1_INTERPOLATION_MODE_LINEAR,
                            None,
                            None,
                        );
                    }
                    let rim = D2D1_COLOR_F {
                        r: 0.0,
                        g: 0.0,
                        b: 0.0,
                        a: (0.28 * opacity).clamp(0.0, 1.0),
                    };
                    canvas.stroke_circle(disc_center, disc_r - 0.75, 1.5, rim)?;
                    drew_art = true;
                }
                if !drew_art {
                    draw_fallback_vinyl_disc(canvas, disc_center, disc_r, palette.accent, opacity)?;
                }

                // 中心主轴孔
                let spindle_hole = D2D1_COLOR_F {
                    r: if input.light_mode { 0.94 } else { 0.06 },
                    g: if input.light_mode { 0.96 } else { 0.08 },
                    b: if input.light_mode { 0.99 } else { 0.11 },
                    a: (0.95 * opacity).clamp(0.0, 1.0),
                };
                let spindle_rim = D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: (0.30 * opacity).clamp(0.0, 1.0),
                };
                let hole_r = (disc_r * 0.14).max(2.2);
                canvas.fill_circle(disc_center, hole_r, spindle_hole)?;
                canvas.stroke_circle(disc_center, hole_r + 1.0, 0.8, spindle_rim)?;
                Ok(())
            })
        })?;

        // 2. 右侧纯展示圆形进度环（严禁任何播放/暂停/切歌按钮与控制热区）
        let ring_r = (inner_h * 0.28).clamp(9.0, 19.0);
        let ring_center = D2D_POINT_2F {
            x: (input.width - pad_x - ring_r - 2.0).max(disc_center.x + disc_r + ring_r + 24.0),
            y: cy,
        };
        let cur = &lyrics.lines[active];
        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        let sweep_deg = progress_ring_sweep_deg(input.pos_secs, input.duration_secs, line_progress);

        let mut track_col = palette.muted;
        track_col.a *= 0.42;
        if ring_center.x + ring_r <= input.width - 2.0 {
            canvas.stroke_circle(ring_center, ring_r, 2.0, track_col)?;
            canvas.stroke_arc(ring_center, ring_r, -90.0, sweep_deg, 2.2, palette.accent)?;
        }

        // 3. 中间双语扫色歌词区域
        let text_left = disc_center.x + disc_r + 14.0;
        let text_right = (ring_center.x - ring_r - 14.0).max(text_left + 1.0);
        let font_size = (input.font_size * 0.98).clamp(15.0, 34.0);
        let sub_font = (input.font_size * 0.60).clamp(11.0, 20.0);

        let translation = if input.show_translation {
            cur.translation.as_deref().filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let main_h = if translation.is_some() {
            inner_h * 0.58
        } else {
            inner_h
        };
        let shift_y = (1.0 - ease) * 4.0;
        let main_rect = D2D_RECT_F {
            left: text_left,
            top: pad_y + shift_y,
            right: text_right,
            bottom: pad_y + main_h + shift_y,
        };

        if cur.is_interlude {
            draw_interlude_dots(
                canvas,
                main_rect,
                line_progress,
                true,
                input.elapsed_secs,
                &palette,
            )?;
            out.animating |= input.is_playing;
        } else {
            let sweep =
                compute_sweep_progress(cur, input.render_mode, input.pos_secs, line_progress);
            let mut lit = palette.lit;
            lit.a *= 0.45 + 0.55 * ease;
            canvas.draw_swept_text(
                &cur.text,
                main_rect,
                font_size,
                DWRITE_FONT_WEIGHT_BOLD,
                align,
                Some(sweep.unwrap_or(line_progress)),
                lit,
                if sweep.is_some() { palette.dim } else { lit },
                palette.shadow,
            )?;
        }

        if let Some(trans) = translation {
            let sub_rect = D2D_RECT_F {
                left: text_left,
                top: pad_y + main_h,
                right: text_right,
                bottom: pad_y + inner_h,
            };
            let mut sub_col = palette.sub;
            sub_col.a *= 0.5 + 0.5 * ease;
            canvas.draw_swept_text(
                trans,
                sub_rect,
                sub_font,
                DWRITE_FONT_WEIGHT_NORMAL,
                align,
                None,
                sub_col,
                sub_col,
                palette.shadow,
            )?;
        }

        // Carrier A 黑胶丝带绝不注册任何控制热区
        debug_assert!(out.hits.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_freezes_when_paused_and_advances_when_playing() {
        let initial = 42.5_f32;
        assert_eq!(advance_rotation(initial, 0.016, false), initial);
        assert_eq!(advance_rotation(initial, 0.05, false), initial);

        let next = advance_rotation(initial, 0.05, true);
        assert!((next - (initial + 0.05 * SPIN_DEG_PER_SEC)).abs() < 1e-4);

        // 超过 DT_CAP 的单帧时间片应被钳制，避免切后台恢复后唱片猛跳
        let clamped = advance_rotation(0.0, 10.0, true);
        assert!((clamped - DT_CAP_SECS * SPIN_DEG_PER_SEC).abs() < 1e-4);

        // 超过 360° 后正确回卷
        let wrapped = advance_rotation(359.5, 0.05, true);
        assert!((0.0..360.0).contains(&wrapped));
    }

    #[test]
    fn progress_ring_angle_clamps_and_handles_missing_duration() {
        assert!((progress_ring_sweep_deg(0.0, Some(100.0), 0.5) - 0.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(25.0, Some(100.0), 0.0) - 90.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(50.0, Some(100.0), 0.0) - 180.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(150.0, Some(100.0), 0.0) - 360.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(-10.0, Some(100.0), 0.5) - 0.0).abs() < 1e-4);

        // 无总时长或非法时长时回退至行进度
        assert!((progress_ring_sweep_deg(10.0, None, 0.25) - 90.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(10.0, Some(0.0), 0.5) - 180.0).abs() < 1e-4);
        assert!((progress_ring_sweep_deg(f32::NAN, Some(f32::NAN), 0.75) - 270.0).abs() < 1e-4);
    }

    #[test]
    fn vinyl_ribbon_id_and_default_state_have_no_controls() {
        let renderer = VinylRibbonRenderer::default();
        assert_eq!(renderer.id(), "vinyl_ribbon");
        assert_eq!(renderer.rotation_deg(), 0.0);

        let out = LyricsFrameOutput::default();
        assert!(out.hits.is_empty());
        assert!(!out.animating);
    }
}
