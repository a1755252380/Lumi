//! 1 号组件：音乐唱片（支持 `vinyl` / `frosted_album` / `disc` / `lyric_focus`、实时频谱与 `music.prev` / `music.toggle` / `music.next` 桌面直操）。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use super::rect;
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArtworkShape {
    Vinyl,
    FrostedRounded,
    CircularDisc,
}

fn effective_spin_rad(playing: bool, motion_allowed: bool, spin_rad: f32) -> f32 {
    if playing && motion_allowed && spin_rad.is_finite() {
        spin_rad
    } else {
        0.0
    }
}

fn format_playback_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".to_string();
    }
    let total = seconds.floor() as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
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

    let quiet = cfg.effective_ambient(1) && ctx.hover < 0.35;
    match resolve_known_style_variant(1, ctx.style_variant) {
        "lyric_focus" => draw_lyric_focus(ctx, data, accent, playing),
        "frosted_album" => draw_album_or_vinyl(ctx, data, accent, playing, ArtworkShape::FrostedRounded),
        "disc" => draw_record(ctx, data, accent, playing, ArtworkShape::CircularDisc, quiet),
        _ => draw_record(ctx, data, accent, playing, ArtworkShape::Vinyl, quiet),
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

// 黑胶和圆形封面共用四档版式。磨砂封面与歌词焦点保留各自的扩展布局。
fn draw_record(
    ctx: &WidgetDrawCtx,
    data: &Data,
    accent: [u8; 3],
    playing: bool,
    shape: ArtworkShape,
    quiet: bool,
) -> Result<()> {
    use WidgetSizeClass::*;
    let Some(media) = data.media else {
        return draw_empty_state(ctx);
    };
    let canvas = ctx.canvas;
    let (art, meta, play, meter, font) = match ctx.size_class {
        Banner => (
            rect(14., 18., 68., 68.),
            rect(94., 26., 160., 40.),
            rect(266., 36., 32., 32.),
            Some(rect(94., 75., 160., 4.)),
            14.,
        ),
        Small => (
            rect(42., 14., 84., 84.),
            rect(14., 113., 102., 41.),
            rect(122., 117., 32., 32.),
            None,
            13.,
        ),
        Square => (
            rect(92., 28., 168., 168.),
            rect(20., 204., 312., 42.),
            rect(160., 300., 32., 32.),
            Some(rect(20., 254., 312., 6.)),
            16.,
        ),
        Medium | Wide => (
            rect(16., 28., 112., 112.),
            rect(144., 18., ctx.width - 160., 48.),
            rect(ctx.width - 78., 118., 32., 32.),
            Some(rect(144., 104., ctx.width - 160., 4.)),
            15.,
        ),
    };
    let spin = effective_spin_rad(playing, !quiet && ctx.motion_allowed, data.media_spin_rad);
    draw_artwork_visual(ctx, art, data.media, accent, spin, playing, shape)?;
    let title = D2D_RECT_F {
        bottom: meta.top + font + 6.,
        ..meta
    };
    let byline = D2D_RECT_F {
        top: title.bottom + 1.,
        ..meta
    };
    let artist = if media.artist.trim().is_empty() {
        media.album.trim()
    } else {
        media.artist.trim()
    };
    if ctx.size_class == Square {
        canvas.label(media.title.trim(), title, font, ctx.ink(1.))?;
        canvas.label_regular(artist, byline, 12., ctx.muted())?;
    } else {
        canvas.label_left(media.title.trim(), title, font, ctx.ink(1.))?;
        canvas.label_left_regular(artist, byline, 12., ctx.muted())?;
    }
    let progress = data
        .media_progress
        .filter(|p| p.position_seconds.is_finite() && p.duration_seconds.is_finite() && p.duration_seconds > 0.);
    // 时间与进度共用一次采样，避免暂停时经 f32 比例反推少一秒。
    let position = progress.map_or(0., |p| {
        let elapsed = if playing { p.sampled_at.elapsed().as_secs_f64() } else { 0. };
        (p.position_seconds + elapsed).clamp(0., p.duration_seconds)
    });
    if let Some(bar) = meter {
        draw_linear_meter(
            ctx,
            bar,
            progress.map_or(0., |p| (position / p.duration_seconds) as f32),
            ctx.theme.accent.primary,
        )?;
    }
    if matches!(ctx.size_class, Medium | Wide | Square) {
        let square = ctx.size_class == Square;
        let dx = if square { 48. } else { 30. };
        for (offset, icon, action) in [
            (-dx, VectorIcon::Prev, "music.prev"),
            (dx, VectorIcon::Next, "music.next"),
        ] {
            let size = if square { 28. } else { 22. };
            draw_control_button(
                ctx,
                rect(
                    play.left + 16. + offset - size / 2.,
                    play.top + 16. - size / 2.,
                    size,
                    size,
                ),
                icon,
                action,
                false,
            )?;
        }
        if let Some(p) = progress {
            let pos = format_playback_time(position);
            let end = format_playback_time(p.duration_seconds);
            canvas.with_font_family(Some("mono_num"), || {
                if square {
                    canvas.label_left_regular(
                        &pos,
                        rect(20., 264., 120., 19.),
                        12.,
                        ctx.muted(),
                    )?;
                    canvas.label_right(&end, rect(212., 264., 120., 19.), 12., ctx.muted())
                } else {
                    let label = format!("{pos} / {end}");
                    let area = rect(144., 118., play.left - 177., 32.);
                    let size = if canvas.label_width(&label, 12.)? > area.right - area.left {
                        10.
                    } else {
                        12.
                    };
                    canvas.label_left_regular(&label, area, size, ctx.muted())
                }
            })?;
        }
    }
    // 静默仅暂停视觉旋转，播放按钮始终反映系统媒体会话的实际状态。
    canvas.fill_circle(
        D2D_POINT_2F {
            x: play.left + 16.,
            y: play.top + 16.,
        },
        16.,
        ctx.accent_primary(if ctx.is_hovered_rect(play) { 0.86 } else { 1. }),
    )?;
    draw_vector_icon(
        canvas,
        if playing {
            VectorIcon::Pause
        } else {
            VectorIcon::Play
        },
        inset(play, 9.5),
        rgba([255; 3], 1.),
        None,
        1.5,
    )?;
    ctx.push_action("music.toggle", play);
    Ok(())
}

fn draw_album_or_vinyl(
    ctx: &WidgetDrawCtx,
    data: &Data,
    accent: [u8; 3],
    playing: bool,
    shape: ArtworkShape,
) -> Result<()> {
    let media = data.media;
    let title = media.map_or("", |m| m.title.trim());
    let artist = media
        .map(|m| {
            let a = m.artist.trim();
            if a.is_empty() {
                let alb = m.album.trim();
                if alb.is_empty() {
                    if playing { "正在播放" } else { "已暂停" }
                } else {
                    alb
                }
            } else {
                a
            }
        })
        .unwrap_or("正在播放");
    let progress = data.media_progress.map_or(0.0, |p| p.fraction(playing));
    let spin_rad = effective_spin_rad(playing, ctx.motion_allowed, data.media_spin_rad);
    let time_label = data
        .media_progress
        .filter(|p| p.duration_seconds.is_finite() && p.duration_seconds > 0.0)
        .map(|p| {
            let pos = (p.duration_seconds * progress as f64).clamp(0.0, p.duration_seconds);
            format!(
                "{} / {}",
                format_playback_time(pos),
                format_playback_time(p.duration_seconds)
            )
        });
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
        draw_artwork_visual(ctx, art_r, media, accent, spin_rad, playing, shape)?;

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
        draw_artwork_visual(ctx, art_r, media, accent, spin_rad, playing, shape)?;

        let text_top = art_r.bottom + 12.0;
        draw_smart_text(
            ctx,
            title,
            D2D_RECT_F {
                left: content.left,
                top: text_top,
                right: content.right,
                bottom: text_top + 22.0,
            },
            15.0,
            true,
            1,
            ctx.ink(0.98),
        )?;
        draw_smart_text(
            ctx,
            artist,
            D2D_RECT_F {
                left: content.left,
                top: text_top + 22.0,
                right: content.right,
                bottom: text_top + 40.0,
            },
            12.0,
            false,
            1,
            ctx.muted(),
        )?;

        let meter_r = D2D_RECT_F {
            left: content.left + 8.0,
            top: content.bottom - 52.0,
            right: content.right - 8.0,
            bottom: content.bottom - 47.0,
        };
        draw_linear_meter(ctx, meter_r, progress, accent)?;
        if let Some(ref tl) = time_label {
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_regular(
                    tl,
                    D2D_RECT_F {
                        left: meter_r.left,
                        top: meter_r.bottom + 1.0,
                        right: meter_r.right,
                        bottom: meter_r.bottom + 15.0,
                    },
                    10.5,
                    ctx.muted(),
                )
            })?;
        }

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
    draw_artwork_visual(ctx, art_r, media, accent, spin_rad, playing, shape)?;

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

    // 右下角微频谱（播放中、允许动效且空间充足时展示），否则在空间充足时显示真实时长
    let controls_right = right_col.left + btn_sz * 3.0 + gap * 2.0;
    let spec_w = right_col.right - controls_right - 12.0;
    if playing && ctx.motion_allowed && spec_w >= 44.0 {
        let spec_r = D2D_RECT_F {
            left: right_col.right - spec_w.min(72.0),
            top: row_y + 4.0,
            right: right_col.right,
            bottom: right_col.bottom - 3.0,
        };
        draw_micro_spectrum(ctx, spec_r, &data.spectrum, accent)?;
    } else if spec_w >= 68.0
        && let Some(ref tl) = time_label
    {
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_right(
                tl,
                D2D_RECT_F {
                    left: controls_right + 8.0,
                    top: row_y + 4.0,
                    right: right_col.right,
                    bottom: right_col.bottom - 2.0,
                },
                10.5,
                ctx.muted(),
            )
        })?;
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
    let spin_rad = effective_spin_rad(playing, ctx.motion_allowed, data.media_spin_rad);
    draw_artwork_visual(ctx, mini_r, media, accent, spin_rad, playing, ArtworkShape::Vinyl)?;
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
    shape: ArtworkShape,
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

    if shape == ArtworkShape::Vinyl {
        return draw_vinyl_artwork_bitmap(
            ctx,
            D2D_POINT_2F { x: cx, y: cy },
            radius * 0.96,
            media.and_then(|m| m.artwork.as_ref()),
            accent,
            spin_rad,
        );
    }

    // `disc`：圆形封面（随播控旋转，无黑胶沟槽）；`frosted_album`：圆角方形封面。
    let is_disc = shape == ArtworkShape::CircularDisc;
    let r = if is_disc {
        radius
    } else {
        (radius * 0.34).clamp(6.0, 14.0)
    };
    let center = D2D_POINT_2F { x: cx, y: cy };
    let draw_inner = || -> Result<()> {
        if let Some(art) = media.and_then(|m| m.artwork.as_ref())
            && let Ok(bmp) = ctx.canvas.artwork_bitmap(art)
        {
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
    };

    if is_disc && spin_rad.abs() > 0.0001 {
        ctx.canvas.with_rotation(cx, cy, spin_rad.to_degrees(), draw_inner)?;
    } else {
        draw_inner()?;
    }

    if is_disc && radius >= 18.0 {
        ctx.canvas.stroke_arc(
            center,
            radius * 0.88,
            -135.0,
            65.0,
            1.4,
            rgba([255, 255, 255], if ctx.light { 0.36 } else { 0.22 }),
        )?;
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn music_style_variant_resolution_and_fallback() {
        assert_eq!(resolve_known_style_variant(1, "disc"), "disc");
        assert_eq!(resolve_known_style_variant(1, "vinyl"), "vinyl");
        assert_eq!(resolve_known_style_variant(1, "frosted_album"), "frosted_album");
        assert_eq!(resolve_known_style_variant(1, "lyric_focus"), "lyric_focus");
        assert_eq!(resolve_known_style_variant(1, "unknown"), "frosted_album");
    }

    #[test]
    fn music_spin_and_time_formatting() {
        assert_eq!(effective_spin_rad(true, true, 1.25), 1.25);
        assert_eq!(effective_spin_rad(true, false, 1.25), 0.0);
        assert_eq!(effective_spin_rad(false, true, 1.25), 0.0);
        assert_eq!(effective_spin_rad(true, true, f32::NAN), 0.0);
        assert_eq!(format_playback_time(98.7), "01:38");
        assert_eq!(format_playback_time(225.0), "03:45");
        assert_eq!(format_playback_time(-5.0), "00:00");
        assert_eq!(format_playback_time(f64::NAN), "00:00");
    }
}
