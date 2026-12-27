use lumi_core::lyrics::LyricsLine;
use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
            D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            D2D1_ROUNDED_RECT, ID2D1RenderTarget,
        },
        DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_BOLD,
            DWRITE_FONT_WEIGHT_NORMAL, DWRITE_HIT_TEST_METRICS,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_METRICS,
            DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_WORD_WRAPPING_NO_WRAP,
        },
    },
    core::{Result, w},
};

use crate::{
    LyricLineHit, LyricsFrameInput, LyricsFrameOutput,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots, parse_alignment},
    tokenize::estimate_token_weights,
};

/// 判定为“长音/延音词”的持续时间阈值（毫秒）：超过该阈值触发上浮与专辑色柔光晕染。
pub const SUSTAINED_WORD_MS: u32 = 600;
/// 单词切入时的弹性果冻过冲动画时长（秒）。
const WORD_ANIM_SECS: f32 = 0.42;
/// 延音词最大上浮位移（逻辑 DIP，负值向上）。
const SUSTAINED_FLOAT_Y: f32 = -6.5;

/// 单个词/字的 UTF-16 布局范围与毫秒时间片。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WordTiming {
    pub byte_from: usize,
    pub byte_to: usize,
    pub utf16_start: u32,
    pub utf16_len: u32,
    pub start_ms: u32,
    pub end_ms: u32,
}

impl WordTiming {
    #[inline]
    pub fn duration_ms(&self) -> u32 {
        self.end_ms.saturating_sub(self.start_ms)
    }

    #[inline]
    pub fn is_sustained(&self) -> bool {
        self.duration_ms() >= SUSTAINED_WORD_MS
    }
}

/// 单个词的实时动效状态。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WordMotion {
    pub scale_x: f32,
    pub scale_y: f32,
    pub skew_x: f32,
    pub dy: f32,
    pub glow_alpha: f32,
    pub active: bool,
    pub completed: bool,
}

/// 将 UTF-8 字节偏移安全换算为 UTF-16 代码单元偏移。
/// 若偏移落在字符边界内，则向下吸附到最近的合法字符边界，避免切片 panic。
pub fn utf8_byte_to_utf16_offset(text: &str, byte_offset: usize) -> u32 {
    let clamped = byte_offset.min(text.len());
    let mut utf16 = 0_u32;
    for (idx, ch) in text.char_indices() {
        if idx >= clamped {
            break;
        }
        utf16 = utf16.saturating_add(ch.len_utf16() as u32);
    }
    utf16
}

/// `ease-jelly` 弹性果冻过冲曲线：
/// `t ∈ [0.0, 1.0]` 时先快速冲高超过 `1.0`（峰值约 `1.22`），再以阻尼正弦柔和回落至 `1.0`。
pub fn ease_jelly(t: f32) -> f32 {
    if !t.is_finite() || t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    // 欠阻尼指数衰减余弦，保证 t=0 -> 0、t=1 -> 1 且中间存在明显弹性过冲。
    let decay = (-6.2 * t).exp();
    let osc = (t * std::f32::consts::PI * 2.65).cos();
    let blend = 1.0 - t * t;
    1.0 - decay * osc * blend
}

/// 将歌词行拆分为逐词时间片：
/// - 若存在 `line.spans`，直接使用精确的毫秒时间片与字节区间；
/// - 否则回退至 `tokenize::estimate_token_weights`，按整行起止毫秒估算区间。
pub fn resolve_word_timings(line: &LyricsLine, line_start_ms: u32, line_end_ms: u32) -> Vec<WordTiming> {
    if line.is_interlude || line.text.is_empty() {
        return Vec::new();
    }
    if !line.spans.is_empty() {
        return line
            .spans
            .iter()
            .filter_map(|span| {
                let byte_from = span.from.min(line.text.len());
                let byte_to = span.to.min(line.text.len());
                if byte_to <= byte_from {
                    return None;
                }
                let utf16_start = utf8_byte_to_utf16_offset(&line.text, byte_from);
                let utf16_end = utf8_byte_to_utf16_offset(&line.text, byte_to);
                if utf16_end <= utf16_start {
                    return None;
                }
                Some(WordTiming {
                    byte_from,
                    byte_to,
                    utf16_start,
                    utf16_len: utf16_end - utf16_start,
                    start_ms: span.start_ms,
                    end_ms: span.end_ms.max(span.start_ms.saturating_add(1)),
                })
            })
            .collect();
    }

    let tokens = estimate_token_weights(&line.text);
    if tokens.is_empty() {
        return Vec::new();
    }
    let span_ms = line_end_ms.saturating_sub(line_start_ms).max(200) as f32;
    crate::tokenize::token_ranges(&line.text)
        .zip(tokens)
        .filter_map(|((byte_from, byte_to), tok)| {
            let utf16_start = utf8_byte_to_utf16_offset(&line.text, byte_from);
            let utf16_end = utf8_byte_to_utf16_offset(&line.text, byte_to);
            if utf16_end <= utf16_start {
                return None;
            }
            let start_ms = line_start_ms.saturating_add((tok.start * span_ms).round() as u32);
            let end_ms = line_start_ms
                .saturating_add((tok.end * span_ms).round() as u32)
                .max(start_ms.saturating_add(1));
            Some(WordTiming {
                byte_from,
                byte_to,
                utf16_start,
                utf16_len: utf16_end - utf16_start,
                start_ms,
                end_ms,
            })
        })
        .collect()
}

/// 根据当前播放位置和单词切入动画进度计算单个词的缩放、错切、上浮与柔光参数。
pub fn compute_word_motion(word: &WordTiming, pos_ms: f32, anim_t: f32) -> WordMotion {
    let start = word.start_ms as f32;
    let end = word.end_ms.max(word.start_ms.saturating_add(1)) as f32;
    let t = anim_t.clamp(0.0, 1.0);
    if pos_ms < start {
        return WordMotion {
            scale_x: 1.0,
            scale_y: 1.0,
            skew_x: 0.0,
            dy: 0.0,
            glow_alpha: 0.0,
            active: false,
            completed: false,
        };
    }
    if pos_ms >= end {
        return WordMotion {
            scale_x: 1.0,
            scale_y: 1.0,
            skew_x: 0.0,
            dy: 0.0,
            glow_alpha: 0.0,
            active: false,
            completed: true,
        };
    }

    let word_prog = ((pos_ms - start) / (end - start)).clamp(0.0, 1.0);
    let jelly = ease_jelly(t);
    // 激活词切入时从 0.94 过冲到 ~1.20，随后柔和稳定在 1.08。
    let scale_x = 1.0 + 0.08 * jelly + (jelly - 1.0).max(0.0) * 0.48;
    let scale_y = 1.0 + 0.10 * jelly + (jelly - 1.0).max(0.0) * 0.56;
    let skew_x = if t < 1.0 {
        (-6.0 * t).exp() * (t * std::f32::consts::PI * 3.0).sin() * 0.06
    } else {
        0.0
    };

    // 长音/延音词（>= 600ms）随演唱进度平滑上浮并点亮专辑色柔光。
    let (dy, glow_alpha) = if word.is_sustained() {
        let lift_curve = (word_prog * std::f32::consts::PI).sin().clamp(0.0, 1.0);
        let float_y = SUSTAINED_FLOAT_Y * lift_curve.max(jelly * 0.42).clamp(0.0, 1.0);
        let glow = (0.35 + 0.65 * lift_curve).clamp(0.0, 1.0);
        (float_y, glow)
    } else {
        (-2.2 * jelly, 0.0)
    };

    WordMotion {
        scale_x: scale_x.clamp(0.85, 1.38),
        scale_y: scale_y.clamp(0.85, 1.42),
        skew_x,
        dy,
        glow_alpha,
        active: true,
        completed: false,
    }
}

/// 英文连续音节共用一个动效包围盒，原始音节仍负责扫色。
pub(crate) fn group_syllables(text: &str, words: &mut Vec<WordTiming>) {
    let mut count = 0;
    for i in 0..words.len() {
        let word = words[i];
        if count > 0 {
            let prev = &mut words[count - 1];
            if prev.byte_to == word.byte_from
                && text.as_bytes()[prev.byte_to - 1].is_ascii_alphabetic()
                && text.as_bytes()[word.byte_from].is_ascii_alphabetic()
            {
                prev.byte_to = word.byte_to;
                prev.utf16_len = word.utf16_start + word.utf16_len - prev.utf16_start;
                prev.end_ms = word.end_ms;
                continue;
            }
        }
        words[count] = word;
        count += 1;
    }
    words.truncate(count);
}

fn find_active_word(words: &[WordTiming], pos_ms: f32) -> Option<usize> {
    if words.is_empty() || !pos_ms.is_finite() {
        return None;
    }
    words
        .iter()
        .position(|w| pos_ms >= w.start_ms as f32 && pos_ms < w.end_ms as f32)
}

/// 动能排版（Kinetic Typography）：
/// 基于 DirectWrite `HitTestTextRange` 逐词拆分包围盒，激活词施加 `ease-jelly` 弹性果冻过冲，
/// 长音/延音词（>= 600ms）触发上浮与专辑强调色柔光；暂停且动画落位时保持 0 FPS。
#[derive(Default)]
pub struct KineticRenderer {
    last_track_key: Option<(String, String, usize)>,
    last_active_line: Option<usize>,
    last_active_word: Option<usize>,
    word_anim_secs: f32,
    timing_source: Option<(LyricsLine, u32, u32)>,
    timings: Vec<WordTiming>,
    layout: Option<KineticLayout>,
}

struct KineticLayout {
    key: (u64, f32, f32, f32, i32),
    layout: windows::Win32::Graphics::DirectWrite::IDWriteTextLayout,
    metrics: DWRITE_TEXT_METRICS,
    units: usize,
}

impl KineticRenderer {
    fn advance_animation(
        &mut self,
        track_key: (String, String, usize),
        active_line: usize,
        active_word: Option<usize>,
        dt_secs: f32,
        is_playing: bool,
    ) -> (f32, bool) {
        let track_changed = self.last_track_key.as_ref() != Some(&track_key);
        let line_changed = self.last_active_line != Some(active_line);
        let word_changed = self.last_active_word != active_word;

        if track_changed || line_changed || word_changed {
            self.last_track_key = Some(track_key);
            self.last_active_line = Some(active_line);
            self.last_active_word = active_word;
            if is_playing {
                self.word_anim_secs = 0.0;
            } else {
                // 暂停状态下切换行/词时直接落位，避免无意义的后台帧消耗。
                self.word_anim_secs = WORD_ANIM_SECS;
            }
        } else if self.word_anim_secs < WORD_ANIM_SECS {
            let dt = if dt_secs.is_finite() {
                dt_secs.clamp(0.0, 0.05)
            } else {
                0.0
            };
            self.word_anim_secs = (self.word_anim_secs + dt).min(WORD_ANIM_SECS);
        }

        let t = (self.word_anim_secs / WORD_ANIM_SECS).clamp(0.0, 1.0);
        let anim_running = t < 1.0;
        (t, anim_running)
    }
}

impl LyricStyleRenderer for KineticRenderer {
    fn id(&self) -> &'static str {
        "kinetic"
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

        let cur = &lyrics.lines[active];
        let palette = LyricPalette::resolve_for(input);
        let align = parse_alignment(input.align);
        let pad_x = 18.0_f32;
        let pad_y = 10.0_f32;
        let inner_h = (input.height - pad_y * 2.0).max(24.0);
        let inner_w = (input.width - pad_x * 2.0).max(16.0);

        let trans_text = if input.show_translation {
            cur.translation
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        let main_h = if trans_text.is_some() {
            inner_h * 0.64
        } else {
            inner_h
        };
        let main_rect = D2D_RECT_F {
            left: pad_x,
            top: pad_y,
            right: pad_x + inner_w,
            bottom: pad_y + main_h,
        };

        let line_progress = lyrics.line_progress_at(active, input.pos_secs, input.duration_secs);
        if !cur.is_interlude && !cur.text.trim().is_empty() {
            out.hits.push(LyricLineHit {
                rect: main_rect,
                target_secs: cur.t.max(0.0) as f64,
            });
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
            if input.is_playing {
                out.animating = true;
            }
            return Ok(());
        }

        let line_start_ms = (cur.t.max(0.0) * 1000.0).round() as u32;
        let line_end_secs = lyrics
            .lines
            .get(active + 1)
            .map(|next| next.t)
            .or_else(|| input.duration_secs.filter(|d| d.is_finite() && *d > cur.t))
            .unwrap_or(cur.t + 4.0);
        let line_end_ms = (line_end_secs.max(cur.t + 0.2) * 1000.0).round() as u32;

        // 估算词片以整行进度为坐标，跳过句末间奏。真实词片始终使用播放器绝对时间。
        let pos_ms = if cur.spans.is_empty() && input.pos_secs >= cur.t {
            if line_progress >= 1.0 {
                line_end_ms as f32 + 1.0
            } else {
                line_start_ms as f32 + line_progress * line_end_ms.saturating_sub(line_start_ms) as f32
            }
        } else {
            input.pos_secs.max(0.0) * 1000.0
        };

        // 时间片只随行内容或行结束时间变化，拖动进度不需要重新分词。
        if self.timing_source.as_ref().is_none_or(|(line, start, end)| {
            line != cur || *start != line_start_ms || *end != line_end_ms
        }) {
            self.layout = None;
            self.timings = resolve_word_timings(cur, line_start_ms, line_end_ms);
            if !cur.spans.is_empty() {
                group_syllables(&cur.text, &mut self.timings);
            }
            self.timing_source = Some((cur.clone(), line_start_ms, line_end_ms));
        }
        let active_word = find_active_word(&self.timings, pos_ms);
        let track_key = (
            lyrics.title.clone(),
            lyrics.artist.clone(),
            lyrics.lines.len(),
        );
        let (anim_t, anim_running) = self.advance_animation(
            track_key,
            active,
            active_word,
            input.dt_secs,
            input.is_playing,
        );

        // 仅在播放中或切词果冻动效尚未落位时请求继续出帧；暂停且落位保持 0 FPS。
        if input.is_playing || anim_running {
            out.animating = true;
        }

        let font_size = (input.font_size * 1.10).clamp(18.0, 42.0);
        let dwrite = canvas.dwrite_factory();
        let d2d = canvas.d2d_context();

        unsafe {
            let key = (
                canvas.device_generation(),
                font_size,
                inner_w,
                main_h,
                align.0,
            );
            if self.layout.as_ref().is_none_or(|cached| cached.key != key) {
                let format = dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_BOLD,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    font_size,
                    w!("zh-CN"),
                )?;
                format.SetTextAlignment(align)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let utf16: Vec<u16> = cur.text.encode_utf16().collect();
                let layout = dwrite.CreateTextLayout(&utf16, &format, inner_w, main_h)?;

                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                if metrics.width > inner_w {
                    layout.SetMaxWidth(metrics.widthIncludingTrailingWhitespace + 1.0)?;
                    layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                }
                self.layout = Some(KineticLayout {
                    key,
                    layout,
                    metrics,
                    units: utf16.len(),
                });
            }
            let Some(cached) = &self.layout else {
                return Ok(());
            };
            let layout = cached.layout.clone();
            let metrics = cached.metrics;
            let mut origin_x = main_rect.left;
            let edge = if metrics.width > inner_w || !cur.spans.is_empty() {
                let progress = crate::tokenize::compute_sweep_progress(cur, "yrc", input.pos_secs, line_progress)
                    .unwrap_or(line_progress);
                super::glyph_progress(&layout, cached.units, progress, metrics.left, metrics.width, false)
            } else {
                0.0
            };
            if metrics.width > inner_w {
                origin_x -=
                    (edge * metrics.width - inner_w * 0.46).clamp(0.0, metrics.width - inner_w);
            }
            let mut metrics_buf = vec![DWRITE_HIT_TEST_METRICS::default(); 8];
            let lit_brush = d2d.CreateSolidColorBrush(&palette.lit, None)?;
            let dim_brush = d2d.CreateSolidColorBrush(&palette.dim, None)?;

            for word in &self.timings {
                let mut actual_count = 0_u32;
                let hr = layout.HitTestTextRange(
                    word.utf16_start,
                    word.utf16_len,
                    origin_x,
                    main_rect.top,
                    Some(&mut metrics_buf),
                    &mut actual_count,
                );
                // 极少见的多行/多段情况动态扩容一次重试。
                if hr.is_err() && actual_count as usize > metrics_buf.len() {
                    metrics_buf.resize(actual_count as usize, DWRITE_HIT_TEST_METRICS::default());
                    layout.HitTestTextRange(
                        word.utf16_start,
                        word.utf16_len,
                        origin_x,
                        main_rect.top,
                        Some(&mut metrics_buf),
                        &mut actual_count,
                    )?;
                }
                let count = (actual_count as usize).min(metrics_buf.len());
                if count == 0 {
                    continue;
                }

                // 合并该词命中的所有包围盒。
                let first = &metrics_buf[0];
                let mut word_rect = D2D_RECT_F {
                    left: first.left,
                    top: first.top,
                    right: first.left + first.width.max(1.0),
                    bottom: first.top + first.height.max(1.0),
                };
                for m in &metrics_buf[1..count] {
                    word_rect.left = word_rect.left.min(m.left);
                    word_rect.top = word_rect.top.min(m.top);
                    word_rect.right = word_rect.right.max(m.left + m.width);
                    word_rect.bottom = word_rect.bottom.max(m.top + m.height);
                }

                if word_rect.right < main_rect.left - 8.0 || word_rect.left > main_rect.right + 8.0 {
                    continue;
                }
                let motion = compute_word_motion(word, pos_ms, anim_t);
                let pivot_x = (word_rect.left + word_rect.right) * 0.5;
                let pivot_y = (word_rect.top + word_rect.bottom) * 0.5;
                let clip_pad_x = 1.5_f32;
                let clip_rect = D2D_RECT_F {
                    left: (word_rect.left - clip_pad_x).max(main_rect.left - 8.0),
                    top: word_rect.top - 12.0,
                    right: (word_rect.right + clip_pad_x).min(main_rect.right + 8.0),
                    bottom: word_rect.bottom + 12.0,
                };

                canvas.with_translation(0.0, motion.dy, || {
                    canvas.with_jelly_transform(
                        pivot_x,
                        pivot_y,
                        motion.scale_x,
                        motion.scale_y,
                        motion.skew_x,
                        0.0,
                        || {
                            // 长音/延音词（>= 600ms）在底层绘制多层专辑强调色柔光晕染。
                            if motion.glow_alpha > 0.01 {
                                let glow_base = palette.accent;
                                for (expand, alpha_scale) in [
                                    (10.0_f32, 0.10_f32),
                                    (5.5_f32, 0.16_f32),
                                    (2.5_f32, 0.22_f32),
                                ] {
                                    let halo = D2D1_ROUNDED_RECT {
                                        rect: D2D_RECT_F {
                                            left: word_rect.left - expand,
                                            top: word_rect.top - expand * 0.45,
                                            right: word_rect.right + expand,
                                            bottom: word_rect.bottom + expand * 0.45,
                                        },
                                        radiusX: expand + 4.0,
                                        radiusY: expand + 4.0,
                                    };
                                    let col = D2D1_COLOR_F {
                                        a: (glow_base.a * motion.glow_alpha * alpha_scale)
                                            .clamp(0.0, 1.0),
                                        ..glow_base
                                    };
                                    canvas.solid_round_rect(halo, col)?;
                                }
                            }

                            canvas.with_clip(clip_rect, || {
                                if let Some(sh) = palette.shadow {
                                    let sh_col = D2D1_COLOR_F {
                                        a: (sh.a * 0.65).clamp(0.0, 1.0),
                                        ..sh
                                    };
                                    let sh_brush = d2d.CreateSolidColorBrush(&sh_col, None)?;
                                    ID2D1RenderTarget::DrawTextLayout(
                                        d2d,
                                        D2D_POINT_2F {
                                            x: origin_x,
                                            y: main_rect.top + 1.4,
                                        },
                                        &layout,
                                        &sh_brush,
                                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                    );
                                }

                                if motion.active && motion.glow_alpha > 0.01 {
                                    // 延音词叠加一层轻微的专辑色文字外发光描影。
                                    let accent_shadow = D2D1_COLOR_F {
                                        a: (palette.accent.a * motion.glow_alpha * 0.48)
                                            .clamp(0.0, 1.0),
                                        ..palette.accent
                                    };
                                    let accent_brush =
                                        d2d.CreateSolidColorBrush(&accent_shadow, None)?;
                                    for (dx, dy) in [(-1.0_f32, 0.0), (1.0, 0.0), (0.0, 1.0)] {
                                        ID2D1RenderTarget::DrawTextLayout(
                                            d2d,
                                            D2D_POINT_2F {
                                                x: origin_x + dx,
                                                y: main_rect.top + dy,
                                            },
                                            &layout,
                                            &accent_brush,
                                            D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                        );
                                    }
                                }

                                // 延音期间按真实时长裁剪亮色层，停顿时保持已完成的词。
                                let sweep = motion.active && input.render_mode == "yrc";
                                let brush = if motion.completed || (motion.active && !sweep) {
                                    &lit_brush
                                } else {
                                    &dim_brush
                                };
                                ID2D1RenderTarget::DrawTextLayout(
                                    d2d,
                                    D2D_POINT_2F {
                                        x: origin_x,
                                        y: main_rect.top,
                                    },
                                    &layout,
                                    brush,
                                    D2D1_DRAW_TEXT_OPTIONS_CLIP
                                        | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                                );
                                if sweep {
                                    let fraction = ((pos_ms - word.start_ms as f32)
                                        / word.duration_ms().max(1) as f32)
                                        .clamp(0.0, 1.0);
                                    let edge = if cur.spans.is_empty() {
                                        word_rect.left + (word_rect.right - word_rect.left) * fraction
                                    } else {
                                        (origin_x + metrics.left + edge * metrics.width)
                                            .clamp(word_rect.left, word_rect.right)
                                    };
                                    if edge > clip_rect.left {
                                        canvas.with_clip(
                                            D2D_RECT_F {
                                                right: edge,
                                                ..clip_rect
                                            },
                                            || {
                                                ID2D1RenderTarget::DrawTextLayout(
                                                    d2d,
                                                    D2D_POINT_2F {
                                                        x: origin_x,
                                                        y: main_rect.top,
                                                    },
                                                    &layout,
                                                    &lit_brush,
                                                    D2D1_DRAW_TEXT_OPTIONS_CLIP
                                                        | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                                                );
                                                Ok(())
                                            },
                                        )?;
                                    }
                                }
                                Ok(())
                            })
                        },
                    )
                })?;
            }
        }

        if let Some(trans) = trans_text {
            let trans_rect = D2D_RECT_F {
                left: pad_x,
                top: pad_y + main_h * 0.94,
                right: pad_x + inner_w,
                bottom: pad_y + inner_h,
            };
            canvas.draw_swept_text(
                trans,
                trans_rect,
                (input.font_size * 0.60).clamp(11.0, 22.0),
                DWRITE_FONT_WEIGHT_NORMAL,
                align,
                None,
                palette.sub,
                palette.sub,
                palette.shadow,
            )?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::lyrics::TimedSpan;

    fn sample_line(text: &str, spans: Vec<TimedSpan>) -> LyricsLine {
        LyricsLine {
            t: 1.0,
            text: text.into(),
            spans,
            translation: None,
            bg_vocal: None,
            bg_spans: Vec::new(),
            is_duet: false,
            is_interlude: false,
        }
    }

    #[test]
    fn utf8_to_utf16_offset_handles_cjk_and_emoji() {
        let s = "星🎵光";
        assert_eq!(utf8_byte_to_utf16_offset(s, 0), 0);
        assert_eq!(utf8_byte_to_utf16_offset(s, 3), 1); // '星' = 3 bytes, 1 utf16
        assert_eq!(utf8_byte_to_utf16_offset(s, 7), 3); // '🎵' = 4 bytes, 2 utf16
        assert_eq!(utf8_byte_to_utf16_offset(s, s.len()), 4);
    }

    #[test]
    fn word_timings_from_spans_and_fallback_weights() {
        let with_spans = sample_line(
            "微光",
            vec![
                TimedSpan {
                    from: 0,
                    to: 3,
                    start_ms: 1000,
                    end_ms: 1300,
                },
                TimedSpan {
                    from: 3,
                    to: 6,
                    start_ms: 1300,
                    end_ms: 2100,
                },
            ],
        );
        let timed = resolve_word_timings(&with_spans, 1000, 2100);
        assert_eq!(timed.len(), 2);
        assert_eq!(timed[0].utf16_start, 0);
        assert_eq!(timed[0].utf16_len, 1);
        assert!(!timed[0].is_sustained());
        assert_eq!(timed[1].utf16_start, 1);
        assert_eq!(timed[1].utf16_len, 1);
        assert!(timed[1].is_sustained());

        let fallback = sample_line("hello world", vec![]);
        let fb = resolve_word_timings(&fallback, 2000, 4000);
        assert_eq!(fb.len(), 3);
        assert_eq!(fb.first().unwrap().start_ms, 2000);
        assert_eq!(fb.last().unwrap().end_ms, 4000);
    }

    #[test]
    fn grouped_word_retains_internal_timing() {
        let line = sample_line("Hello", vec![
            TimedSpan { from: 0, to: 2, start_ms: 0, end_ms: 100 },
            TimedSpan { from: 2, to: 5, start_ms: 300, end_ms: 1000 },
        ]);
        let mut timings = resolve_word_timings(&line, 0, 1000);
        group_syllables(&line.text, &mut timings);
        assert_eq!(timings.len(), 1);
        assert_eq!(timings[0].utf16_len, 5);
        assert_eq!(crate::tokenize::compute_sweep_progress(&line, "yrc", 0.2, 0.0), Some(0.4));
    }

    #[test]
    fn ease_jelly_overshoots_and_settles() {
        assert_eq!(ease_jelly(0.0), 0.0);
        assert_eq!(ease_jelly(1.0), 1.0);
        let peak = (1..100)
            .map(|i| ease_jelly(i as f32 / 100.0))
            .fold(0.0_f32, f32::max);
        assert!(peak > 1.05, "ease_jelly should overshoot 1.0, got {peak}");
    }

    #[test]
    fn sustained_word_threshold_floats_and_glows() {
        let short = WordTiming {
            byte_from: 0,
            byte_to: 3,
            utf16_start: 0,
            utf16_len: 1,
            start_ms: 1000,
            end_ms: 1350, // 350ms < 600ms
        };
        let long = WordTiming {
            byte_from: 3,
            byte_to: 6,
            utf16_start: 1,
            utf16_len: 1,
            start_ms: 1350,
            end_ms: 2200, // 850ms >= 600ms
        };

        let m_short = compute_word_motion(&short, 1175.0, 0.5);
        assert!(m_short.active);
        assert_eq!(m_short.glow_alpha, 0.0);
        assert!(m_short.dy < 0.0);

        let m_long = compute_word_motion(&long, 1775.0, 0.8);
        assert!(m_long.active);
        assert!(m_long.glow_alpha > 0.5, "sustained word must emit soft glow");
        assert!(
            m_long.dy < m_short.dy,
            "sustained word should float higher than short word"
        );
    }

    #[test]
    fn paused_settled_word_is_not_animating() {
        let mut renderer = KineticRenderer::default();
        let key = ("Song".into(), "Artist".into(), 10);
        let (t, running) = renderer.advance_animation(key.clone(), 0, Some(0), 0.016, false);
        assert_eq!(t, 1.0);
        assert!(!running);

        let (t2, running2) = renderer.advance_animation(key, 0, Some(0), 0.016, false);
        assert_eq!(t2, 1.0);
        assert!(!running2);
    }
}
