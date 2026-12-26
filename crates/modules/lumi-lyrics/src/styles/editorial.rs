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
            DWRITE_FLOW_DIRECTION_RIGHT_TO_LEFT, DWRITE_FONT_STRETCH_NORMAL,
            DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT, DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_READING_DIRECTION_TOP_TO_BOTTOM,
            DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_TEXT_METRICS, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            DWRITE_WORD_WRAPPING_NO_WRAP, DWRITE_WORD_WRAPPING_WRAP,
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
const SWEEP_FEATHER: f32 = 0.06;

/// 刊印竖排歌词（Editorial）：
/// - 右起左行竖排（`TOP_TO_BOTTOM` + `RIGHT_TO_LEFT`）
/// - 180° 从上到下逐字柔边扫色（严格 `start.x == end.x && start.y < end.y`）
/// - 左侧窄栏译文与右上角竖排曲名印章，彼此隔离不重叠
/// - 静止/暂停且过渡完成时严格保持 `out.animating = false`（0 FPS）
#[derive(Default)]
pub struct EditorialRenderer {
    last_index: Option<usize>,
    fade_secs: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct EditorialLayout {
    bounds: D2D_RECT_F,
    main_rect: D2D_RECT_F,
    translation_rect: Option<D2D_RECT_F>,
    divider_x: Option<f32>,
    stamp_rect: Option<D2D_RECT_F>,
}

/// 将矩形安全裁剪到父边界之内，避免负宽高或越界绘制。
fn clamp_rect(rect: D2D_RECT_F, bounds: D2D_RECT_F) -> D2D_RECT_F {
    let min_x = bounds.left.min(bounds.right);
    let max_x = bounds.left.max(bounds.right);
    let min_y = bounds.top.min(bounds.bottom);
    let max_y = bounds.top.max(bounds.bottom);
    let left = rect.left.clamp(min_x, max_x);
    let right = rect.right.clamp(left, max_x);
    let top = rect.top.clamp(min_y, max_y);
    let bottom = rect.bottom.clamp(top, max_y);
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

/// 判断字符在竖排语境下是否属于 CJK 宽字形。
#[inline]
fn is_cjk_vertical_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{3000}'..='\u{30FF}'
            | '\u{3400}'..='\u{4DBF}'
            | '\u{4E00}'..='\u{9FFF}'
            | '\u{AC00}'..='\u{D7AF}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FF00}'..='\u{FFEF}'
    )
}

/// 按 CJK + Latin 混排特征估算单列竖排文本所需高度（DIP），
/// 用于曲名印章等紧凑竖排框的自适应高度计算。
fn estimate_vertical_column_height(text: &str, font_size: f32) -> f32 {
    let fs = if font_size.is_finite() {
        font_size.max(1.0)
    } else {
        1.0
    };
    let total: f32 = text
        .chars()
        .map(|ch| {
            if is_cjk_vertical_char(ch) {
                fs * 1.06
            } else if ch.is_whitespace() {
                fs * 0.45
            } else {
                fs * 0.62
            }
        })
        .sum();
    total.max(fs)
}

/// 计算 180° 从上到下逐字扫色的线性渐变起止点。
/// 保证在任何异常输入下都满足 `start.x == end.x && start.y < end.y`。
fn vertical_sweep_points(
    origin_x: f32,
    origin_y: f32,
    text_height: f32,
) -> (D2D_POINT_2F, D2D_POINT_2F) {
    let x = if origin_x.is_finite() { origin_x } else { 0.0 };
    let y = if origin_y.is_finite() { origin_y } else { 0.0 };
    let h = if text_height.is_finite() {
        text_height.max(1.0)
    } else {
        1.0
    };
    (D2D_POINT_2F { x, y }, D2D_POINT_2F { x, y: y + h })
}

/// 生成柔边 4 停靠点逐字扫色渐变数组。
fn sweep_gradient_stops(
    progress: f32,
    lit: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    feather: f32,
) -> [D2D1_GRADIENT_STOP; 4] {
    let p = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let f = if feather.is_finite() {
        feather.clamp(0.0, 0.5)
    } else {
        SWEEP_FEATHER
    };
    let mid_lo = (p - f * 0.5).clamp(0.0, 1.0);
    let mid_hi = (p + f * 0.5).clamp(mid_lo, 1.0);
    [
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
    ]
}

/// 计算主歌词区、左侧窄译文栏与右上角曲名印章的互不重叠布局矩形。
fn compute_editorial_layout(
    width: f32,
    height: f32,
    main_font: f32,
    trans_font: f32,
    stamp_font: f32,
    has_translation: bool,
    title: Option<&str>,
) -> EditorialLayout {
    let w = if width.is_finite() { width.max(0.0) } else { 0.0 };
    let h = if height.is_finite() {
        height.max(0.0)
    } else {
        0.0
    };
    let bounds = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: w,
        bottom: h,
    };

    let pad_x = (w * 0.04).clamp(6.0, 18.0);
    let pad_y = (h * 0.05).clamp(6.0, 14.0);
    let inner = clamp_rect(
        D2D_RECT_F {
            left: pad_x,
            top: pad_y,
            right: (w - pad_x).max(pad_x),
            bottom: (h - pad_y).max(pad_y),
        },
        bounds,
    );
    let inner_w = (inner.right - inner.left).max(0.0);
    let inner_h = (inner.bottom - inner.top).max(0.0);
    let col_gap = 10.0_f32;

    let mut content_right = inner.right;
    let stamp_rect = title
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .and_then(|t| {
            let stamp_w = (stamp_font * 1.95).clamp(20.0, 32.0);
            if inner_w < stamp_w + col_gap + main_font.max(24.0) {
                return None;
            }
            let est_h = estimate_vertical_column_height(t, stamp_font) + 12.0;
            let stamp_h = est_h.clamp(28.0_f32.min(inner_h), (inner_h * 0.72).max(28.0_f32.min(inner_h)));
            let rect = clamp_rect(
                D2D_RECT_F {
                    left: inner.right - stamp_w,
                    top: inner.top,
                    right: inner.right,
                    bottom: inner.top + stamp_h,
                },
                inner,
            );
            content_right = (rect.left - col_gap).max(inner.left);
            Some(rect)
        });

    let mut content_left = inner.left;
    let mut divider_x = None;
    let translation_rect = if has_translation {
        let avail_w = (content_right - inner.left).max(0.0);
        let trans_w = (trans_font * 1.9).clamp(18.0, 34.0);
        if avail_w >= trans_w + col_gap + main_font.max(24.0) {
            let rect = clamp_rect(
                D2D_RECT_F {
                    left: inner.left,
                    top: inner.top,
                    right: inner.left + trans_w,
                    bottom: inner.bottom,
                },
                inner,
            );
            divider_x = Some((rect.right + col_gap * 0.5).clamp(inner.left, content_right));
            content_left = (rect.right + col_gap).min(content_right);
            Some(rect)
        } else {
            None
        }
    } else {
        None
    };

    let main_rect = clamp_rect(
        D2D_RECT_F {
            left: content_left,
            top: inner.top,
            right: content_right.max(content_left),
            bottom: inner.bottom,
        },
        inner,
    );

    EditorialLayout {
        bounds,
        main_rect,
        translation_rect,
        divider_x,
        stamp_rect,
    }
}

/// 创建竖排（自上而下阅读、自右向左换列）的 DirectWrite 文本格式。
fn create_vertical_format(
    canvas: &Canvas<'_>,
    font_size: f32,
    weight: DWRITE_FONT_WEIGHT,
    alignment: DWRITE_TEXT_ALIGNMENT,
    wrap: bool,
) -> Result<windows::Win32::Graphics::DirectWrite::IDWriteTextFormat> {
    let factory = canvas.dwrite_factory();
    unsafe {
        let format = factory.CreateTextFormat(
            w!("Microsoft YaHei UI"),
            None,
            weight,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            font_size.max(8.0),
            w!("zh-CN"),
        )?;
        format.SetReadingDirection(DWRITE_READING_DIRECTION_TOP_TO_BOTTOM)?;
        format.SetFlowDirection(DWRITE_FLOW_DIRECTION_RIGHT_TO_LEFT)?;
        format.SetTextAlignment(alignment)?;
        format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
        format.SetWordWrapping(if wrap {
            DWRITE_WORD_WRAPPING_WRAP
        } else {
            DWRITE_WORD_WRAPPING_NO_WRAP
        })?;
        let ellipsis = factory.CreateEllipsisTrimmingSign(&format)?;
        format.SetTrimming(
            &DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                ..Default::default()
            },
            &ellipsis,
        )?;
        Ok(format)
    }
}

/// 使用 DirectWrite 竖排布局与 180° 垂直线性渐变绘制单段竖排歌词或附属文字。
#[allow(clippy::too_many_arguments)]
fn draw_vertical_text(
    canvas: &Canvas<'_>,
    text: &str,
    rect: D2D_RECT_F,
    clip_bounds: D2D_RECT_F,
    font_size: f32,
    weight: DWRITE_FONT_WEIGHT,
    alignment: DWRITE_TEXT_ALIGNMENT,
    wrap: bool,
    sweep_progress: Option<f32>,
    lit: D2D1_COLOR_F,
    dim: D2D1_COLOR_F,
    shadow: Option<D2D1_COLOR_F>,
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if text.is_empty() || w <= 1.0 || h <= 1.0 {
        return Ok(());
    }
    let format = create_vertical_format(canvas, font_size, weight, alignment, wrap)?;
    let factory = canvas.dwrite_factory();
    let ctx = canvas.d2d_context();
    let clip = clamp_rect(rect, clip_bounds);

    canvas.with_clip(clip, || unsafe {
        let utf16: Vec<u16> = text.encode_utf16().collect();
        let layout = factory.CreateTextLayout(&utf16, &format, w.max(0.0), h.max(0.0))?;

        if let Some(sh) = shadow {
            for (dx, dy, alpha_scale) in [(1.0_f32, 1.4_f32, 0.68_f32), (0.4_f32, 0.6_f32, 0.40_f32)] {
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
            let y0 = rect.top + metrics.top;
            let text_h = metrics.height.max(1.0);
            let axis_x = rect.left + metrics.left + metrics.width * 0.5;
            let (start_pt, end_pt) = vertical_sweep_points(axis_x, y0, text_h);
            let progress = super::glyph_progress(&layout, utf16.len(), progress, metrics.top, text_h, true);
            let stops = sweep_gradient_stops(progress, lit, dim, SWEEP_FEATHER);
            let stop_collection = ID2D1RenderTarget::CreateGradientStopCollection(
                ctx,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            ctx.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: start_pt,
                    endPoint: end_pt,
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
        Ok(())
    })
}

impl LyricStyleRenderer for EditorialRenderer {
    fn id(&self) -> &'static str {
        "editorial"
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

        if self.last_index != Some(active) {
            self.last_index = Some(active);
            self.fade_secs = 0.0;
        } else if self.fade_secs < FADE_DURATION_SECS {
            self.fade_secs =
                (self.fade_secs + input.dt_secs.clamp(0.0, 0.05)).min(FADE_DURATION_SECS);
        }
        let ease = (self.fade_secs / FADE_DURATION_SECS).clamp(0.0, 1.0);
        if ease < 1.0 {
            out.animating = true;
        }

        let palette = LyricPalette::resolve_for(input);
        let align = parse_alignment(input.align);
        let main_font = (input.font_size * 1.08).clamp(16.0, 40.0);
        let trans_font = (input.font_size * 0.56).clamp(11.0, 18.0);
        let stamp_font = (input.font_size * 0.50).clamp(10.0, 15.0);

        let cur = &lyrics.lines[active];
        let translation = if input.show_translation {
            cur.translation.as_deref().filter(|s| !s.trim().is_empty())
        } else {
            None
        };
        let layout = compute_editorial_layout(
            input.width,
            input.height,
            main_font,
            trans_font,
            stamp_font,
            translation.is_some(),
            Some(&lyrics.title),
        );

        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        let sweep = compute_sweep_progress(cur, input.render_mode, input.pos_secs, line_progress);

        // 右上角竖排曲名印章
        if let (Some(stamp_rect), title) = (layout.stamp_rect, lyrics.title.trim()) {
            let mut border = palette.accent;
            border.a *= 0.72;
            let mut fill = palette.accent;
            fill.a *= 0.08;
            let seal = D2D1_ROUNDED_RECT {
                rect: stamp_rect,
                radiusX: 3.0,
                radiusY: 3.0,
            };
            canvas.solid_round_rect(seal, fill)?;
            canvas.stroke_round_rect(seal, border, 1.0)?;

            let text_rect = clamp_rect(
                D2D_RECT_F {
                    left: stamp_rect.left + 2.0,
                    top: stamp_rect.top + 4.0,
                    right: stamp_rect.right - 2.0,
                    bottom: stamp_rect.bottom - 4.0,
                },
                stamp_rect,
            );
            let mut stamp_ink = palette.accent;
            stamp_ink.a *= 0.92;
            draw_vertical_text(
                canvas,
                title,
                text_rect,
                stamp_rect,
                stamp_font,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                false,
                None,
                stamp_ink,
                stamp_ink,
                None,
            )?;
        }

        // 左侧窄栏译文与细分隔线
        if let (Some(trans_rect), Some(trans_text)) = (layout.translation_rect, translation) {
            if let Some(div_x) = layout.divider_x {
                let mut rule_col = palette.muted;
                rule_col.a *= 0.55;
                canvas.stroke_line(
                    D2D_POINT_2F {
                        x: div_x,
                        y: trans_rect.top + 4.0,
                    },
                    D2D_POINT_2F {
                        x: div_x,
                        y: (trans_rect.bottom - 4.0).max(trans_rect.top + 4.0),
                    },
                    1.0,
                    rule_col,
                )?;
            }
            let mut sub_col = palette.sub;
            sub_col.a *= 0.52 + 0.48 * ease;
            draw_vertical_text(
                canvas,
                trans_text.trim(),
                trans_rect,
                layout.bounds,
                trans_font,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                true,
                None,
                sub_col,
                sub_col,
                palette.shadow,
            )?;
        }

        // 主竖排歌词列（或间奏三点）
        if !cur.is_interlude && !cur.text.trim().is_empty() {
            out.hits.push(crate::LyricLineHit { rect: layout.main_rect, target_secs: cur.t.max(0.0) as f64 });
        }
        if cur.is_interlude {
            draw_interlude_dots(
                canvas,
                layout.main_rect,
                line_progress,
                true,
                input.elapsed_secs,
                &palette,
            )?;
            out.animating |= input.is_playing;
        } else {
            let shift_y = (1.0 - ease) * 6.0;
            let shifted = D2D_RECT_F {
                left: layout.main_rect.left,
                top: layout.main_rect.top + shift_y,
                right: layout.main_rect.right,
                bottom: layout.main_rect.bottom + shift_y,
            };
            let mut lit = palette.lit;
            lit.a *= 0.42 + 0.58 * ease;
            draw_vertical_text(
                canvas,
                &cur.text,
                shifted,
                layout.main_rect,
                main_font,
                DWRITE_FONT_WEIGHT_BOLD,
                align,
                true,
                sweep,
                lit,
                palette.dim,
                palette.shadow,
            )?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixed_cjk_and_latin_vertical_metrics() {
        assert!(is_cjk_vertical_char('光'));
        assert!(is_cjk_vertical_char('・'));
        assert!(!is_cjk_vertical_char('A'));
        assert!(!is_cjk_vertical_char(' '));

        let cjk_only = estimate_vertical_column_height("星轨微光", 20.0);
        let latin_only = estimate_vertical_column_height("Lumi", 20.0);
        let mixed = estimate_vertical_column_height("星轨 Lumi 微光", 20.0);

        assert!(cjk_only > latin_only);
        assert!(mixed > cjk_only);
        assert!(mixed.is_finite());
        assert!(estimate_vertical_column_height("", 18.0) >= 18.0);
        assert!(estimate_vertical_column_height("abc", f32::NAN) >= 1.0);
    }

    #[test]
    fn vertical_clipping_and_layout_bounds_clamp() {
        let bounds = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 260.0,
            bottom: 320.0,
        };
        let overflow = D2D_RECT_F {
            left: -20.0,
            top: -15.0,
            right: 400.0,
            bottom: 500.0,
        };
        let clamped = clamp_rect(overflow, bounds);
        assert_eq!(clamped.left, 0.0);
        assert_eq!(clamped.top, 0.0);
        assert_eq!(clamped.right, 260.0);
        assert_eq!(clamped.bottom, 320.0);

        let full = compute_editorial_layout(260.0, 320.0, 26.0, 14.0, 12.0, true, Some("星轨微光"));
        let trans = full.translation_rect.expect("translation column should fit");
        let stamp = full.stamp_rect.expect("title stamp should fit");
        assert!(trans.right <= full.main_rect.left);
        assert!(full.main_rect.right <= stamp.left);
        assert!(full.main_rect.top >= full.bounds.top);
        assert!(full.main_rect.bottom <= full.bounds.bottom);
        assert!(stamp.right <= full.bounds.right);

        // 极窄窗口下安全降级并保持不越界
        let tight = compute_editorial_layout(40.0, 30.0, 26.0, 14.0, 12.0, true, Some("Very Long Title"));
        assert!(tight.translation_rect.is_none());
        assert!(tight.stamp_rect.is_none());
        assert!(tight.main_rect.left >= 0.0 && tight.main_rect.right <= 40.0);
        assert!(tight.main_rect.top >= 0.0 && tight.main_rect.bottom <= 30.0);
    }

    #[test]
    fn sweep_gradient_is_strictly_vertical_top_to_bottom() {
        for (x, y, h) in [
            (120.0, 20.0, 180.0),
            (0.0, 0.0, 0.0),
            (50.0, 10.0, -40.0),
            (72.5, 16.0, f32::NAN),
        ] {
            let (start, end) = vertical_sweep_points(x, y, h);
            assert_eq!(start.x, end.x, "sweep gradient must not be horizontal");
            assert!(start.y < end.y, "sweep gradient must run top-to-bottom (180 deg)");
        }

        let lit = D2D1_COLOR_F {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        };
        let dim = D2D1_COLOR_F {
            r: 0.5,
            g: 0.5,
            b: 0.5,
            a: 0.4,
        };
        let stops = sweep_gradient_stops(0.5, lit, dim, SWEEP_FEATHER);
        assert!(stops[0].position <= stops[1].position);
        assert!(stops[1].position <= stops[2].position);
        assert!(stops[2].position <= stops[3].position);
        assert_eq!(stops[0].position, 0.0);
        assert_eq!(stops[3].position, 1.0);
    }
}
