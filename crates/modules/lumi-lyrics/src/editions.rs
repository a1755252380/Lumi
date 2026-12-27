//! 独立卡片的文字效果。时间全部来自播放位置，暂停、拖动、倒退时可以直接重建同一帧。
use crate::{
    LyricLineHit, LyricsFrameInput, LyricsFrameOutput,
    styles::{
        LyricPalette, LyricStyleRenderer, draw_interlude_dots,
        kinetic::{WordTiming, group_syllables, resolve_word_timings},
    },
    tokenize::compute_sweep_progress,
};
use lumi_core::lyrics::LyricsLine;
use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
        DirectWrite::{
            DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING,
        },
    },
    core::Result,
};

#[derive(Default)]
pub(crate) struct CardEffects {
    source: Option<(LyricsLine, u32, bool)>,
    words: Vec<WordTiming>,
}

fn bounds(w: f32, y: f32, h: f32) -> D2D_RECT_F {
    let inset = (w * 0.045).clamp(2., 12.);
    D2D_RECT_F {
        left: inset,
        top: y,
        right: w - inset,
        bottom: y + h,
    }
}

fn register(out: &mut LyricsFrameOutput, line: &LyricsLine, rect: D2D_RECT_F) {
    if !line.is_interlude && !line.text.trim().is_empty() {
        out.hits.push(LyricLineHit {
            rect,
            target_secs: line.t.max(0.) as f64,
        });
    }
}

impl LyricStyleRenderer for CardEffects {
    fn id(&self) -> &'static str {
        "card_effects"
    }
    fn draw(
        &mut self,
        c: &Canvas<'_>,
        input: &LyricsFrameInput<'_>,
        out: &mut LyricsFrameOutput,
    ) -> Result<()> {
        let Some(lyrics) = input.lyrics else {
            return Ok(());
        };
        let Some(i) = lyrics.active_index_at(input.pos_secs) else {
            return Ok(());
        };
        let line = &lyrics.lines[i];
        let palette = LyricPalette::resolve_for(input);
        let (w, h) = (input.width, input.height);
        let progress = lyrics.line_progress_at(i, input.pos_secs, input.duration_secs);
        out.animating = input.is_playing && lyrics.is_synced();
        if line.is_interlude {
            return draw_interlude_dots(
                c,
                bounds(w, 0., h),
                progress,
                true,
                input.pos_secs,
                &palette,
            );
        }
        let font = input.font_size.min(w * 0.15).min(h * 0.45).clamp(11., 34.);
        let sub_size = (font * 0.64).clamp(10., 18.);
        let sub_h = sub_size * 1.48;
        let translation = line
            .translation
            .as_deref()
            .filter(|s| input.show_translation && !s.trim().is_empty() && h >= font * 1.3 + sub_h);
        let reserve = if translation.is_some() { sub_h } else { 0. };
        let main_h = (font * 1.55).min(h - reserve);
        let y = (h - main_h - reserve) * 0.5;
        let rect = bounds(w, y, main_h);
        register(out, line, rect);
        if let Some(sub) = translation {
            c.draw_swept_text(
                sub,
                bounds(w, y + main_h, sub_h),
                sub_size,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                None,
                palette.sub,
                palette.sub,
                palette.shadow,
            )?;
        }
        let sweep = compute_sweep_progress(line, input.render_mode, input.pos_secs, progress);
        let follow = sweep.unwrap_or(progress);
        if input.style == "staircase" {
            // 上一句靠左、下一句靠右，当前句从上一阶的方向缓入。
            let ease = (1. - ((input.pos_secs - line.t) / 0.32).clamp(0., 1.)).powi(3);
            if y >= sub_h {
                for (index, top, align) in [
                    (
                        i.checked_sub(1),
                        y - sub_h - ((y - sub_h) * 0.35),
                        DWRITE_TEXT_ALIGNMENT_LEADING,
                    ),
                    (
                        Some(i + 1),
                        h - y + ((y - sub_h) * 0.35),
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                    ),
                ] {
                    let Some(other) = index
                        .and_then(|j| lyrics.lines.get(j))
                        .filter(|l| !l.is_interlude)
                    else {
                        continue;
                    };
                    let r = bounds(w, top, sub_h);
                    register(out, other, r);
                    c.draw_swept_text(
                        &other.text,
                        r,
                        sub_size,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        align,
                        None,
                        palette.muted,
                        palette.muted,
                        palette.shadow,
                    )?;
                }
            }
            let step = w * 0.055;
            let r = D2D_RECT_F {
                left: rect.left + step * (1. + ease),
                right: rect.right - step * (1. - ease),
                ..rect
            };
            if w > 110. {
                let x = rect.left + 1.0;
                c.stroke_line(
                    D2D_POINT_2F {
                        x,
                        y: y + main_h * 0.22,
                    },
                    D2D_POINT_2F {
                        x,
                        y: y + main_h * 0.78,
                    },
                    2.5,
                    palette.accent,
                )?;
            }
            return c.draw_swept_text(
                &line.text,
                r,
                font,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                Some(follow),
                palette.lit,
                if sweep.is_some() {
                    palette.dim
                } else {
                    palette.lit
                },
                palette.shadow,
            );
        }
        let end = lyrics
            .lines
            .get(i + 1)
            .map(|l| l.t)
            .or(input.duration_secs)
            .unwrap_or(line.t + 4.);
        let end_ms = (end.max(line.t + 0.2) * 1000.) as u32;
        let grouped = !line.spans.is_empty() && input.style != "typewriter";
        if self
            .source
            .as_ref()
            .is_none_or(|(src, t, group)| src != line || *t != end_ms || *group != grouped)
        {
            self.words = resolve_word_timings(line, (line.t * 1000.) as u32, end_ms);
            if grouped {
                group_syllables(&line.text, &mut self.words);
            }
            self.source = Some((line.clone(), end_ms, grouped));
        }
        let now = if line.spans.is_empty() {
            line.t * 1000.0 + progress * (end_ms as f32 - line.t * 1000.0)
        } else {
            input.pos_secs * 1000.0
        };
        let word = self.words.iter().rev().find(|word| {
            word.start_ms as f32 <= now
                && line
                    .text
                    .get(word.byte_from..word.byte_to)
                    .is_some_and(|s| !s.trim().is_empty())
        });
        if input.style == "typewriter" {
            // 保留已唱文本尾部，滚动由同一套 DirectWrite 排版完成，避免中途切断 UTF-8 字符。
            let count = if !lyrics.is_synced() || self.words.is_empty() || progress >= 0.999 {
                line.text.len()
            } else {
                word.map_or(0, |w| w.byte_to)
            };
            let text = &line.text[..count];
            let width = (rect.right - rect.left - 6.).max(1.);
            let ink_width = c.label_width_bold(text, font)?;
            let r = D2D_RECT_F {
                right: rect.left + width,
                ..rect
            };
            c.draw_swept_text(
                text,
                r,
                font,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                Some(1.),
                palette.lit,
                palette.lit,
                palette.shadow,
            )?;
            let x = rect.left + ink_width.min(width) + 3.;
            let mut cursor = palette.accent;
            if input.is_playing {
                cursor.a *= 0.60 + 0.40 * (input.pos_secs * 8.).cos();
            }
            c.stroke_line(
                D2D_POINT_2F {
                    x,
                    y: y + main_h * 0.16,
                },
                D2D_POINT_2F {
                    x,
                    y: y + main_h * 0.84,
                },
                2.,
                cursor,
            )?;
            return Ok(());
        }
        // 聚光词保留整行作上下文，超窄卡片只显示当前词和译文。
        if y >= sub_h {
            c.draw_swept_text(
                &line.text,
                bounds(w, (y - sub_h) * 0.65, sub_h),
                sub_size,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                Some(follow),
                palette.sub,
                palette.sub,
                palette.shadow,
            )?;
        }
        let (text, lift) = if let Some(word) = word.filter(|_| lyrics.is_synced()) {
            let age = ((now - word.start_ms as f32) / 220.).clamp(0., 1.);
            (
                &line.text[word.byte_from..word.byte_to],
                (age * std::f32::consts::PI).sin(),
            )
        } else {
            (line.text.as_str(), 0.)
        };
        let size = (font * (1.12 + 0.09 * lift)).min(main_h * 0.78);
        let width = c.label_width_bold(text, size)?.min(rect.right - rect.left);
        let mut glow = palette.accent;
        glow.a *= 0.22 + 0.1 * lift;
        c.radial_ellipse(
            D2D_POINT_2F {
                x: w * 0.5,
                y: y + main_h * 0.52,
            },
            (width * 0.8 + 12.).min(w * 0.5),
            main_h * 0.62,
            glow,
            windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F { a: 0., ..glow },
        )?;
        c.draw_swept_text(
            text,
            rect,
            size,
            DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            Some(follow),
            palette.lit,
            palette.lit,
            palette.shadow,
        )
    }
}
