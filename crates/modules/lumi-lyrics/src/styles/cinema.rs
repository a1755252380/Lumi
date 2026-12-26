use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
            D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            D2D1_EXTEND_MODE_CLAMP, D2D1_GAMMA_2_2, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
            D2D1_ROUNDED_RECT, ID2D1Brush, ID2D1RenderTarget,
        },
        DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_ITALIC, DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_LIGHT, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
            DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_METRICS, DWRITE_TEXT_RANGE, DWRITE_TRIMMING,
            DWRITE_TRIMMING_GRANULARITY_CHARACTER, IDWriteTextLayout1,
        },
    },
    core::{Interface, Result, w},
};

use crate::{
    LyricsFrameInput, LyricsFrameOutput,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots, parse_alignment},
    tokenize::compute_sweep_progress,
};

const FADE_DURATION_SECS: f32 = 0.18;
const HOVER_TRANSITION_RATE: f32 = 6.5;
const DT_CAP_SECS: f32 = 0.05;
const SETTLE_EPS: f32 = 0.002;

/// 电影字幕风歌词：
/// - 静息态零边框、零底衬；悬停时平滑浮现暗色羽化背景衬底。
/// - 主行采用宽字距（优先 `IDWriteTextLayout1::SetCharacterSpacing`，不支持时平滑降级）
///   与双层高反差柔光投影。
/// - 可选下方细体斜体译文。
/// - 底部超细专辑主色呼吸进度灯条（仅在 `is_playing` 时呼吸，暂停且过渡完成后保持 0 FPS）。
#[derive(Default)]
pub struct CinemaRenderer {
    last_index: Option<usize>,
    fade_secs: f32,
    hover_alpha: f32,
}

impl CinemaRenderer {
    pub fn hover_alpha(&self) -> f32 {
        self.hover_alpha
    }
}

/// 推进悬停暗色羽化背景的透明度，并返回是否仍在过渡中。
pub(crate) fn step_hover_alpha(current: f32, hovered: bool, dt_secs: f32) -> (f32, bool) {
    let target = if hovered { 1.0_f32 } else { 0.0_f32 };
    let dt = if dt_secs.is_finite() {
        dt_secs.clamp(0.0, DT_CAP_SECS)
    } else {
        0.0
    };
    let delta = target - current;
    if delta.abs() <= SETTLE_EPS {
        return (target, false);
    }
    let step = (dt * HOVER_TRANSITION_RATE).clamp(0.0, 1.0);
    let next = current + delta * step;
    if (target - next).abs() <= SETTLE_EPS {
        (target, false)
    } else {
        (next.clamp(0.0, 1.0), true)
    }
}

/// 计算电影字宽字距（leading, trailing），单位 DIP。
pub(crate) fn wide_character_spacing(font_size: f32) -> (f32, f32) {
    let fs = if font_size.is_finite() {
        font_size.clamp(12.0, 64.0)
    } else {
        24.0
    };
    let leading = (fs * 0.035).clamp(0.5, 2.2);
    let trailing = (fs * 0.085).clamp(1.2, 5.2);
    (leading, trailing)
}

/// 计算底部进度灯条的归一化进度（0.0 ~ 1.0）。
pub(crate) fn strip_progress_ratio(
    pos_secs: f32,
    duration_secs: Option<f32>,
    fallback_progress: f32,
) -> f32 {
    match duration_secs {
        Some(dur) if dur.is_finite() && dur > 0.0 && pos_secs.is_finite() => {
            (pos_secs / dur).clamp(0.0, 1.0)
        }
        _ if fallback_progress.is_finite() => fallback_progress.clamp(0.0, 1.0),
        _ => 0.0,
    }
}

/// 计算底部灯条透明度；仅在播放中呼吸，暂停时稳定静止。
pub(crate) fn strip_breath_alpha(base_alpha: f32, elapsed_secs: f32, is_playing: bool) -> f32 {
    let a = base_alpha.clamp(0.0, 1.0);
    if !is_playing {
        return a * 0.55;
    }
    let wave = (elapsed_secs * 2.2).sin() * 0.5 + 0.5;
    (a * (0.68 + 0.32 * wave)).clamp(0.0, 1.0)
}

/// 绘制悬停时的无边框暗色羽化背景（静息态 `alpha <= 0.004` 时不绘制）。
fn draw_hover_backdrop(
    canvas: &Canvas<'_>,
    width: f32,
    height: f32,
    alpha: f32,
    light_mode: bool,
) -> Result<()> {
    if alpha <= 0.004 {
        return Ok(());
    }
    let rgb = if light_mode {
        (0.96_f32, 0.97_f32, 0.99_f32)
    } else {
        (0.02_f32, 0.03_f32, 0.06_f32)
    };
    let peak = (if light_mode { 0.48 } else { 0.44 }) * alpha.clamp(0.0, 1.0);
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: D2D1_COLOR_F {
                r: rgb.0,
                g: rgb.1,
                b: rgb.2,
                a: 0.0,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 0.22,
            color: D2D1_COLOR_F {
                r: rgb.0,
                g: rgb.1,
                b: rgb.2,
                a: peak,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 0.78,
            color: D2D1_COLOR_F {
                r: rgb.0,
                g: rgb.1,
                b: rgb.2,
                a: peak,
            },
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: D2D1_COLOR_F {
                r: rgb.0,
                g: rgb.1,
                b: rgb.2,
                a: 0.0,
            },
        },
    ];
    let ctx = canvas.d2d_context();
    unsafe {
        let stop_collection = ID2D1RenderTarget::CreateGradientStopCollection(
            ctx,
            &stops,
            D2D1_GAMMA_2_2,
            D2D1_EXTEND_MODE_CLAMP,
        )?;
        let brush = ctx.CreateLinearGradientBrush(
            &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: D2D_POINT_2F { x: 0.0, y: 0.0 },
                endPoint: D2D_POINT_2F { x: 0.0, y: height },
            },
            None,
            &stop_collection,
        )?;
        let rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: width,
                bottom: height,
            },
            radiusX: 12.0,
            radiusY: 12.0,
        };
        ctx.FillRoundedRectangle(&rect, &brush);
    }
    Ok(())
}

/// 绘制宽字距主行（双层高反差柔光投影 + 可选水平扫色）。
#[allow(clippy::too_many_arguments)]
fn draw_cinema_main_line(
    canvas: &Canvas<'_>,
    text: &str,
    rect: D2D_RECT_F,
    font_size: f32,
    alignment: DWRITE_TEXT_ALIGNMENT,
    sweep_progress: Option<f32>,
    lit: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    shadow: Option<D2D1_COLOR_F>,
) -> Result<()> {
    let write = canvas.dwrite_factory();
    let ctx = canvas.d2d_context();
    let (leading, trailing) = wide_character_spacing(font_size);

    unsafe {
        let format = write.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size,
            w!("zh-CN"),
        )?;
        format.SetTextAlignment(alignment)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let ellipsis = write.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;

        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = write.CreateTextLayout(
            &utf16,
            &format,
            (rect.right - rect.left).max(1.0),
            (rect.bottom - rect.top).max(1.0),
        )?;

        // 优先使用 IDWriteTextLayout1 施加宽字距；若接口不可用则优雅降级
        if let Ok(layout1) = layout.cast::<IDWriteTextLayout1>() {
            let _ = layout1.SetCharacterSpacing(
                leading,
                trailing,
                0.0,
                DWRITE_TEXT_RANGE {
                    startPosition: 0,
                    length: utf16.len() as u32,
                },
            );
        }

        // 双层高反差柔光投影
        if let Some(sh) = shadow {
            let passes = [
                (0.0_f32, 2.4_f32, 0.72_f32),
                (0.0_f32, 0.9_f32, 0.56_f32),
                (0.0_f32, 0.0_f32, 0.28_f32),
            ];
            for (dx, dy, alpha_scale) in passes {
                let mut col = sh;
                col.a = (col.a * alpha_scale * lit.a.max(dim.a)).clamp(0.0, 1.0);
                if col.a > 0.004 {
                    let sh_brush = ctx.CreateSolidColorBrush(&col, None)?;
                    ID2D1RenderTarget::DrawTextLayout(
                        ctx,
                        D2D_POINT_2F {
                            x: rect.left + dx,
                            y: rect.top + dy,
                        },
                        &layout,
                        &sh_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }
        }

        let main_brush: ID2D1Brush = if let Some(progress) = sweep_progress {
            let mut metrics = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut metrics)?;
            let x0 = rect.left + metrics.left;
            let width = metrics.widthIncludingTrailingWhitespace.max(1.0);
            let x1 = x0 + width;
            let p = super::glyph_progress(&layout, utf16.len(), progress, metrics.left, width, false);
            let feather = 0.06_f32;
            let mid_lo = (p - feather * 0.5).clamp(0.0, 1.0);
            let mid_hi = (p + feather * 0.5).clamp(mid_lo, 1.0);
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: lit,
                },
                D2D1_GRADIENT_STOP {
                    position: mid_lo,
                    color: lit,
                },
                D2D1_GRADIENT_STOP {
                    position: mid_hi,
                    color: dim,
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: dim,
                },
            ];
            let stop_collection = ID2D1RenderTarget::CreateGradientStopCollection(
                ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: x0, y: rect.top },
                    endPoint: D2D_POINT_2F { x: x1, y: rect.top },
                },
                None,
                &stop_collection,
            )?
            .cast()?
        } else {
            ctx.CreateSolidColorBrush(&lit, None)?.cast()?
        };

        ID2D1RenderTarget::DrawTextLayout(
            ctx,
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            &layout,
            &main_brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
    }
    Ok(())
}

/// 绘制细体斜体译文行。
fn draw_cinema_translation(
    canvas: &Canvas<'_>,
    text: &str,
    rect: D2D_RECT_F,
    font_size: f32,
    alignment: DWRITE_TEXT_ALIGNMENT,
    color: D2D1_COLOR_F,
    shadow: Option<D2D1_COLOR_F>,
) -> Result<()> {
    let write = canvas.dwrite_factory();
    let ctx = canvas.d2d_context();
    unsafe {
        let format = write.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            DWRITE_FONT_WEIGHT_LIGHT,
            DWRITE_FONT_STYLE_ITALIC,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size,
            w!("zh-CN"),
        )?;
        format.SetTextAlignment(alignment)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        let ellipsis = write.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = write.CreateTextLayout(
            &utf16,
            &format,
            (rect.right - rect.left).max(1.0),
            (rect.bottom - rect.top).max(1.0),
        )?;

        if let Some(mut sh) = shadow {
            sh.a = (sh.a * 0.65 * color.a).clamp(0.0, 1.0);
            if sh.a > 0.004 {
                let sh_brush = ctx.CreateSolidColorBrush(&sh, None)?;
                ID2D1RenderTarget::DrawTextLayout(
                    ctx,
                    D2D_POINT_2F {
                        x: rect.left,
                        y: rect.top + 1.2,
                    },
                    &layout,
                    &sh_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                );
            }
        }
        let brush = ctx.CreateSolidColorBrush(&color, None)?;
        ID2D1RenderTarget::DrawTextLayout(
            ctx,
            D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            &layout,
            &brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
        );
    }
    Ok(())
}

impl LyricStyleRenderer for CinemaRenderer {
    fn id(&self) -> &'static str {
        "cinema"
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
        let (next_hover, hover_animating) =
            step_hover_alpha(self.hover_alpha, input.hover_point.is_some(), dt);
        self.hover_alpha = next_hover;

        // 仅在切行淡入、悬停过渡未完成或播放呼吸中请求动画；暂停且稳定后 0 FPS。
        if ease < 1.0 || hover_animating || input.is_playing {
            out.animating = true;
        }

        let palette = LyricPalette::resolve_for(input);
        let align = parse_alignment(input.align);

        // 1. 悬停暗色羽化背景（静息态零边框、零底衬）
        draw_hover_backdrop(
            canvas,
            input.width,
            input.height,
            self.hover_alpha,
            input.light_mode,
        )?;

        let pad_x = 24.0_f32;
        let pad_y = 8.0_f32;
        let strip_reserve = 8.0_f32;
        let inner_h = (input.height - pad_y * 2.0 - strip_reserve).max(24.0);
        let font_size = (input.font_size * 1.08).clamp(18.0, 42.0);
        let sub_font = (input.font_size * 0.62).clamp(12.0, 22.0);

        let cur = &lyrics.lines[active];
        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        let translation = if input.show_translation {
            cur.translation.as_deref().filter(|s| !s.trim().is_empty())
        } else {
            None
        };

        let main_h = if translation.is_some() {
            inner_h * 0.60
        } else {
            inner_h
        };
        let shift_y = (1.0 - ease) * 4.0;
        let main_rect = D2D_RECT_F {
            left: pad_x,
            top: pad_y + shift_y,
            right: (input.width - pad_x).max(pad_x + 1.0),
            bottom: pad_y + main_h + shift_y,
        };

        // 2. 主行 / 间奏三点指示器
        if !cur.is_interlude && !cur.text.trim().is_empty() {
            out.hits.push(crate::LyricLineHit { rect: main_rect, target_secs: cur.t.max(0.0) as f64 });
        }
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
            draw_cinema_main_line(
                canvas,
                &cur.text,
                main_rect,
                font_size,
                align,
                sweep,
                lit,
                palette.dim,
                palette.shadow,
            )?;
        }

        // 3. 细体斜体译文行
        if let Some(trans) = translation {
            let sub_rect = D2D_RECT_F {
                left: pad_x,
                top: pad_y + main_h,
                right: (input.width - pad_x).max(pad_x + 1.0),
                bottom: pad_y + inner_h,
            };
            let mut sub_col = palette.sub;
            sub_col.a *= 0.48 + 0.52 * ease;
            draw_cinema_translation(
                canvas,
                trans,
                sub_rect,
                sub_font,
                align,
                sub_col,
                palette.shadow,
            )?;
        }

        // 4. 底部超细专辑主色呼吸进度灯条
        let strip_y = (input.height - 4.0).max(pad_y + 2.0);
        let strip_left = pad_x;
        let strip_right = (input.width - pad_x).max(strip_left + 1.0);
        let strip_w = strip_right - strip_left;
        let ratio = strip_progress_ratio(input.pos_secs, input.duration_secs, line_progress);

        let mut track_col = palette.muted;
        track_col.a *= 0.24;
        let track_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: strip_left,
                top: strip_y - 0.75,
                right: strip_right,
                bottom: strip_y + 0.75,
            },
            radiusX: 0.75,
            radiusY: 0.75,
        };
        canvas.solid_round_rect(track_rect, track_col)?;

        if ratio > 0.001 {
            let active_right = strip_left + strip_w * ratio;
            let breath_a = strip_breath_alpha(input.opacity, input.elapsed_secs, input.is_playing);
            let mut glow = palette.accent;
            glow.a = (breath_a * 0.28).clamp(0.0, 1.0);
            canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: strip_left,
                        top: strip_y - 1.8,
                        right: active_right,
                        bottom: strip_y + 1.8,
                    },
                    radiusX: 1.8,
                    radiusY: 1.8,
                },
                glow,
            )?;

            let mut core = palette.accent;
            core.a = breath_a;
            canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: strip_left,
                        top: strip_y - 0.85,
                        right: active_right,
                        bottom: strip_y + 0.85,
                    },
                    radiusX: 0.85,
                    radiusY: 0.85,
                },
                core,
            )?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_backdrop_settles_to_zero_fps() {
        let mut alpha = 0.0_f32;
        let mut animating = true;
        // 悬停进入应逐步收敛至 1.0 并停止动画
        for _ in 0..80 {
            let (next, anim) = step_hover_alpha(alpha, true, 0.05);
            alpha = next;
            animating = anim;
            if !animating {
                break;
            }
        }
        assert!((alpha - 1.0).abs() < 1e-4);
        assert!(!animating);

        // 离开悬停应逐步收敛至 0.0 并停止动画（0 FPS）
        for _ in 0..80 {
            let (next, anim) = step_hover_alpha(alpha, false, 0.05);
            alpha = next;
            animating = anim;
            if !animating {
                break;
            }
        }
        assert_eq!(alpha, 0.0);
        assert!(!animating);
    }

    #[test]
    fn letter_spacing_and_strip_progress_math() {
        let (lead, trail) = wide_character_spacing(28.0);
        assert!(lead > 0.0 && trail > lead);

        // 极端输入钳制
        let (lead_min, trail_min) = wide_character_spacing(4.0);
        let (lead_max, trail_max) = wide_character_spacing(200.0);
        assert!(lead_min >= 0.5 && trail_min >= 1.2);
        assert!(lead_max <= 2.2 && trail_max <= 5.2);

        assert!((strip_progress_ratio(30.0, Some(120.0), 0.0) - 0.25).abs() < 1e-4);
        assert!((strip_progress_ratio(180.0, Some(120.0), 0.0) - 1.0).abs() < 1e-4);
        assert!((strip_progress_ratio(10.0, None, 0.42) - 0.42).abs() < 1e-4);

        // 暂停时灯条透明度不随 elapsed_secs 波动
        let paused_a = strip_breath_alpha(0.9, 0.0, false);
        let paused_b = strip_breath_alpha(0.9, 3.7, false);
        assert_eq!(paused_a, paused_b);

        // 播放时灯条透明度随时间呼吸
        let play_a = strip_breath_alpha(1.0, 0.0, true);
        let play_b = strip_breath_alpha(1.0, 0.71, true);
        assert!((play_a - play_b).abs() > 0.05);
    }

    #[test]
    fn cinema_default_state_and_id() {
        let renderer = CinemaRenderer::default();
        assert_eq!(renderer.id(), "cinema");
        assert_eq!(renderer.hover_alpha(), 0.0);
    }
}
