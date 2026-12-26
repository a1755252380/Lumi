use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::Common::D2D_RECT_F,
        DirectWrite::{DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL},
    },
    core::Result,
};

use crate::{
    LyricsFrameInput, LyricsFrameOutput,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots, parse_alignment},
    tokenize::compute_sweep_progress,
};

/// 极简聚焦（单行双语）：大字主行 + 译文（无译文智能兜底 `Next · …`）。
#[derive(Default)]
pub struct FocusRenderer {
    last_index: Option<usize>,
    fade_secs: f32,
}

impl LyricStyleRenderer for FocusRenderer {
    fn id(&self) -> &'static str {
        "focus"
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
        } else if self.fade_secs < 0.16 {
            self.fade_secs = (self.fade_secs + input.dt_secs.clamp(0.0, 0.05)).min(0.16);
        }
        let ease = (self.fade_secs / 0.16).clamp(0.0, 1.0);
        if ease < 1.0 {
            out.animating = true;
        }

        let palette = LyricPalette::resolve_for(input);
        let align = parse_alignment(input.align);
        let pad_x = 18.0_f32;
        let pad_y = 10.0_f32;
        let inner_h = (input.height - pad_y * 2.0).max(24.0);
        let font_size = (input.font_size * 1.12).clamp(18.0, 42.0);
        let sub_font = (input.font_size * 0.62).clamp(12.0, 22.0);

        let cur = &lyrics.lines[active];
        let next = lyrics.lines.get(active + 1);
        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        let sweep = compute_sweep_progress(cur, input.render_mode, input.pos_secs, line_progress);

        let sub_text = if input.show_translation {
            if let Some(trans) = cur.translation.as_deref().filter(|s| !s.trim().is_empty()) {
                Some(trans.to_owned())
            } else {
                next.filter(|n| !n.is_interlude && !n.text.trim().is_empty())
                    .map(|n| format!("下一句 · {}", n.text.trim()))
            }
        } else {
            None
        };

        let main_h = if sub_text.is_some() {
            inner_h * 0.62
        } else {
            inner_h
        };
        let shift_y = (1.0 - ease) * 5.0;
        let main_rect = D2D_RECT_F {
            left: pad_x,
            top: pad_y + shift_y,
            right: (input.width - pad_x).max(pad_x + 1.0),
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
            let mut lit = palette.lit;
            lit.a *= 0.45 + 0.55 * ease;
            out.hits.push(crate::LyricLineHit { rect: main_rect, target_secs: cur.t.max(0.0) as f64 });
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

        if let Some(sub) = sub_text {
            let sub_rect = D2D_RECT_F {
                left: pad_x,
                top: pad_y + main_h,
                right: (input.width - pad_x).max(pad_x + 1.0),
                bottom: pad_y + inner_h,
            };
            let mut sub_col = palette.sub;
            sub_col.a *= 0.5 + 0.5 * ease;
            canvas.draw_swept_text(
                &sub,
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

        Ok(())
    }
}
