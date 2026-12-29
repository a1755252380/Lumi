//! 9 号组件子构型：`card`（流体方卡）与 `borderless`（极简无界）。
//!
//! 遵循严格依赖方向：`lumi-render` 不反向依赖 `lumi-lyrics`，由宿主在物理材质底板与
//! 头部/可选播控渲染完成后，将 `lumi-lyrics::LyricsEngine` 叠加绘制于 `content_rect` 内。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::compute_card_layout,
    primitives::{WidgetDrawCtx, draw_linear_meter, draw_smart_text},
    rgba,
};

#[path = "lyrics_editions.rs"]
mod editions;

const PROGRESS_BAR_H: f32 = 2.5;
const PROGRESS_RESERVE: f32 = 6.0;

#[derive(Clone, Copy)]
struct HeaderMetrics {
    row_h: f32,
    gap: f32,
    btn_sz: f32,
    btn_gap: f32,
    title_sz: f32,
}

fn header_metrics(size_class: WidgetSizeClass, show_controls: bool) -> HeaderMetrics {
    match size_class {
        WidgetSizeClass::Banner => HeaderMetrics {
            row_h: if show_controls { 24.0 } else { 18.0 },
            gap: 4.0,
            btn_sz: 20.0,
            btn_gap: 2.0,
            title_sz: 11.0,
        },
        WidgetSizeClass::Small => HeaderMetrics {
            row_h: if show_controls { 24.0 } else { 19.0 },
            gap: 4.0,
            btn_sz: 20.0,
            btn_gap: 2.0,
            title_sz: 11.0,
        },
        WidgetSizeClass::Medium => HeaderMetrics {
            row_h: if show_controls { 26.0 } else { 21.0 },
            gap: 6.0,
            btn_sz: 22.0,
            btn_gap: 4.0,
            title_sz: 12.0,
        },
        WidgetSizeClass::Square => HeaderMetrics {
            row_h: if show_controls { 28.0 } else { 23.0 },
            gap: 6.0,
            btn_sz: 24.0,
            btn_gap: 4.0,
            title_sz: 12.5,
        },
        WidgetSizeClass::Wide => HeaderMetrics {
            row_h: if show_controls { 28.0 } else { 23.0 },
            gap: 7.0,
            btn_sz: 24.0,
            btn_gap: 4.0,
            title_sz: 12.5,
        },
    }
}

/// 计算 `card` 与 `borderless` 构型中留给 `lumi-lyrics::LyricsEngine` 的歌词主体安全区域
/// （卡片本地 DIP 坐标），严格为头部及可选进度条预留高度，确保不与歌词重叠。
pub fn content_rect(
    size_class: WidgetSizeClass,
    style_variant: &str,
    show_controls: bool,
) -> D2D_RECT_F {
    let [w, h] = size_class.base_dimensions();
    let layout = compute_card_layout(size_class, w, h);
    let m = header_metrics(size_class, show_controls);
    let reserved = m.row_h + if show_controls { PROGRESS_RESERVE } else { 0.0 } + m.gap;
    let resolved = resolve_known_style_variant(9, style_variant);
    let mut r = layout.content;
    if let Some((_, inset)) = editions::art_bounds(size_class, resolved, r) {
        r.left += inset;
    }
    r.top = (r.top + reserved).min((r.bottom - 20.0).max(r.top));
    r
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let resolved = resolve_known_style_variant(9, ctx.style_variant);
    let borderless = resolved == "borderless";
    let show_controls = cfg.lyrics_widget_show_controls;
    let media = data.media;
    let has_media = media.is_some_and(|m| !m.title.trim().is_empty());
    let playing = has_media && media.is_some_and(|m| m.is_playing);
    let accent = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else {
        media
            .and_then(|m| m.accent_rgb)
            .unwrap_or(ctx.theme.accent.primary)
    };
    let m = header_metrics(ctx.size_class, show_controls);
    let mut content = ctx.layout.content;
    if let Some((bounds, inset)) = editions::art_bounds(ctx.size_class, resolved, content) {
        editions::draw(ctx, data, bounds, accent, playing, resolved)?;
        content.left += if inset == 0.0 { 22.0 } else { inset };
    }
    let header_bottom = content.top + m.row_h;

    // 1. 头部右侧紧凑播控按钮（仅显式开启 `lyrics_widget_show_controls` 时渲染）
    let title_right = if show_controls {
        let total_btn_w = m.btn_sz * 3.0 + m.btn_gap * 2.0;
        let start_x = (content.right - total_btn_w).max(content.left + 24.0);
        let btn_y = content.top + (m.row_h - m.btn_sz) * 0.5;
        draw_header_controls(
            ctx,
            start_x,
            btn_y,
            m.btn_sz,
            m.btn_gap,
            accent,
            playing,
            borderless,
        )?;
        (start_x - 8.0).max(content.left)
    } else {
        content.right
    };

    // 2. 头部左侧状态指示点与曲目标题
    draw_header_title(
        ctx,
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: title_right,
            bottom: header_bottom,
        },
        media,
        has_media,
        playing,
        accent,
        m.title_sz,
        borderless,
    )?;

    // 3. 头部底部分隔 / 细进度条
    if show_controls {
        let progress = data.media_progress.map_or(0.0, |p| p.fraction(playing));
        let bar_y = header_bottom + 2.0;
        let bar_r = D2D_RECT_F {
            left: content.left,
            top: bar_y,
            right: content.right,
            bottom: bar_y + PROGRESS_BAR_H,
        };
        if borderless {
            draw_borderless_progress(ctx, bar_r, progress, accent)?;
        } else {
            draw_linear_meter(ctx, bar_r, progress, accent)?;
        }
    } else if !borderless {
        // `card` 纯歌词模式：使用轻柔发丝线分隔头部与歌词主体
        let line_y = header_bottom + m.gap * 0.45;
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: content.left,
                y: line_y,
            },
            D2D_POINT_2F {
                x: content.right,
                y: line_y,
            },
            0.8,
            ctx.hairline(),
        )?;
    }

    // 4. 无播放媒体时绘制轻量「等待播放音乐」占位（位于歌词主体安全区）
    if !has_media {
        let lr = content_rect(ctx.size_class, resolved, show_controls);
        draw_empty_placeholder(ctx, lr, borderless)?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_header_title(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    has_media: bool,
    playing: bool,
    accent: [u8; 3],
    font_size: f32,
    borderless: bool,
) -> Result<()> {
    if rect.right - rect.left < 16.0 {
        return Ok(());
    }
    let mid_y = (rect.top + rect.bottom) * 0.5;
    let dot_r = 3.0;
    let dot_center = D2D_POINT_2F {
        x: rect.left + dot_r + 1.0,
        y: mid_y,
    };
    let dot_color = if playing {
        rgba(accent, 0.96)
    } else if has_media {
        ctx.ink(0.55)
    } else {
        ctx.ink(0.36)
    };
    if borderless {
        let sh = dual_shadow_rgb(ctx);
        ctx.canvas.fill_circle(
            D2D_POINT_2F {
                x: dot_center.x,
                y: dot_center.y + 1.0,
            },
            dot_r + 0.5,
            rgba(sh, 0.42),
        )?;
    }
    ctx.canvas.fill_circle(dot_center, dot_r, dot_color)?;

    let text_left = rect.left + dot_r * 2.0 + 7.0;
    if rect.right - text_left < 8.0 {
        return Ok(());
    }
    let header_text = if has_media {
        let title = media.map_or("", |m| m.title.trim());
        let artist = media.map_or("", |m| m.artist.trim());
        if !artist.is_empty() && (rect.right - text_left) >= 132.0 {
            format!("{title} · {artist}")
        } else {
            title.to_string()
        }
    } else {
        "桌面歌词".to_string()
    };

    let text_rect = D2D_RECT_F {
        left: text_left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    let color = if has_media {
        ctx.ink(if borderless { 0.94 } else { 0.90 })
    } else {
        ctx.ink(if borderless { 0.78 } else { ctx.theme.muted_alpha })
    };
    if borderless {
        draw_shadowed_text(ctx, &header_text, text_rect, font_size, has_media, 1, color)
    } else {
        draw_smart_text(ctx, &header_text, text_rect, font_size, has_media, 1, color)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_header_controls(
    ctx: &WidgetDrawCtx,
    start_x: f32,
    btn_y: f32,
    btn_sz: f32,
    btn_gap: f32,
    accent: [u8; 3],
    playing: bool,
    borderless: bool,
) -> Result<()> {
    let prev_r = D2D_RECT_F {
        left: start_x,
        top: btn_y,
        right: start_x + btn_sz,
        bottom: btn_y + btn_sz,
    };
    let play_r = D2D_RECT_F {
        left: prev_r.right + btn_gap,
        top: btn_y,
        right: prev_r.right + btn_gap + btn_sz,
        bottom: btn_y + btn_sz,
    };
    let next_r = D2D_RECT_F {
        left: play_r.right + btn_gap,
        top: btn_y,
        right: play_r.right + btn_gap + btn_sz,
        bottom: btn_y + btn_sz,
    };

    draw_compact_btn(ctx, prev_r, VectorIcon::Prev, accent, false, borderless)?;
    draw_compact_btn(
        ctx,
        play_r,
        if playing {
            VectorIcon::Pause
        } else {
            VectorIcon::Play
        },
        accent,
        true,
        borderless,
    )?;
    draw_compact_btn(ctx, next_r, VectorIcon::Next, accent, false, borderless)?;

    ctx.push_action("music.prev", prev_r);
    ctx.push_action("music.toggle", play_r);
    ctx.push_action("music.next", next_r);
    Ok(())
}

fn draw_compact_btn(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    icon: VectorIcon,
    accent: [u8; 3],
    primary: bool,
    borderless: bool,
) -> Result<()> {
    let hovered = ctx.is_hovered_rect(rect);
    let r = (rect.right - rect.left) * 0.5;
    if !borderless && primary {
        let fill_alpha = if hovered {
            if ctx.light { 0.24 } else { 0.34 }
        } else if ctx.light {
            0.16
        } else {
            0.24
        };
        let bg = unsafe {
            ctx.canvas
                .context
                .CreateSolidColorBrush(&rgba(accent, fill_alpha), None)?
        };
        unsafe {
            ctx.canvas.context.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: r,
                    radiusY: r,
                },
                &bg,
            );
        }
    } else if hovered {
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect,
                radiusX: r,
                radiusY: r,
            },
            ctx.ink(if borderless { 0.14 } else { 0.10 }),
        )?;
    }

    let pad = ((rect.right - rect.left) * 0.22).clamp(3.5, 6.0);
    let icon_r = D2D_RECT_F {
        left: rect.left + pad,
        top: rect.top + pad,
        right: rect.right - pad,
        bottom: rect.bottom - pad,
    };
    let icon_color = ctx.ink(if primary { 0.96 } else { 0.88 });
    let stroke = if primary { 1.6 } else { 1.45 };
    if borderless {
        draw_shadowed_icon(ctx, icon, icon_r, icon_color, stroke)
    } else {
        draw_vector_icon(ctx.canvas, icon, icon_r, icon_color, None, stroke)
    }
}

fn draw_borderless_progress(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    progress: f32,
    accent: [u8; 3],
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 2.0 || h <= 0.5 {
        return Ok(());
    }
    let ratio = if progress.is_finite() {
        progress.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let r = (h * 0.5).max(1.0);
    let sh = dual_shadow_rgb(ctx);
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                top: rect.top + 0.8,
                bottom: rect.bottom + 0.8,
                ..rect
            },
            radiusX: r,
            radiusY: r,
        },
        rgba(sh, 0.30),
    )?;
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: r,
            radiusY: r,
        },
        ctx.ink(0.20),
    )?;
    let fill_w = (w * ratio).max(if ratio > 0.01 { h } else { 0.0 }).min(w);
    if fill_w > 0.5 {
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    right: rect.left + fill_w,
                    ..rect
                },
                radiusX: r,
                radiusY: r,
            },
            rgba(accent, 0.94),
        )?;
    }
    Ok(())
}

fn draw_empty_placeholder(ctx: &WidgetDrawCtx, lr: D2D_RECT_F, borderless: bool) -> Result<()> {
    let lw = lr.right - lr.left;
    let lh = lr.bottom - lr.top;
    if lw <= 12.0 || lh <= 10.0 {
        return Ok(());
    }
    let mid_y = (lr.top + lr.bottom) * 0.5;
    let text_color = ctx.ink(if borderless { 0.82 } else { ctx.theme.muted_alpha });
    let font_size = match ctx.size_class {
        WidgetSizeClass::Banner | WidgetSizeClass::Small => 12.0,
        WidgetSizeClass::Wide | WidgetSizeClass::Square => 13.5,
        _ => 12.5,
    };
    let show_icon = lh >= 42.0 && lw >= 96.0;
    let text_r = if show_icon {
        let icon_sz = 18.0;
        let icon_r = D2D_RECT_F {
            left: (lr.left + lr.right - icon_sz) * 0.5,
            top: mid_y - icon_sz - 2.0,
            right: (lr.left + lr.right + icon_sz) * 0.5,
            bottom: mid_y - 2.0,
        };
        if borderless {
            draw_shadowed_icon(ctx, VectorIcon::Disc, icon_r, text_color, 1.4)?;
        } else {
            draw_vector_icon(ctx.canvas, VectorIcon::Disc, icon_r, text_color, None, 1.4)?;
        }
        D2D_RECT_F {
            left: lr.left,
            top: mid_y + 2.0,
            right: lr.right,
            bottom: (mid_y + 22.0).min(lr.bottom),
        }
    } else {
        D2D_RECT_F {
            left: lr.left,
            top: (mid_y - 10.0).max(lr.top),
            right: lr.right,
            bottom: (mid_y + 10.0).min(lr.bottom),
        }
    };

    if borderless {
        let sh = dual_shadow_rgb(ctx);
        // 显式双层居中投影（避免叠加 `with_text_shadow` 造成过重发糊）
        ctx.canvas.with_text_shadow(None, || {
            for (dy, alpha) in [(1.6_f32, 0.38_f32), (0.7_f32, 0.58_f32)] {
                ctx.canvas.with_translation(0.0, dy, || {
                    ctx.canvas.label(
                        "等待播放音乐",
                        text_r,
                        font_size,
                        rgba(sh, alpha * text_color.a),
                    )
                })?;
            }
            ctx.canvas.label("等待播放音乐", text_r, font_size, text_color)
        })
    } else {
        ctx.canvas.label("等待播放音乐", text_r, font_size, text_color)
    }
}

/// 根据当前前景色亮度选择双层投影色（亮字配深影，暗字配柔白影）。
fn dual_shadow_rgb(ctx: &WidgetDrawCtx) -> [u8; 3] {
    let [r, g, b] = ctx.theme.ink_rgb;
    let luma = 0.2126 * f32::from(r) + 0.7152 * f32::from(g) + 0.0722 * f32::from(b);
    if luma >= 128.0 {
        [0, 0, 0]
    } else {
        [255, 255, 255]
    }
}

/// 无界构型双层文字投影绘制：远层柔光影 + 近层清晰影 + 前景正文。
fn draw_shadowed_text(
    ctx: &WidgetDrawCtx,
    text: &str,
    rect: D2D_RECT_F,
    font_size: f32,
    bold: bool,
    max_lines: usize,
    color: D2D1_COLOR_F,
) -> Result<()> {
    let sh = dual_shadow_rgb(ctx);
    ctx.canvas.with_text_shadow(None, || {
        for (dy, alpha) in [(1.6_f32, 0.38_f32), (0.7_f32, 0.58_f32)] {
            ctx.canvas.with_translation(0.0, dy, || {
                draw_smart_text(
                    ctx,
                    text,
                    rect,
                    font_size,
                    bold,
                    max_lines,
                    rgba(sh, alpha * color.a),
                )
            })?;
        }
        draw_smart_text(ctx, text, rect, font_size, bold, max_lines, color)
    })
}

/// 无界构型双层图标投影绘制：远层柔光影 + 近层清晰影 + 前景图标。
fn draw_shadowed_icon(
    ctx: &WidgetDrawCtx,
    icon: VectorIcon,
    rect: D2D_RECT_F,
    color: D2D1_COLOR_F,
    stroke: f32,
) -> Result<()> {
    let sh = dual_shadow_rgb(ctx);
    for (dy, alpha) in [(1.4_f32, 0.34_f32), (0.6_f32, 0.52_f32)] {
        ctx.canvas.with_translation(0.0, dy, || {
            draw_vector_icon(
                ctx.canvas,
                icon,
                rect,
                rgba(sh, alpha * color.a),
                None,
                stroke,
            )
        })?;
    }
    draw_vector_icon(ctx.canvas, icon, rect, color, None, stroke)
}
