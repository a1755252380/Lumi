pub mod cinema;
pub mod dual;
pub mod editorial;
pub mod fluid;
pub mod focus;
pub mod kinetic;
pub mod vinyl_ribbon;

use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F},
        DirectWrite::DWRITE_TEXT_ALIGNMENT,
    },
    core::Result,
};

use crate::{LyricsFrameInput, LyricsFrameOutput};

/// 预留样式扩展点（`AGENTS.md §1.1 第 3 条`）：
/// 后续新增歌词样式（Phase 2B 进阶 4 式等）仅需实现此 Trait 并注册。
pub trait LyricStyleRenderer {
    fn id(&self) -> &'static str;
    fn draw(
        &mut self,
        canvas: &Canvas<'_>,
        input: &LyricsFrameInput<'_>,
        out: &mut LyricsFrameOutput,
    ) -> Result<()>;
}

#[derive(Clone, Copy, Debug)]
pub struct LyricPalette {
    pub lit: D2D1_COLOR_F,
    pub dim: D2D1_COLOR_F,
    pub sub: D2D1_COLOR_F,
    pub muted: D2D1_COLOR_F,
    pub accent: D2D1_COLOR_F,
    pub shadow: Option<D2D1_COLOR_F>,
}

impl LyricPalette {
    /// 根据渲染帧上下文解析完整调色板（支持用户自定义已唱/未唱双态颜色）。
    pub fn resolve_for(input: &LyricsFrameInput<'_>) -> Self {
        let mut palette = Self::resolve(input.light_mode, input.opacity, input.accent_rgb);
        let a = input.opacity.clamp(0.0, 1.0);
        if let Some([r, g, b]) = input.lit_color_rgb {
            palette.lit = D2D1_COLOR_F {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a,
            };
        }
        if let Some([r, g, b]) = input.dim_color_rgb {
            let base = D2D1_COLOR_F {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a: a * 0.72,
            };
            palette.dim = base;
            palette.muted = D2D1_COLOR_F {
                a: a * 0.62,
                ..base
            };
            palette.sub = D2D1_COLOR_F {
                a: a * 0.80,
                ..base
            };
        }
        palette
    }

    pub fn resolve(light_mode: bool, opacity: f32, accent_rgb: Option<[u8; 3]>) -> Self {
        let a = opacity.clamp(0.0, 1.0);
        let accent = match accent_rgb {
            Some([r, g, b]) => D2D1_COLOR_F {
                r: r as f32 / 255.0,
                g: g as f32 / 255.0,
                b: b as f32 / 255.0,
                a,
            },
            None if light_mode => D2D1_COLOR_F {
                r: 0.01,
                g: 0.52,
                b: 0.78,
                a,
            },
            None => D2D1_COLOR_F {
                r: 0.49,
                g: 0.83,
                b: 0.99,
                a,
            },
        };
        if light_mode {
            Self {
                lit: D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.09,
                    b: 0.16,
                    a,
                },
                dim: D2D1_COLOR_F {
                    r: 0.06,
                    g: 0.09,
                    b: 0.16,
                    a: a * 0.42,
                },
                sub: D2D1_COLOR_F {
                    r: 0.10,
                    g: 0.15,
                    b: 0.24,
                    a: a * 0.76,
                },
                muted: D2D1_COLOR_F {
                    r: 0.10,
                    g: 0.15,
                    b: 0.24,
                    a: a * 0.48,
                },
                accent,
                shadow: Some(D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.78 * a,
                }),
            }
        } else {
            Self {
                lit: D2D1_COLOR_F {
                    r: 0.98,
                    g: 0.99,
                    b: 1.0,
                    a,
                },
                dim: D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.95,
                    b: 0.99,
                    a: a * 0.44,
                },
                sub: D2D1_COLOR_F {
                    r: 0.92,
                    g: 0.95,
                    b: 0.99,
                    a: a * 0.76,
                },
                muted: D2D1_COLOR_F {
                    r: 0.88,
                    g: 0.92,
                    b: 0.98,
                    a: a * 0.45,
                },
                accent,
                shadow: Some(D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.68 * a,
                }),
            }
        }
    }
}

pub fn parse_alignment(align: &str) -> DWRITE_TEXT_ALIGNMENT {
    use windows::Win32::Graphics::DirectWrite::{
        DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
    };
    match align {
        "center" => DWRITE_TEXT_ALIGNMENT_CENTER,
        "right" => DWRITE_TEXT_ALIGNMENT_TRAILING,
        _ => DWRITE_TEXT_ALIGNMENT_LEADING,
    }
}

/// 在给定矩形中居中绘制间奏三点呼吸指示器。
pub fn draw_interlude_dots(
    canvas: &Canvas<'_>,
    rect: D2D_RECT_F,
    progress: f32,
    is_active: bool,
    elapsed_secs: f32,
    palette: &LyricPalette,
) -> Result<()> {
    use windows::Win32::Graphics::Direct2D::Common::D2D_POINT_2F;
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let gap = 16.0_f32;
    let base_r = 4.2_f32;
    let pulse = elapsed_secs * 4.0;
    for i in 0..3 {
        let seg_start = i as f32 / 3.0;
        let seg_end = (i + 1) as f32 / 3.0;
        let (scale, mut col) = if !is_active || progress >= seg_end {
            (0.75, palette.muted)
        } else if progress >= seg_start {
            let breath = 0.90 + (pulse + i as f32).sin() * 0.14;
            (1.12 * breath, palette.accent)
        } else {
            let mut c = palette.lit;
            c.a *= 0.68;
            (0.95, c)
        };
        if !is_active {
            col.a *= 0.5;
        }
        canvas.fill_circle(
            D2D_POINT_2F {
                x: cx + (i as f32 - 1.0) * gap,
                y: cy,
            },
            base_r * scale,
            col,
        )?;
    }
    Ok(())
}

/// 电影字幕和竖排歌词使用独立排版，按最终布局中的字形簇定位渐变边缘。
fn glyph_progress(
    layout: &windows::Win32::Graphics::DirectWrite::IDWriteTextLayout,
    units: usize,
    progress: f32,
    start: f32,
    extent: f32,
    vertical: bool,
) -> f32 {
    if !(0.0..1.0).contains(&progress) || progress == 0.0 {
        return progress;
    }
    let offset = units as f32 * progress;
    let mut hit = windows::Win32::Graphics::DirectWrite::DWRITE_HIT_TEST_METRICS::default();
    let (mut x, mut y) = (0.0, 0.0);
    // SAFETY: 布局和输出缓冲区在查询期间有效。
    if unsafe { layout.HitTestTextPosition(offset as u32, false, &mut x, &mut y, &mut hit) }
        .is_err()
    {
        return progress;
    }
    let fraction = (offset - hit.textPosition as f32) / hit.length.max(1) as f32;
    let edge = if vertical {
        hit.top + hit.height * fraction
    } else {
        hit.left + hit.width * fraction
    };
    ((edge - start) / extent).clamp(0.0, 1.0)
}
