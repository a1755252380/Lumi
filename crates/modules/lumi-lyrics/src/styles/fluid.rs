use std::{
    collections::HashMap,
    hash::{Hash, Hasher},
};

use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D1_COLOR_F},
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_DRAW_TEXT_OPTIONS_CLIP,
            D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT, ID2D1Bitmap, ID2D1RenderTarget,
        },
        DirectWrite::{
            DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
            DWRITE_FONT_WEIGHT_BOLD, DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT,
            DWRITE_TEXT_ALIGNMENT_LEADING, DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING,
            DWRITE_TRIMMING_GRANULARITY_CHARACTER, DWRITE_WORD_WRAPPING_NO_WRAP,
        },
    },
    core::{Result, w},
};

use crate::{
    LyricLineHit, LyricsFrameInput, LyricsFrameOutput,
    spring::StaggeredSpring,
    styles::{LyricPalette, LyricStyleRenderer, draw_interlude_dots, parse_alignment},
    tokenize::compute_sweep_progress,
};

/// 离屏高斯模糊缓存上限（防止极长歌词列表无限增长显存）。
const MAX_BLUR_CACHE_ENTRIES: usize = 64;
// 高 DPI 下同一行的像素数会成倍增长，按实际 BGRA 像素再限制每个引擎的驻留量。
const MAX_BLUR_BYTES: u64 = 24 * 1024 * 1024;

/// 单行离屏高斯模糊缓存键：
/// `(device_generation, line_index, text_hash, font_size_bits, width_bits, light_mode, align, blur_bucket)`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct BlurCacheKey {
    device_generation: u64,
    line_index: usize,
    text_hash: u64,
    font_size_bits: u32,
    width_bits: u32,
    light_mode: bool,
    align: u8,
    blur_bucket: u32,
}

struct CachedBlurRow {
    bitmap: ID2D1Bitmap,
    pad: f32,
    bytes: u64,
    last_used: u64,
}

fn align_tag(align: DWRITE_TEXT_ALIGNMENT) -> u8 {
    match align {
        DWRITE_TEXT_ALIGNMENT_LEADING => 0,
        DWRITE_TEXT_ALIGNMENT_TRAILING => 2,
        _ => 1,
    }
}

fn hash_row_content(text: &str, extra: Option<&str>, opacity_bits: u32) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    extra.hash(&mut hasher);
    opacity_bits.hash(&mut hasher);
    hasher.finish()
}

/// 根据距当前行的距离计算高斯模糊标准差：
/// - 激活行或悬停去暗化状态返回 `0.0`（清晰显示）；
/// - 远离激活行的非激活行按距离递进增加模糊。
pub fn blur_std_dev(dist: f32, hover_active: bool) -> f32 {
    if hover_active || !dist.is_finite() || dist < 0.5 {
        return 0.0;
    }
    ((dist - 1.0).max(0.0) * 0.95 + 1.05).clamp(0.0, 4.8)
}

fn blur_bucket(std_dev: f32) -> u32 {
    (std_dev.max(0.0) * 4.0).round() as u32
}

fn blur_padding(std_dev: f32) -> f32 {
    (std_dev * 2.5).ceil().max(8.0)
}

#[allow(clippy::too_many_arguments)]
fn render_row_offscreen(
    canvas: &Canvas<'_>,
    main_text: &str,
    extra_text: Option<&str>,
    row_w: f32,
    row_h: f32,
    total_h: f32,
    font_size: f32,
    extra_font_size: f32,
    weight: DWRITE_FONT_WEIGHT,
    align: DWRITE_TEXT_ALIGNMENT,
    lit: D2D1_COLOR_F,
    sub: D2D1_COLOR_F,
    shadow: Option<D2D1_COLOR_F>,
    pad: f32,
) -> Result<ID2D1Bitmap> {
    let d2d = canvas.d2d_context();
    let dwrite = canvas.dwrite_factory();
    let target_size = D2D_SIZE_F {
        width: (row_w + pad * 2.0).ceil().max(1.0),
        height: (total_h + pad * 2.0).ceil().max(1.0),
    };

    unsafe {
        let rt = d2d.CreateCompatibleRenderTarget(
            Some(&target_size),
            None,
            None,
            D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
        )?;
        let transparent = D2D1_COLOR_F {
            r: 0.0,
            g: 0.0,
            b: 0.0,
            a: 0.0,
        };
        rt.BeginDraw();
        rt.Clear(Some(&transparent));

        let draw_res = (|| -> Result<()> {
            let format = dwrite.CreateTextFormat(
                w!("Segoe UI"),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                w!("zh-CN"),
            )?;
            format.SetTextAlignment(align)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let ellipsis = dwrite.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;

            let utf16: Vec<u16> = main_text.encode_utf16().collect();
            let layout = dwrite.CreateTextLayout(&utf16, &format, row_w, row_h)?;
            if let Some(sh) = shadow {
                let sh_col = D2D1_COLOR_F {
                    a: (sh.a * 0.68 * lit.a).clamp(0.0, 1.0),
                    ..sh
                };
                if sh_col.a > 0.004 {
                    let sh_brush = rt.CreateSolidColorBrush(&sh_col, None)?;
                    ID2D1RenderTarget::DrawTextLayout(
                        &rt,
                        D2D_POINT_2F {
                            x: pad,
                            y: pad + 1.4,
                        },
                        &layout,
                        &sh_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    );
                }
            }
            let lit_brush = rt.CreateSolidColorBrush(&lit, None)?;
            ID2D1RenderTarget::DrawTextLayout(
                &rt,
                D2D_POINT_2F { x: pad, y: pad },
                &layout,
                &lit_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );

            if let Some(extra) = extra_text {
                let extra_h = (total_h - row_h * 0.92).max(12.0);
                let extra_fmt = dwrite.CreateTextFormat(
                    w!("Segoe UI"),
                    None,
                    DWRITE_FONT_WEIGHT_NORMAL,
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    extra_font_size,
                    w!("zh-CN"),
                )?;
                extra_fmt.SetTextAlignment(align)?;
                extra_fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                extra_fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let extra_ellipsis = dwrite.CreateEllipsisTrimmingSign(&extra_fmt)?;
                extra_fmt.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &extra_ellipsis,
                )?;
                let extra_u16: Vec<u16> = extra.encode_utf16().collect();
                let extra_layout =
                    dwrite.CreateTextLayout(&extra_u16, &extra_fmt, row_w, extra_h)?;
                let sub_brush = rt.CreateSolidColorBrush(&sub, None)?;
                ID2D1RenderTarget::DrawTextLayout(
                    &rt,
                    D2D_POINT_2F {
                        x: pad,
                        y: pad + row_h * 0.92,
                    },
                    &extra_layout,
                    &sub_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
            }
            Ok(())
        })();

        let end_res = rt.EndDraw(None, None);
        draw_res?;
        end_res?;
        rt.GetBitmap()
    }
}

/// 流体滚动（AMLL）：错峰弹簧物理、离屏高斯模糊行缓存、上下渐隐遮罩、
/// 悬停抬亮去暗化与去模糊、对唱右对齐、和声小字、间奏三点呼吸及点击行跳转热区。
#[derive(Default)]
pub struct FluidRenderer {
    springs: HashMap<usize, StaggeredSpring>,
    last_track_key: Option<(String, String, usize)>,
    last_active: Option<usize>,
    blur_cache: HashMap<BlurCacheKey, CachedBlurRow>,
    blur_clock: u64,
    last_device_gen: Option<u64>,
    last_width_bits: Option<u32>,
    last_font_size_bits: Option<u32>,
    last_light_mode: Option<bool>,
    last_lit_color: Option<[u8; 3]>,
    last_dim_color: Option<[u8; 3]>,
}

impl FluidRenderer {
    fn cache_row(&mut self, key: BlurCacheKey, bitmap: ID2D1Bitmap, pad: f32) {
        // SAFETY: 位图在当前渲染线程创建，查询的是包含模糊边距的物理尺寸。
        let size = unsafe { bitmap.GetPixelSize() };
        let bytes = u64::from(size.width) * u64::from(size.height) * 4;
        if bytes > MAX_BLUR_BYTES {
            return;
        }
        let mut used: u64 = self.blur_cache.values().map(|row| row.bytes).sum();
        while self.blur_cache.len() >= MAX_BLUR_CACHE_ENTRIES || used + bytes > MAX_BLUR_BYTES {
            let Some((&oldest, row)) = self.blur_cache.iter().min_by_key(|(_, row)| row.last_used)
            else {
                break;
            };
            used -= row.bytes;
            self.blur_cache.remove(&oldest);
        }
        self.blur_cache.insert(key, CachedBlurRow {
            bitmap,
            pad,
            bytes,
            last_used: self.blur_clock,
        });
    }

    fn sync_color_invalidation(&mut self, lit: Option<[u8; 3]>, dim: Option<[u8; 3]>) {
        if self.last_lit_color != lit || self.last_dim_color != dim {
            self.blur_cache.clear();
            self.last_lit_color = lit;
            self.last_dim_color = dim;
        }
    }

    fn sync_cache_invalidation(
        &mut self,
        device_gen: u64,
        width_bits: u32,
        font_size_bits: u32,
        light_mode: bool,
        track_changed: bool,
    ) {
        let env_changed = track_changed
            || self.last_device_gen != Some(device_gen)
            || self.last_width_bits != Some(width_bits)
            || self.last_font_size_bits != Some(font_size_bits)
            || self.last_light_mode != Some(light_mode);
        if env_changed {
            self.blur_cache.clear();
            self.last_device_gen = Some(device_gen);
            self.last_width_bits = Some(width_bits);
            self.last_font_size_bits = Some(font_size_bits);
            self.last_light_mode = Some(light_mode);
        }
    }
}

impl LyricStyleRenderer for FluidRenderer {
    fn id(&self) -> &'static str {
        "fluid"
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
        if lyrics.lines.is_empty() {
            return Ok(());
        }
        let active = lyrics.active_index_at(input.pos_secs).unwrap_or(0);
        let track_key = (
            lyrics.title.clone(),
            lyrics.artist.clone(),
            lyrics.lines.len(),
        );
        let row_h = (input.font_size * 1.45).clamp(24.0, 56.0);
        let gap = (input.font_size * 0.60).clamp(6.0, 18.0);
        let compact = input.height < row_h * 4.0;
        let height = |i: usize| {
            let line = &lyrics.lines[i];
            if input.show_translation && (!compact || i == active)
                && (line.translation.is_some() || line.bg_vocal.is_some())
            {
                row_h + (input.font_size * 0.82).clamp(16.0, 30.0)
            } else {
                row_h
            }
        };
        // 矮卡片优先保住当前行的译文，避免主行落入上下渐隐区域。
        let focus_y = if input.height < height(active) * 1.85 {
            input.height * 0.5
        } else {
            input.height * 0.42
        };

        let track_changed = self.last_track_key.as_ref() != Some(&track_key);
        let device_gen = canvas.device_generation();
        let width_bits = input.width.to_bits();
        let font_size_bits = input.font_size.to_bits();
        self.sync_cache_invalidation(
            device_gen,
            width_bits,
            font_size_bits,
            input.light_mode,
            track_changed,
        );
        self.sync_color_invalidation(input.lit_color_rgb, input.dim_color_rgb);

        // 只维护视口和缓冲行。大跨度跳转直接落位，避免整首歌词飞过屏幕。
        let radius = (input.height / (row_h + gap)).ceil() as usize + 4;
        let start = active.saturating_sub(radius);
        let end = (active + radius + 1).min(lyrics.lines.len());
        let snap = track_changed || self.last_active.is_none_or(|old| old.abs_diff(active) > 1);
        let changed = self.last_active != Some(active);
        if snap {
            self.springs.clear();
        }
        self.springs.retain(|&i, _| (start..end).contains(&i));
        self.last_track_key = Some(track_key);
        self.last_active = Some(active);
        let mut top =
            focus_y - height(active) * 0.5 - (start..active).map(|i| height(i) + gap).sum::<f32>();
        for i in start..end {
            let h = height(i);
            let target = top + h * 0.5;
            let spring = self
                .springs
                .entry(i)
                .or_insert_with(|| StaggeredSpring::new(target));
            spring.set_target(target, if changed { i.abs_diff(active) } else { 0 });
            out.animating |= spring.step(input.dt_secs);
            top += h + gap;
        }

        let palette = LyricPalette::resolve_for(input);
        let default_align = parse_alignment(input.align);
        let pad_x = 18.0_f32;
        let opacity_bits = input.opacity.to_bits();
        let hover_active = input.hover_point.is_some();
        let bounds = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: input.width,
            bottom: input.height,
        };

        canvas.with_vertical_fade_mask(bounds, 0.18, 0.22, || {
            for i in start..end {
                let line = &lyrics.lines[i];
                let cy = self.springs[&i].value;
                let total_h = height(i);
                let has_extra = total_h > row_h;
                let top = cy - total_h * 0.5;
                let bottom = cy + total_h * 0.5;
                if compact && (bottom <= input.height * 0.10 || top >= input.height * 0.94) {
                    continue;
                }
                if bottom < -16.0 || top > input.height + 16.0 {
                    continue;
                }

                let rect = D2D_RECT_F {
                    left: pad_x,
                    top,
                    right: (input.width - pad_x).max(pad_x + 1.0),
                    bottom,
                };
                if lyrics.is_synced()
                    && !line.is_interlude
                    && !line.text.trim().is_empty()
                    && bottom > 0.0
                    && top < input.height
                {
                    out.hits.push(LyricLineHit {
                        rect: D2D_RECT_F {
                            top: top.max(0.0),
                            bottom: bottom.min(input.height),
                            ..rect
                        },
                        target_secs: line.t.max(0.0) as f64,
                    });
                }

                let is_active = i == active;
                let is_hovered = input.hover_point.is_some_and(|[hx, hy]| {
                    hx >= rect.left && hx <= rect.right && hy >= rect.top && hy <= rect.bottom
                });
                let dist = i.abs_diff(active) as f32;
                let align = if line.is_duet {
                    DWRITE_TEXT_ALIGNMENT_TRAILING
                } else {
                    default_align
                };

                let main_rect = D2D_RECT_F {
                    bottom: if has_extra { top + row_h } else { bottom },
                    ..rect
                };

                if line.is_interlude {
                    let progress = if is_active {
                        lyrics.line_progress_at(i, input.pos_secs, input.duration_secs)
                    } else if i < active {
                        1.0
                    } else {
                        0.0
                    };
                    draw_interlude_dots(
                        canvas,
                        main_rect,
                        progress,
                        is_active,
                        input.elapsed_secs,
                        &palette,
                    )?;
                    if is_active && input.is_playing {
                        out.animating = true;
                    }
                    continue;
                }

                let alpha_factor = if is_active {
                    1.0
                } else if hover_active {
                    if is_hovered {
                        0.92
                    } else {
                        (0.68 - dist * 0.08).clamp(0.32, 0.68)
                    }
                } else {
                    (0.54 - dist * 0.12).clamp(0.18, 0.54)
                };
                let font_size = if is_active {
                    input.font_size.clamp(16.0, 38.0)
                } else {
                    (input.font_size * 0.88).clamp(14.0, 32.0)
                };
                let extra_font_size = (input.font_size * 0.58).clamp(11.0, 20.0);
                let weight = if is_active {
                    DWRITE_FONT_WEIGHT_BOLD
                } else if is_hovered {
                    DWRITE_FONT_WEIGHT_SEMI_BOLD
                } else {
                    DWRITE_FONT_WEIGHT_NORMAL
                };
                let extra_text = if has_extra {
                    Some(match (&line.translation, &line.bg_vocal) {
                        (Some(t), Some(bg)) => format!("{t}  ({bg})"),
                        (Some(t), None) => t.clone(),
                        (None, Some(bg)) => format!("({bg})"),
                        (None, None) => String::new(),
                    })
                } else {
                    None
                };

                let mut lit = palette.lit;
                lit.a *= alpha_factor;
                let mut dim = palette.dim;
                dim.a *= alpha_factor;
                let mut sub_col = palette.sub;
                sub_col.a *= alpha_factor.max(0.45);

                // 非激活且非悬停态使用离屏高斯模糊行缓存绘制；失败时安全回退到直绘清晰文字。
                let std_dev = if is_active {
                    0.0
                } else {
                    blur_std_dev(dist, hover_active) * if compact { 0.55 } else { 1.0 }
                };
                if std_dev > 0.1 {
                    let bucket = blur_bucket(std_dev);
                    let effective_blur = bucket as f32 * 0.25;
                    let key = BlurCacheKey {
                        device_generation: device_gen,
                        line_index: i,
                        text_hash: hash_row_content(&line.text, extra_text.as_deref(), opacity_bits),
                        font_size_bits,
                        width_bits,
                        light_mode: input.light_mode,
                        align: align_tag(align),
                        blur_bucket: bucket,
                    };
                    self.blur_clock = self.blur_clock.wrapping_add(1);
                    let cached_ok = if let Some(entry) = self.blur_cache.get_mut(&key) {
                        entry.last_used = self.blur_clock;
                        let origin = D2D_POINT_2F {
                            x: rect.left - entry.pad,
                            y: rect.top - entry.pad,
                        };
                        canvas.blur_bitmap(&entry.bitmap, origin, effective_blur).is_ok()
                    } else {
                        let pad = blur_padding(effective_blur);
                        let row_w = (rect.right - rect.left).max(1.0);
                        match render_row_offscreen(
                            canvas,
                            &line.text,
                            extra_text.as_deref(),
                            row_w,
                            row_h,
                            total_h,
                            font_size,
                            extra_font_size,
                            weight,
                            align,
                            lit,
                            sub_col,
                            palette.shadow,
                            pad,
                        ) {
                            Ok(bitmap) => {
                                let origin = D2D_POINT_2F {
                                    x: rect.left - pad,
                                    y: rect.top - pad,
                                };
                                let drew = canvas.blur_bitmap(&bitmap, origin, effective_blur);
                                self.cache_row(key, bitmap, pad);
                                drew.is_ok()
                            }
                            Err(_) => false,
                        }
                    };
                    if cached_ok {
                        continue;
                    }
                }

                let sweep = if is_active {
                    let lp = lyrics.line_progress_at(i, input.pos_secs, input.duration_secs);
                    compute_sweep_progress(line, input.render_mode, input.pos_secs, lp)
                } else {
                    None
                };
                canvas.draw_swept_text(
                    &line.text,
                    main_rect,
                    font_size,
                    weight,
                    align,
                    sweep.or_else(|| {
                        is_active.then(|| {
                            lyrics.line_progress_at(i, input.pos_secs, input.duration_secs)
                        })
                    }),
                    lit,
                    if sweep.is_some() { dim } else { lit },
                    palette.shadow,
                )?;

                if is_hovered && lyrics.is_synced() {
                    let secs = line.t.max(0.0) as u32;
                    let time = format!("{}:{:02}", secs / 60, secs % 60);
                    let badge = D2D_RECT_F {
                        left: (rect.right - 45.0).max(rect.left),
                        right: rect.right,
                        top: bottom,
                        bottom: bottom + gap,
                    };
                    if gap >= 12.0 && badge.bottom <= input.height {
                        canvas.label(&time, badge, 10.0, palette.sub)?;
                    }
                }
                if let Some(extra) = extra_text.as_deref() {
                    let extra_rect = D2D_RECT_F {
                        top: top + row_h * 0.92,
                        bottom,
                        ..rect
                    };
                    let bg_progress = if is_active && input.render_mode == "yrc"
                        && let Some(bg) = &line.bg_vocal
                    {
                        crate::tokenize::voice_progress(bg, &line.bg_spans, input.pos_secs).map(|p| {
                            let units = extra.encode_utf16().count() as f32;
                            let bg_units = bg.encode_utf16().count() as f32;
                            (units - 1.0 - bg_units * (1.0 - p)) / units
                        })
                    } else {
                        None
                    };
                    canvas.draw_swept_text(
                        extra,
                        extra_rect,
                        extra_font_size,
                        DWRITE_FONT_WEIGHT_NORMAL,
                        align,
                        bg_progress,
                        sub_col,
                        if bg_progress.is_some() { dim } else { sub_col },
                        palette.shadow,
                    )?;
                }
            }
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_cache_respects_pixel_budget_and_keeps_recent_rows() -> Result<()> {
        use windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U;
        use windows::core::Interface;
        let surface = lumi_render::offscreen::OffscreenSurface::new(1, 1)?;
        surface.draw_rgba(96, &mut [0; 4], |canvas| {
            let mut renderer = FluidRenderer::default();
            let key = |line_index| BlurCacheKey {
                device_generation: canvas.device_generation(),
                line_index,
                text_hash: 0,
                font_size_bits: 0,
                width_bits: 0,
                light_mode: false,
                align: 0,
                blur_bucket: 1,
            };
            // 用同一张位图模拟不同缓存键，避免测试本身占用大量显存。
            let size = D2D_SIZE_U { width: 512, height: 512 };
            let bitmap: ID2D1Bitmap = canvas.bitmap(size, &vec![0; 1024 * 1024])?.cast()?;
            let limit = (MAX_BLUR_BYTES / (1024 * 1024)) as usize;
            for i in 0..limit {
                renderer.blur_clock += 1;
                renderer.cache_row(key(i), bitmap.clone(), 1.);
            }
            renderer.blur_cache.get_mut(&key(0)).unwrap().last_used = renderer.blur_clock + 1;
            renderer.cache_row(key(limit), bitmap, 1.);
            assert_eq!(renderer.blur_cache.len(), limit);
            assert!(renderer.blur_cache.contains_key(&key(0)));
            assert!(!renderer.blur_cache.contains_key(&key(1)));
            Ok(())
        })
    }

    #[test]
    fn blur_scales_with_distance_and_clears_on_hover() {
        assert_eq!(blur_std_dev(0.0, false), 0.0);
        let b1 = blur_std_dev(1.0, false);
        let b2 = blur_std_dev(2.0, false);
        let b3 = blur_std_dev(4.0, false);
        assert!(b1 > 0.0);
        assert!(b2 > b1);
        assert!(b3 > b2);
        assert!(b3 <= 4.8);
        assert_eq!(blur_std_dev(3.0, true), 0.0);
    }

    #[test]
    fn cache_invalidation_detects_env_and_track_changes() {
        let mut r = FluidRenderer::default();
        r.sync_cache_invalidation(1, 400.0_f32.to_bits(), 20.0_f32.to_bits(), false, true);
        assert_eq!(r.last_device_gen, Some(1));
        assert_eq!(r.last_width_bits, Some(400.0_f32.to_bits()));
        assert_eq!(r.last_font_size_bits, Some(20.0_f32.to_bits()));
        assert_eq!(r.last_light_mode, Some(false));

        // 相同环境不重置记录。
        r.sync_cache_invalidation(1, 400.0_f32.to_bits(), 20.0_f32.to_bits(), false, false);
        assert_eq!(r.last_device_gen, Some(1));

        // 切换主题时更新状态并清空缓存。
        r.sync_cache_invalidation(1, 400.0_f32.to_bits(), 20.0_f32.to_bits(), true, false);
        assert_eq!(r.last_light_mode, Some(true));
        assert!(r.blur_cache.is_empty());

        // 设备代数变化时更新状态并清空缓存。
        r.sync_cache_invalidation(2, 400.0_f32.to_bits(), 20.0_f32.to_bits(), true, false);
        assert_eq!(r.last_device_gen, Some(2));
        assert!(r.blur_cache.is_empty());
    }

    #[test]
    fn staggered_spring_constants_match_amll_spec() {
        assert!((crate::spring::STIFFNESS - 138.0).abs() < f32::EPSILON);
        assert!((crate::spring::DAMPING - 18.8).abs() < f32::EPSILON);
        let mut spring = StaggeredSpring::new(100.0);
        assert!(spring.is_settled());
        assert!(!spring.step(0.016));
    }
}
