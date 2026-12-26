//! 1 号组件：音乐唱片（支持 `vinyl` / `frosted_album` / `lyric_focus`、实时频谱与 `music.prev` / `music.toggle` / `music.next` 桌面直操）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::split_columns_fixed_left,
    primitives::{
        WidgetDrawCtx, draw_linear_meter, draw_smart_text, draw_sub_card,
        draw_vinyl_artwork_bitmap,
    },
    rgba,
};

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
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

    if !has_media {
        return draw_empty_state(ctx);
    }

    match ctx.style_variant {
        "lyric_focus" => draw_lyric_focus(ctx, data, accent, playing),
        "frosted_album" => draw_album_or_vinyl(ctx, data, accent, playing, false),
        _ => draw_album_or_vinyl(ctx, data, accent, playing, true),
    }
}

fn draw_empty_state(ctx: &WidgetDrawCtx) -> Result<()> {
    let content = ctx.layout.content;
    let ch = (content.bottom - content.top).max(1.0);
    let icon_sz = match ctx.size_class {
        WidgetSizeClass::Small => 36.0,
        WidgetSizeClass::Banner => 34.0,
        _ => 42.0,
    };

    if ctx.size_class == WidgetSizeClass::Small {
        let icon_r = D2D_RECT_F {
            left: (content.left + content.right - icon_sz) * 0.5,
            top: content.top + (ch - icon_sz - 34.0).max(0.0) * 0.5,
            right: (content.left + content.right + icon_sz) * 0.5,
            bottom: content.top + (ch - icon_sz - 34.0).max(0.0) * 0.5 + icon_sz,
        };
        draw_sub_card(ctx, icon_r, icon_sz * 0.5)?;
        draw_vector_icon(ctx.canvas, VectorIcon::Disc, inset(icon_r, 8.0), ctx.muted(), None, 1.5)?;
        ctx.canvas.label(
            "等待音乐播放",
            D2D_RECT_F {
                left: content.left,
                top: icon_r.bottom + 8.0,
                right: content.right,
                bottom: icon_r.bottom + 26.0,
            },
            12.0,
            ctx.ink(0.84),
        )?;
        return Ok(());
    }

    let (left_col, right_col) = split_columns_fixed_left(content, icon_sz + 8.0, ctx.layout.gap);
    let icon_y = (left_col.top + left_col.bottom - icon_sz) * 0.5;
    let icon_r = D2D_RECT_F {
        left: left_col.left,
        top: icon_y,
        right: left_col.left + icon_sz,
        bottom: icon_y + icon_sz,
    };
    draw_sub_card(ctx, icon_r, icon_sz * 0.5)?;
    draw_vector_icon(ctx.canvas, VectorIcon::Disc, inset(icon_r, 9.0), ctx.muted(), None, 1.5)?;

    let mid_y = (right_col.top + right_col.bottom) * 0.5;
    draw_smart_text(
        ctx,
        "等待音乐播放",
        D2D_RECT_F {
            left: right_col.left,
            top: mid_y - 18.0,
            right: right_col.right,
            bottom: mid_y + 1.0,
        },
        13.5,
        true,
        1,
        ctx.ink(0.86),
    )?;
    draw_smart_text(
        ctx,
        "连接任意播放器自动同步",
        D2D_RECT_F {
            left: right_col.left,
            top: mid_y + 2.0,
            right: right_col.right,
            bottom: mid_y + 20.0,
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )?;
    Ok(())
}

fn draw_album_or_vinyl(
    ctx: &WidgetDrawCtx,
    data: &Data,
    accent: [u8; 3],
    playing: bool,
    as_vinyl: bool,
) -> Result<()> {
    let media = data.media;
    let title = media.map_or("", |m| m.title.as_str());
    let artist = media
        .map(|m| {
            if m.artist.is_empty() {
                if m.album.is_empty() {
                    "正在播放"
                } else {
                    m.album.as_str()
                }
            } else {
                m.artist.as_str()
            }
        })
        .unwrap_or("正在播放");
    let progress = data.media_progress.map_or(0.0, |p| p.fraction(playing));
    let content = ctx.layout.content;
    let ch = (content.bottom - content.top).max(1.0);

    if ctx.size_class == WidgetSizeClass::Small {
        // Small：左上封面/黑胶 + 右上主播放按钮 + 下方曲目与细进度条
        let art_d = (ch * 0.44).clamp(44.0, 62.0);
        let art_r = D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.left + art_d,
            bottom: content.top + art_d,
        };
        draw_artwork_visual(ctx, art_r, media, accent, data.media_spin_rad, playing, as_vinyl)?;

        let btn_sz = 30.0;
        let btn_r = D2D_RECT_F {
            left: content.right - btn_sz,
            top: content.top,
            right: content.right,
            bottom: content.top + btn_sz,
        };
        draw_control_button(
            ctx,
            btn_r,
            if playing { VectorIcon::Pause } else { VectorIcon::Play },
            "music.toggle",
            true,
        )?;

        let title_r = D2D_RECT_F {
            left: content.left,
            top: content.bottom - 44.0,
            right: content.right,
            bottom: content.bottom - 24.0,
        };
        let artist_r = D2D_RECT_F {
            left: content.left,
            top: content.bottom - 24.0,
            right: content.right,
            bottom: content.bottom - 8.0,
        };
        draw_smart_text(ctx, title, title_r, 13.0, true, 1, ctx.ink(0.96))?;
        draw_smart_text(ctx, artist, artist_r, 11.0, false, 1, ctx.muted())?;

        let meter_r = D2D_RECT_F {
            left: content.left,
            top: content.bottom - 4.0,
            right: content.right,
            bottom: content.bottom,
        };
        draw_linear_meter(ctx, meter_r, progress, accent)?;
        return Ok(());
    }

    if ctx.size_class == WidgetSizeClass::Square {
        // Square：上方居中大尺寸唱片/封面，下方曲目 + 进度条 + 三枚控制按钮
        let art_d = (ch * 0.48).clamp(96.0, 148.0);
        let art_r = D2D_RECT_F {
            left: (content.left + content.right - art_d) * 0.5,
            top: content.top + 4.0,
            right: (content.left + content.right + art_d) * 0.5,
            bottom: content.top + 4.0 + art_d,
        };
        draw_artwork_visual(ctx, art_r, media, accent, data.media_spin_rad, playing, as_vinyl)?;

        let text_top = art_r.bottom + 12.0;
        ctx.canvas.label(
            title,
            D2D_RECT_F {
                left: content.left,
                top: text_top,
                right: content.right,
                bottom: text_top + 22.0,
            },
            15.0,
            ctx.ink(0.98),
        )?;
        ctx.canvas.label_regular(
            artist,
            D2D_RECT_F {
                left: content.left,
                top: text_top + 22.0,
                right: content.right,
                bottom: text_top + 40.0,
            },
            12.0,
            ctx.muted(),
        )?;

        let meter_r = D2D_RECT_F {
            left: content.left + 8.0,
            top: content.bottom - 46.0,
            right: content.right - 8.0,
            bottom: content.bottom - 41.0,
        };
        draw_linear_meter(ctx, meter_r, progress, accent)?;

        let btn_sz = 30.0;
        let gap = 14.0;
        let row_w = btn_sz * 3.0 + gap * 2.0;
        let start_x = (content.left + content.right - row_w) * 0.5;
        let row_y = content.bottom - btn_sz;
        draw_transport_row(ctx, start_x, row_y, btn_sz, gap, playing)?;
        return Ok(());
    }

    // Banner / Medium / Wide：左侧唱片/封面，右侧曲目 + 微频谱 + 进度 + 三枚直操按钮
    let art_d = match ctx.size_class {
        WidgetSizeClass::Banner => (ch * 0.84).clamp(48.0, 68.0),
        WidgetSizeClass::Wide => (ch * 0.72).clamp(88.0, 128.0),
        _ => (ch * 0.74).clamp(70.0, 96.0),
    };
    let (left_col, right_col) = split_columns_fixed_left(content, art_d, ctx.layout.gap.max(12.0));
    let art_y = (left_col.top + left_col.bottom - art_d) * 0.5;
    let art_r = D2D_RECT_F {
        left: left_col.left,
        top: art_y,
        right: left_col.left + art_d,
        bottom: art_y + art_d,
    };
    draw_artwork_visual(ctx, art_r, media, accent, data.media_spin_rad, playing, as_vinyl)?;

    let title_sz = if ctx.size_class == WidgetSizeClass::Wide { 16.0 } else { 14.0 };
    let title_r = D2D_RECT_F {
        left: right_col.left,
        top: right_col.top + 2.0,
        right: right_col.right,
        bottom: right_col.top + title_sz + 8.0,
    };
    let artist_r = D2D_RECT_F {
        left: right_col.left,
        top: title_r.bottom,
        right: right_col.right,
        bottom: title_r.bottom + 18.0,
    };
    draw_smart_text(ctx, title, title_r, title_sz, true, 1, ctx.ink(0.98))?;
    draw_smart_text(ctx, artist, artist_r, 11.5, false, 1, ctx.muted())?;

    let btn_sz = if ctx.size_class == WidgetSizeClass::Banner { 24.0 } else { 28.0 };
    let gap = 8.0;
    let row_y = right_col.bottom - btn_sz;

    if ctx.size_class != WidgetSizeClass::Banner {
        let meter_r = D2D_RECT_F {
            left: right_col.left,
            top: row_y - 12.0,
            right: right_col.right,
            bottom: row_y - 7.5,
        };
        draw_linear_meter(ctx, meter_r, progress, accent)?;
    }

    draw_transport_row(ctx, right_col.left, row_y, btn_sz, gap, playing)?;

    // 右下角微频谱（播放中且空间充足时展示）
    let controls_right = right_col.left + btn_sz * 3.0 + gap * 2.0;
    let spec_w = right_col.right - controls_right - 12.0;
    if playing && spec_w >= 44.0 {
        let spec_r = D2D_RECT_F {
            left: right_col.right - spec_w.min(72.0),
            top: row_y + 4.0,
            right: right_col.right,
            bottom: right_col.bottom - 3.0,
        };
        draw_micro_spectrum(ctx, spec_r, &data.spectrum, accent)?;
    }

    Ok(())
}

fn draw_lyric_focus(
    ctx: &WidgetDrawCtx,
    data: &Data,
    accent: [u8; 3],
    playing: bool,
) -> Result<()> {
    let media = data.media;
    let title = media.map_or("", |m| m.title.as_str());
    let artist = media.map_or("", |m| m.artist.as_str());
    let lyric = media
        .and_then(|m| m.lyric.as_deref())
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let progress = data.media_progress.map_or(0.0, |p| p.fraction(playing));
    let content = ctx.layout.content;

    // 顶部精简曲目行（小封面 + 歌名 · 歌手）
    let head_h = 24.0;
    let mini_r = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.left + head_h,
        bottom: content.top + head_h,
    };
    draw_artwork_visual(ctx, mini_r, media, accent, data.media_spin_rad, playing, true)?;
    let meta = if artist.is_empty() {
        title.to_string()
    } else {
        format!("{title} · {artist}")
    };
    draw_smart_text(
        ctx,
        &meta,
        D2D_RECT_F {
            left: mini_r.right + 8.0,
            top: content.top + 3.0,
            right: content.right,
            bottom: content.top + head_h,
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )?;

    // 中部大字歌词（无歌词时优雅突出歌名）
    let focus_text = lyric.unwrap_or(title);
    let btn_sz = if ctx.size_class == WidgetSizeClass::Banner { 24.0 } else { 26.0 };
    let bottom_reserve = if ctx.size_class == WidgetSizeClass::Small {
        36.0
    } else {
        btn_sz + 14.0
    };
    let lyric_r = D2D_RECT_F {
        left: content.left,
        top: content.top + head_h + 6.0,
        right: content.right,
        bottom: (content.bottom - bottom_reserve).max(content.top + head_h + 24.0),
    };
    let lyric_sz = match ctx.size_class {
        WidgetSizeClass::Small => 14.0,
        WidgetSizeClass::Banner => 13.5,
        WidgetSizeClass::Wide => 18.0,
        _ => 16.0,
    };
    let max_lines = if ctx.size_class == WidgetSizeClass::Banner { 1 } else { 2 };
    draw_smart_text(ctx, focus_text, lyric_r, lyric_sz, true, max_lines, ctx.ink(0.98))?;

    // 进度条
    let meter_y = content.bottom - btn_sz - 10.0;
    if ctx.size_class != WidgetSizeClass::Banner {
        draw_linear_meter(
            ctx,
            D2D_RECT_F {
                left: content.left,
                top: meter_y,
                right: content.right,
                bottom: meter_y + 4.0,
            },
            progress,
            accent,
        )?;
    }

    // 底部控制按钮
    let row_y = content.bottom - btn_sz;
    if ctx.size_class == WidgetSizeClass::Small {
        let btn_r = D2D_RECT_F {
            left: (content.left + content.right - btn_sz) * 0.5,
            top: row_y,
            right: (content.left + content.right + btn_sz) * 0.5,
            bottom: content.bottom,
        };
        draw_control_button(
            ctx,
            btn_r,
            if playing { VectorIcon::Pause } else { VectorIcon::Play },
            "music.toggle",
            true,
        )?;
    } else {
        draw_transport_row(ctx, content.left, row_y, btn_sz, 8.0, playing)?;
    }

    Ok(())
}

fn draw_artwork_visual(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    accent: [u8; 3],
    spin_rad: f32,
    playing: bool,
    as_vinyl: bool,
) -> Result<()> {
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let radius = ((rect.right - rect.left).min(rect.bottom - rect.top)) * 0.5;

    // 封面主色柔光（单色暖纸模式禁止发光）
    if playing && !ctx.is_monochrome() && ctx.theme.allow_neon_gradient && radius >= 18.0 {
        let _ = ctx.canvas.radial_ellipse(
            D2D_POINT_2F { x: cx, y: cy },
            radius * 1.18,
            radius * 1.18,
            rgba(accent, 0.20),
            rgba(accent, 0.0),
        );
    }

    if as_vinyl {
        return draw_vinyl_artwork_bitmap(
            ctx,
            D2D_POINT_2F { x: cx, y: cy },
            radius * 0.96,
            media.and_then(|m| m.artwork.as_ref()),
            accent,
            spin_rad,
        );
    }

    // frosted_album：圆角封面
    let r = (radius * 0.34).clamp(6.0, 14.0);
    if let Some(art) = media.and_then(|m| m.artwork.as_ref())
        && let Ok(bmp) = ctx.canvas.artwork_bitmap(art) {
            ctx.canvas.rounded_bitmap(&bmp, rect, r, 1.0)?;
            ctx.canvas.stroke_round_rect(
                D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: r,
                    radiusY: r,
                },
                ctx.hairline(),
                1.0,
            )?;
            return Ok(());
        }
    draw_sub_card(ctx, rect, r)?;
    draw_vector_icon(ctx.canvas, VectorIcon::Disc, inset(rect, radius * 0.35), ctx.muted(), None, 1.5)
}

fn draw_transport_row(
    ctx: &WidgetDrawCtx,
    start_x: f32,
    row_y: f32,
    btn_sz: f32,
    gap: f32,
    playing: bool,
) -> Result<()> {
    let prev_r = D2D_RECT_F {
        left: start_x,
        top: row_y,
        right: start_x + btn_sz,
        bottom: row_y + btn_sz,
    };
    let play_r = D2D_RECT_F {
        left: prev_r.right + gap,
        top: row_y,
        right: prev_r.right + gap + btn_sz,
        bottom: row_y + btn_sz,
    };
    let next_r = D2D_RECT_F {
        left: play_r.right + gap,
        top: row_y,
        right: play_r.right + gap + btn_sz,
        bottom: row_y + btn_sz,
    };

    draw_control_button(ctx, prev_r, VectorIcon::Prev, "music.prev", false)?;
    draw_control_button(
        ctx,
        play_r,
        if playing { VectorIcon::Pause } else { VectorIcon::Play },
        "music.toggle",
        true,
    )?;
    draw_control_button(ctx, next_r, VectorIcon::Next, "music.next", false)?;
    Ok(())
}

fn draw_control_button(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    icon: VectorIcon,
    action_id: &str,
    primary_btn: bool,
) -> Result<()> {
    let hovered = ctx.is_hovered_rect(rect);
    let r = (rect.right - rect.left) * 0.5;
    if primary_btn {
        draw_sub_card(ctx, rect, r)?;
        if hovered {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: r,
                    radiusY: r,
                },
                ctx.ink(0.10),
            )?;
        }
    } else if hovered {
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect,
                radiusX: r,
                radiusY: r,
            },
            ctx.ink(0.11),
        )?;
    }

    let pad = ((rect.right - rect.left) * 0.24).clamp(5.0, 8.0);
    draw_vector_icon(ctx.canvas, icon, inset(rect, pad), ctx.ink(0.95), None, 1.5)?;
    ctx.push_action(action_id, rect);
    Ok(())
}

fn draw_micro_spectrum(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    spectrum: &[f32; 8],
    accent: [u8; 3],
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 8.0 || h <= 4.0 {
        return Ok(());
    }
    let gap = 2.5;
    let bar_w = ((w - gap * 7.0) / 8.0).max(2.0);
    let color = if ctx.is_monochrome() {
        ctx.ink(0.55)
    } else {
        rgba(accent, 0.78)
    };
    for (i, &v) in spectrum.iter().enumerate() {
        let level = if v.is_finite() { v.clamp(0.12, 1.0) } else { 0.15 };
        let bh = (h * level).max(3.0);
        let x0 = rect.left + i as f32 * (bar_w + gap);
        let bar_r = D2D_RECT_F {
            left: x0,
            top: rect.bottom - bh,
            right: (x0 + bar_w).min(rect.right),
            bottom: rect.bottom,
        };
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: bar_r,
                radiusX: bar_w * 0.5,
                radiusY: bar_w * 0.5,
            },
            color,
        )?;
    }
    Ok(())
}

fn inset(r: D2D_RECT_F, d: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left + d,
        top: r.top + d,
        right: r.right - d,
        bottom: r.bottom - d,
    }
}
