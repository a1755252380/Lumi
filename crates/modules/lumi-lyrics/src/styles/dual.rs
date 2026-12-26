use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::Common::D2D_RECT_F,
        DirectWrite::{
            DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
        },
    },
    core::Result,
};

use crate::{
    LyricsFrameInput, LyricsFrameOutput,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots},
    tokenize::compute_sweep_progress,
};

/// 经典双行交错（KTV）：奇偶双槽左右交错，柔切透明/位移过渡。
#[derive(Default)]
pub struct DualRenderer {
    last_index: Option<usize>,
    fade_secs: f32,
}

impl LyricStyleRenderer for DualRenderer {
    fn id(&self) -> &'static str {
        "dual"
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
        } else if self.fade_secs < 0.14 {
            self.fade_secs = (self.fade_secs + input.dt_secs.clamp(0.0, 0.05)).min(0.14);
        }
        let ease = (self.fade_secs / 0.14).clamp(0.0, 1.0);
        if ease < 1.0 {
            out.animating = true;
        }

        let palette = LyricPalette::resolve_for(input);
        let pad_x = 18.0_f32;
        let pad_y = 12.0_f32;
        let inner_h = (input.height - pad_y * 2.0).max(20.0);
        let row_h = inner_h * 0.5;
        let font_size = input.font_size.clamp(16.0, 38.0);
        let next_font = (font_size * 0.80).clamp(13.0, 28.0);

        let cur_line = &lyrics.lines[active];
        let next_line = lyrics.lines.get(active + 1);
        let top_is_active = active % 2 == 0;
        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        let sweep = compute_sweep_progress(cur_line, input.render_mode, input.pos_secs, line_progress);

        let top_rect = D2D_RECT_F {
            left: pad_x,
            top: pad_y,
            right: (input.width - pad_x).max(pad_x + 1.0),
            bottom: pad_y + row_h,
        };
        let bot_rect = D2D_RECT_F {
            left: pad_x,
            top: pad_y + row_h,
            right: (input.width - pad_x).max(pad_x + 1.0),
            bottom: pad_y + inner_h,
        };

        let (active_rect, preview_rect, active_align, preview_align) = if top_is_active {
            (
                top_rect,
                bot_rect,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
            )
        } else {
            (
                bot_rect,
                top_rect,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                DWRITE_TEXT_ALIGNMENT_LEADING,
            )
        };

        if cur_line.is_interlude {
            draw_interlude_dots(
                canvas,
                active_rect,
                line_progress,
                true,
                input.elapsed_secs,
                &palette,
            )?;
            out.animating |= input.is_playing;
        } else {
            let offset_y = (1.0 - ease) * 4.0;
            let shifted = D2D_RECT_F {
                top: active_rect.top + offset_y,
                bottom: active_rect.bottom + offset_y,
                ..active_rect
            };
            out.hits.push(crate::LyricLineHit { rect: shifted, target_secs: cur_line.t.max(0.0) as f64 });
            canvas.draw_swept_text(
                &cur_line.text,
                shifted,
                font_size,
                DWRITE_FONT_WEIGHT_BOLD,
                active_align,
                Some(sweep.unwrap_or(line_progress)),
                palette.lit,
                if sweep.is_some() { palette.dim } else { palette.lit },
                palette.shadow,
            )?;
        }

        if let Some(next) = next_line {
            if !next.is_interlude && !next.text.trim().is_empty() {
                out.hits.push(crate::LyricLineHit { rect: preview_rect, target_secs: next.t.max(0.0) as f64 });
            }
            let text = if next.is_interlude {
                "···"
            } else {
                next.text.as_str()
            };
            let mut preview_col = palette.muted;
            preview_col.a *= 0.65 + 0.35 * ease;
            canvas.draw_swept_text(
                text,
                preview_rect,
                next_font,
                DWRITE_FONT_WEIGHT_NORMAL,
                preview_align,
                None,
                preview_col,
                preview_col,
                palette.shadow,
            )?;
        }

        Ok(())
    }
}
