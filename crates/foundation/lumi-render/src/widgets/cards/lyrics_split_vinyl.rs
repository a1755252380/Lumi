//! 载体 B · 独立桌面歌词组件：`split`（专辑双栏）与 `vinyl`（黑胶唱片卡）构型。
//!
//! 遵循严格依赖方向：`lumi-render` 不反向依赖 `lumi-lyrics`。
//! 本模块负责绘制左侧专辑封面 / 旋转黑胶唱盘（含唱针动画）、曲目副标题、
//! 可选侧栏底部播控与进度条，以及无媒体占位；并通过 `content_rect` 向宿主
//! 报告留给 `lumi-lyrics::LyricsEngine` 的安全歌词绘制区域。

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

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::compute_card_layout,
    primitives::{
        WidgetDrawCtx, draw_linear_meter, draw_smart_text, draw_sub_card,
        draw_vinyl_artwork_bitmap,
    },
    rgba,
};

/// 单一布局几何来源，确保 `content_rect` 与 `draw` 严丝合缝、绝不重叠。
#[derive(Clone, Copy)]
struct SplitVinylGeometry {
    /// 是否退化为「顶部紧凑头部 + 下方全宽歌词区」（`Small` 窄方尺寸专用）。
    stacked_small: bool,
    /// 侧栏（或 `Small` 顶部头部）区域。
    side: D2D_RECT_F,
    /// 留给 `lumi-lyrics::LyricsEngine` 的安全歌词区域。
    lyric: D2D_RECT_F,
    /// `show_controls == true` 时的播控 + 进度条区域。
    controls: Option<D2D_RECT_F>,
    /// 左侧封面 / 黑胶唱盘直径上限。
    disc_max: f32,
}

fn compute_geometry(
    size_class: WidgetSizeClass,
    width: f32,
    height: f32,
    style_variant: &str,
    show_controls: bool,
) -> SplitVinylGeometry {
    let layout = compute_card_layout(size_class, width, height);
    let content = layout.content;
    let cw = (content.right - content.left).max(1.0);
    let ch = (content.bottom - content.top).max(1.0);

    // Small (168x168，内容约 140x140)：上下退化布局，确保歌词拥有完整宽度不与封面挤压。
    if size_class == WidgetSizeClass::Small {
        let head_h = 40.0_f32.min(ch * 0.34);
        let side = D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.right,
            bottom: content.top + head_h,
        };
        let controls_h = if show_controls { 28.0 } else { 0.0 };
        let controls = if show_controls {
            Some(D2D_RECT_F {
                left: content.left,
                top: content.bottom - controls_h,
                right: content.right,
                bottom: content.bottom,
            })
        } else {
            None
        };
        let lyric_top = side.bottom + 6.0;
        let lyric_bottom = if show_controls {
            (content.bottom - controls_h - 4.0).max(lyric_top + 20.0)
        } else {
            content.bottom
        };
        return SplitVinylGeometry {
            stacked_small: true,
            side,
            lyric: D2D_RECT_F {
                left: content.left,
                top: lyric_top,
                right: content.right,
                bottom: lyric_bottom,
            },
            controls,
            disc_max: head_h.clamp(28.0, 40.0),
        };
    }

    let is_vinyl = style_variant == "vinyl";
    let (side_w, side_gap, controls_h, disc_max): (f32, f32, f32, f32) = match size_class {
        WidgetSizeClass::Banner => (
            if show_controls { 84.0 } else { 74.0 },
            10.0,
            if show_controls { 26.0 } else { 0.0 },
            if show_controls { 46.0 } else if is_vinyl { 62.0 } else { 52.0 },
        ),
        WidgetSizeClass::Wide => (
            144.0,
            16.0,
            if show_controls { 34.0 } else { 0.0 },
            if show_controls { 96.0 } else { 122.0 },
        ),
        WidgetSizeClass::Square => (
            128.0,
            12.0,
            if show_controls { 36.0 } else { 0.0 },
            if show_controls { 112.0 } else { 118.0 },
        ),
        _ => (
            // Medium
            108.0,
            12.0,
            if show_controls { 30.0 } else { 0.0 },
            if show_controls { 66.0 } else if is_vinyl { 90.0 } else { 82.0 },
        ),
    };

    let clamped_side_w = side_w.min((cw * 0.42).max(52.0));
    let side = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.left + clamped_side_w,
        bottom: content.bottom,
    };
    let controls = if show_controls {
        Some(D2D_RECT_F {
            left: side.left,
            top: (side.bottom - controls_h).max(side.top),
            right: side.right,
            bottom: side.bottom,
        })
    } else {
        None
    };
    let lyric_left = (side.right + side_gap).min(content.right - 24.0);
    let lyric = D2D_RECT_F {
        left: lyric_left,
        top: content.top,
        right: content.right,
        bottom: content.bottom,
    };

    SplitVinylGeometry {
        stacked_small: false,
        side,
        lyric,
        controls,
        disc_max,
    }
}

/// 计算 `split` / `vinyl` 构型中留给 `lumi-lyrics::LyricsEngine` 的安全绘制区域（卡片本地 DIP 坐标）。
pub fn content_rect(
    size_class: WidgetSizeClass,
    style_variant: &str,
    show_controls: bool,
) -> D2D_RECT_F {
    let [w, h] = size_class.base_dimensions();
    compute_geometry(size_class, w, h, style_variant, show_controls).lyric
}

/// 绘制 `split`（专辑双栏）与 `vinyl`（黑胶唱片卡）构型。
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
    let show_controls = cfg.lyrics_widget_show_controls;
    let resolved = resolve_known_style_variant(9, ctx.style_variant);
    let is_vinyl = resolved == "vinyl";
    let spin_rad = if playing && ctx.motion_allowed && data.media_spin_rad.is_finite() {
        data.media_spin_rad
    } else {
        0.0
    };
    let geo = compute_geometry(
        ctx.size_class,
        ctx.width,
        ctx.height,
        resolved,
        show_controls,
    );

    if geo.stacked_small {
        draw_small_header(
            ctx,
            geo.side,
            media,
            accent,
            spin_rad,
            playing,
            is_vinyl,
            has_media,
        )?;
    } else {
        draw_sidebar(
            ctx,
            geo.side,
            geo.controls,
            geo.disc_max,
            media,
            accent,
            spin_rad,
            playing,
            is_vinyl,
            has_media,
        )?;
    }

    // 侧栏垂直细分割线（增强双栏层次感，仅非堆叠且空间足够时绘制）
    if !geo.stacked_small {
        let sep_x = (geo.side.right + geo.lyric.left) * 0.5;
        let sep_pad = if ctx.size_class == WidgetSizeClass::Banner {
            8.0
        } else {
            10.0
        };
        if geo.side.bottom - geo.side.top > sep_pad * 2.0 + 12.0 {
            ctx.canvas.stroke_line(
                D2D_POINT_2F {
                    x: sep_x,
                    y: geo.side.top + sep_pad,
                },
                D2D_POINT_2F {
                    x: sep_x,
                    y: geo.side.bottom - sep_pad,
                },
                0.8,
                ctx.hairline(),
            )?;
        }
    }

    // 无播放媒体时在歌词主体区展示轻量静默占位
    if !has_media {
        let mid_y = (geo.lyric.top + geo.lyric.bottom) * 0.5;
        draw_smart_text(
            ctx,
            "等待播放音乐",
            D2D_RECT_F {
                left: geo.lyric.left,
                top: mid_y - 11.0,
                right: geo.lyric.right,
                bottom: mid_y + 11.0,
            },
            if ctx.size_class == WidgetSizeClass::Small {
                12.0
            } else {
                13.0
            },
            false,
            1,
            ctx.muted(),
        )?;
    }

    // 仅显式开启 `lyrics_widget_show_controls` 时渲染播控按钮与细进度条
    if show_controls && let Some(ctrl_r) = geo.controls {
        let progress = data.media_progress.map_or(0.0, |p| p.fraction(playing));
        draw_controls(ctx, ctrl_r, progress, accent, playing)?;
    }

    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_small_header(
    ctx: &WidgetDrawCtx,
    head_r: D2D_RECT_F,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    accent: [u8; 3],
    spin_rad: f32,
    playing: bool,
    is_vinyl: bool,
    has_media: bool,
) -> Result<()> {
    let art_d = (head_r.bottom - head_r.top).clamp(28.0, 40.0);
    let art_r = D2D_RECT_F {
        left: head_r.left,
        top: head_r.top,
        right: head_r.left + art_d,
        bottom: head_r.top + art_d,
    };
    if is_vinyl {
        let center = D2D_POINT_2F {
            x: (art_r.left + art_r.right) * 0.5,
            y: (art_r.top + art_r.bottom) * 0.5,
        };
        draw_vinyl_with_tonearm(ctx, center, art_d * 0.48, media, accent, spin_rad, playing)?;
    } else {
        draw_album_cover(ctx, art_r, media, accent, playing)?;
    }

    let text_left = art_r.right + 8.0;
    if head_r.right - text_left > 24.0 {
        let (title, artist) = if has_media {
            media_labels(media)
        } else {
            ("未在播放", "等待音乐同步")
        };
        let mid_y = (head_r.top + head_r.bottom) * 0.5;
        draw_smart_text(
            ctx,
            title,
            D2D_RECT_F {
                left: text_left,
                top: mid_y - 16.0,
                right: head_r.right,
                bottom: mid_y + 1.0,
            },
            11.5,
            true,
            1,
            ctx.ink(0.94),
        )?;
        draw_smart_text(
            ctx,
            artist,
            D2D_RECT_F {
                left: text_left,
                top: mid_y + 1.0,
                right: head_r.right,
                bottom: mid_y + 16.0,
            },
            10.0,
            false,
            1,
            ctx.muted(),
        )?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_sidebar(
    ctx: &WidgetDrawCtx,
    side_r: D2D_RECT_F,
    controls_r: Option<D2D_RECT_F>,
    disc_max: f32,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    accent: [u8; 3],
    spin_rad: f32,
    playing: bool,
    is_vinyl: bool,
    has_media: bool,
) -> Result<()> {
    let side_w = (side_r.right - side_r.left).max(1.0);
    let top = side_r.top;
    let bottom = match controls_r {
        Some(cr) => (cr.top - 4.0).max(top + 20.0),
        None => side_r.bottom,
    };
    let avail_h = (bottom - top).max(1.0);
    let show_meta = ctx.size_class != WidgetSizeClass::Banner && avail_h >= 82.0;
    let meta_h = if show_meta {
        match ctx.size_class {
            WidgetSizeClass::Wide => 38.0,
            WidgetSizeClass::Square => 42.0,
            _ => 31.0,
        }
    } else {
        0.0
    };
    let meta_gap = if show_meta {
        if ctx.size_class == WidgetSizeClass::Square {
            10.0
        } else {
            5.0
        }
    } else {
        0.0
    };

    let art_avail_h = (avail_h - meta_h - meta_gap).max(24.0);
    let art_d = art_avail_h.min(side_w - if is_vinyl { 6.0 } else { 4.0 }).min(disc_max).max(28.0);
    let block_h = art_d + meta_gap + meta_h;
    let block_top = top + (avail_h - block_h).max(0.0) * 0.5;
    let art_left = side_r.left + (side_w - art_d) * 0.5;
    let art_r = D2D_RECT_F {
        left: art_left,
        top: block_top,
        right: art_left + art_d,
        bottom: block_top + art_d,
    };

    if is_vinyl {
        let center = D2D_POINT_2F {
            x: (art_r.left + art_r.right) * 0.5,
            y: (art_r.top + art_r.bottom) * 0.5,
        };
        draw_vinyl_with_tonearm(ctx, center, art_d * 0.48, media, accent, spin_rad, playing)?;
    } else {
        draw_album_cover(ctx, art_r, media, accent, playing)?;
    }

    if show_meta {
        let (title, artist) = if has_media {
            media_labels(media)
        } else {
            ("未在播放", "等待音乐同步")
        };
        let meta_top = art_r.bottom + meta_gap;
        let title_sz = match ctx.size_class {
            WidgetSizeClass::Wide | WidgetSizeClass::Square => 12.5,
            _ => 11.5,
        };
        let artist_sz = match ctx.size_class {
            WidgetSizeClass::Wide | WidgetSizeClass::Square => 10.5,
            _ => 9.8,
        };
        let title_h = title_sz + 5.5;
        draw_smart_text(
            ctx,
            title,
            D2D_RECT_F {
                left: side_r.left,
                top: meta_top,
                right: side_r.right,
                bottom: meta_top + title_h,
            },
            title_sz,
            true,
            1,
            ctx.ink(if has_media { 0.96 } else { 0.72 }),
        )?;
        draw_smart_text(
            ctx,
            artist,
            D2D_RECT_F {
                left: side_r.left,
                top: meta_top + title_h - 1.0,
                right: side_r.right,
                bottom: (meta_top + meta_h).max(meta_top + title_h + 10.0),
            },
            artist_sz,
            false,
            1,
            ctx.muted(),
        )?;
    }
    Ok(())
}

/// `split` 构型：圆角专辑封面质感（接入真实 `ArtworkBitmap`，无封面时优雅回退）。
fn draw_album_cover(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    accent: [u8; 3],
    playing: bool,
) -> Result<()> {
    let side = (rect.right - rect.left).min(rect.bottom - rect.top).max(1.0);
    let corner_r = (side * 0.14).clamp(6.0, 14.0);

    // 播放中且非单色暖纸模式时叠加主色环境柔光
    if playing && !ctx.is_monochrome() && ctx.theme.allow_neon_gradient && side >= 34.0 {
        let cx = (rect.left + rect.right) * 0.5;
        let cy = (rect.top + rect.bottom) * 0.5;
        let _ = ctx.canvas.radial_ellipse(
            D2D_POINT_2F { x: cx, y: cy },
            side * 0.62,
            side * 0.62,
            rgba(accent, 0.22),
            rgba(accent, 0.0),
        );
    }

    // 轻量接触投影，增强双栏立体层次
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: rect.left + 0.5,
                top: rect.top + (side * 0.04).clamp(1.2, 3.0),
                right: rect.right - 0.5,
                bottom: rect.bottom + (side * 0.04).clamp(1.2, 3.0),
            },
            radiusX: corner_r,
            radiusY: corner_r,
        },
        rgba([0, 0, 0], if ctx.light { 0.14 } else { 0.30 }),
    )?;

    if let Some(artwork) = media.and_then(|m| m.artwork.as_ref())
        && let Ok(bmp) = ctx.canvas.artwork_bitmap(artwork)
    {
        ctx.canvas.rounded_bitmap(&bmp, rect, corner_r, 1.0)?;
        ctx.canvas.stroke_round_rect(
            D2D1_ROUNDED_RECT {
                rect,
                radiusX: corner_r,
                radiusY: corner_r,
            },
            rgba([255, 255, 255], if ctx.light { 0.36 } else { 0.18 }),
            1.0,
        )?;
        return Ok(());
    }

    // 无真实封面：圆角次级底板 + 居中唱片矢量图标
    draw_sub_card(ctx, rect, corner_r)?;
    let pad = (side * 0.25).clamp(7.0, 20.0);
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Disc,
        D2D_RECT_F {
            left: rect.left + pad,
            top: rect.top + pad,
            right: rect.right - pad,
            bottom: rect.bottom - pad,
        },
        ctx.muted(),
        None,
        1.5,
    )
}

/// `vinyl` 构型：多层同心沟槽黑胶唱盘 + 专辑中心标签 + 高光反光弧 + 金属唱针动画。
fn draw_vinyl_with_tonearm(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    media: Option<&lumi_core::event::MediaSessionInfo>,
    accent: [u8; 3],
    spin_rad: f32,
    playing: bool,
) -> Result<()> {
    if radius <= 2.0 {
        return Ok(());
    }

    // 播放中且允许渐变时叠加微弱主色光晕
    if playing && !ctx.is_monochrome() && ctx.theme.allow_neon_gradient && radius >= 18.0 {
        let _ = ctx.canvas.radial_ellipse(
            center,
            radius * 1.18,
            radius * 1.18,
            rgba(accent, 0.20),
            rgba(accent, 0.0),
        );
    }

    // 复用统一 6 参数黑胶渲染原语（旋转盘面 + 基础沟槽 + 封面中心标签 + 高光弧 + 主轴孔）
    draw_vinyl_artwork_bitmap(
        ctx,
        center,
        radius,
        media.and_then(|m| m.artwork.as_ref()),
        accent,
        spin_rad,
    )?;

    // 在盘面环带叠加更细腻的多层同心沟槽纹路与额外斜向反光弧（绝不遮盖中心标签）
    if radius >= 20.0 {
        ctx.canvas.with_rotation(center.x, center.y, spin_rad.to_degrees(), || {
            for (frac, alpha) in [(0.94_f32, 0.06), (0.81, 0.07), (0.67, 0.065)] {
                ctx.canvas.stroke_circle(
                    center,
                    radius * frac,
                    0.55,
                    rgba([255, 255, 255], alpha),
                )?;
            }
            ctx.canvas.stroke_arc(
                center,
                radius * 0.72,
                -35.0,
                32.0,
                (radius * 0.045).clamp(0.8, 1.8),
                rgba([255, 255, 255], 0.11),
            )?;
            ctx.canvas.stroke_arc(
                center,
                radius * 0.72,
                145.0,
                32.0,
                (radius * 0.045).clamp(0.8, 1.8),
                rgba([255, 255, 255], 0.08),
            )?;
            Ok(())
        })?;
    }

    // 仅当盘面足够清晰时绘制细腻金属唱针（`Small` 极小图标模式避免糊团）
    if radius >= 20.0 {
        draw_tonearm(ctx, center, radius, playing)?;
    }

    Ok(())
}

/// 唱针动画：播放时落针切入音轨（`22°`），暂停/待机时抬针复位（`-6°`）。
fn draw_tonearm(
    ctx: &WidgetDrawCtx,
    disc_center: D2D_POINT_2F,
    disc_radius: f32,
    playing: bool,
) -> Result<()> {
    let pivot = D2D_POINT_2F {
        x: disc_center.x + disc_radius * 0.88,
        y: disc_center.y - disc_radius * 0.76,
    };
    let arm_len = (disc_radius * 0.96).max(16.0);
    let angle_deg = if playing { 22.0 } else { -6.0 };
    let tube_w = (disc_radius * 0.075).clamp(1.6, 3.0);
    let mono = ctx.is_monochrome();

    let arm_metal = if mono && ctx.light {
        rgba([72, 70, 66], 0.92)
    } else if ctx.light {
        rgba([116, 126, 140], 0.96)
    } else {
        rgba([214, 222, 232], 0.94)
    };
    let arm_highlight = rgba([255, 255, 255], if ctx.light { 0.72 } else { 0.56 });
    let head_col = if mono && ctx.light {
        rgba([42, 40, 36], 0.96)
    } else {
        rgba([38, 42, 50], 0.96)
    };
    let shadow_col = rgba([0, 0, 0], if ctx.light { 0.16 } else { 0.34 });

    ctx.canvas.with_rotation(pivot.x, pivot.y, angle_deg, || {
        let counter_top = D2D_POINT_2F {
            x: pivot.x,
            y: pivot.y - arm_len * 0.17,
        };
        let elbow = D2D_POINT_2F {
            x: pivot.x,
            y: pivot.y + arm_len * 0.74,
        };
        let head = D2D_POINT_2F {
            x: pivot.x - disc_radius * 0.16,
            y: pivot.y + arm_len * 0.98,
        };

        // 唱臂与唱头投影
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: counter_top.x + 1.0,
                y: counter_top.y + 1.8,
            },
            D2D_POINT_2F {
                x: elbow.x + 1.0,
                y: elbow.y + 1.8,
            },
            tube_w + 0.6,
            shadow_col,
        )?;
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: elbow.x + 1.0,
                y: elbow.y + 1.8,
            },
            D2D_POINT_2F {
                x: head.x + 1.0,
                y: head.y + 1.8,
            },
            tube_w + 0.4,
            shadow_col,
        )?;

        // 金属配重尾块
        let cw_w = (tube_w * 2.2).clamp(3.6, 6.4);
        let cw_h = (arm_len * 0.13).clamp(3.0, 5.6);
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: pivot.x - cw_w * 0.5,
                    top: counter_top.y - cw_h * 0.5,
                    right: pivot.x + cw_w * 0.5,
                    bottom: counter_top.y + cw_h * 0.5,
                },
                radiusX: 1.4,
                radiusY: 1.4,
            },
            head_col,
        )?;

        // 主唱臂管身 + 细微高光脊线
        ctx.canvas.stroke_line(counter_top, elbow, tube_w, arm_metal)?;
        ctx.canvas.stroke_line(elbow, head, tube_w * 0.9, arm_metal)?;
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: pivot.x - tube_w * 0.25,
                y: pivot.y + arm_len * 0.08,
            },
            D2D_POINT_2F {
                x: elbow.x - tube_w * 0.25,
                y: elbow.y - 1.0,
            },
            (tube_w * 0.32).max(0.6),
            arm_highlight,
        )?;

        // 唱头壳体与针尖亮核
        let head_r = (tube_w * 1.15).clamp(2.2, 4.0);
        ctx.canvas.fill_circle(head, head_r, head_col)?;
        ctx.canvas.fill_circle(
            D2D_POINT_2F {
                x: head.x - head_r * 0.22,
                y: head.y + head_r * 0.22,
            },
            (head_r * 0.36).max(0.9),
            arm_highlight,
        )?;
        Ok(())
    })?;

    // 固定轴承底座（位于最上层，不随唱臂旋转）
    let base_r = (disc_radius * 0.14).clamp(3.6, 7.2);
    ctx.canvas.fill_circle(pivot, base_r, head_col)?;
    ctx.canvas
        .stroke_circle(pivot, base_r, 0.9, arm_highlight)?;
    ctx.canvas
        .fill_circle(pivot, (base_r * 0.42).max(1.4), arm_metal)?;
    Ok(())
}

/// 侧栏底部（或 `Small` 底部）紧凑播控按钮 + 细进度条。
fn draw_controls(
    ctx: &WidgetDrawCtx,
    ctrl_r: D2D_RECT_F,
    progress: f32,
    accent: [u8; 3],
    playing: bool,
) -> Result<()> {
    let w = (ctrl_r.right - ctrl_r.left).max(1.0);
    let bar_h = 3.0;
    let bar_r = D2D_RECT_F {
        left: ctrl_r.left,
        top: ctrl_r.top + 1.0,
        right: ctrl_r.right,
        bottom: ctrl_r.top + 1.0 + bar_h,
    };
    draw_linear_meter(ctx, bar_r, progress, accent)?;

    let btn_top = bar_r.bottom + 3.0;
    let avail_h = (ctrl_r.bottom - btn_top).max(16.0);
    let side_btn = avail_h.min((w - 14.0) / 3.0).clamp(16.0, 22.0);
    let play_btn = (side_btn + 2.0).min(avail_h).clamp(18.0, 25.0);
    let gap = ((w - side_btn * 2.0 - play_btn) * 0.5).clamp(4.0, 12.0);
    let total_w = side_btn * 2.0 + play_btn + gap * 2.0;
    let start_x = ctrl_r.left + (w - total_w) * 0.5;
    let mid_y = btn_top + avail_h * 0.5;

    let prev_r = D2D_RECT_F {
        left: start_x,
        top: mid_y - side_btn * 0.5,
        right: start_x + side_btn,
        bottom: mid_y + side_btn * 0.5,
    };
    let play_r = D2D_RECT_F {
        left: prev_r.right + gap,
        top: mid_y - play_btn * 0.5,
        right: prev_r.right + gap + play_btn,
        bottom: mid_y + play_btn * 0.5,
    };
    let next_r = D2D_RECT_F {
        left: play_r.right + gap,
        top: mid_y - side_btn * 0.5,
        right: play_r.right + gap + side_btn,
        bottom: mid_y + side_btn * 0.5,
    };

    // 悬停高亮底圈（仅非主按钮）
    for r in [prev_r, next_r] {
        if ctx.is_hovered_rect(r) {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: r,
                    radiusX: side_btn * 0.5,
                    radiusY: side_btn * 0.5,
                },
                ctx.ink(0.11),
            )?;
        }
    }

    // 播放/暂停主按钮：强调色柔底胶囊
    let play_alpha = if ctx.is_hovered_rect(play_r) {
        if ctx.light { 0.24 } else { 0.34 }
    } else if ctx.light {
        0.16
    } else {
        0.24
    };
    let bg = unsafe {
        ctx.canvas
            .context
            .CreateSolidColorBrush(&rgba(accent, play_alpha), None)?
    };
    unsafe {
        ctx.canvas.context.FillRoundedRectangle(
            &D2D1_ROUNDED_RECT {
                rect: play_r,
                radiusX: play_btn * 0.5,
                radiusY: play_btn * 0.5,
            },
            &bg,
        );
    }

    let icon_color = ctx.ink(0.94);
    let side_pad = (side_btn * 0.24).clamp(3.5, 5.5);
    let play_pad = (play_btn * 0.24).clamp(4.0, 6.0);
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Prev,
        inset(prev_r, side_pad),
        icon_color,
        None,
        1.5,
    )?;
    draw_vector_icon(
        ctx.canvas,
        if playing {
            VectorIcon::Pause
        } else {
            VectorIcon::Play
        },
        inset(play_r, play_pad),
        icon_color,
        None,
        1.6,
    )?;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Next,
        inset(next_r, side_pad),
        icon_color,
        None,
        1.5,
    )?;

    ctx.push_action("music.prev", prev_r);
    ctx.push_action("music.toggle", play_r);
    ctx.push_action("music.next", next_r);
    Ok(())
}

fn media_labels(media: Option<&lumi_core::event::MediaSessionInfo>) -> (&str, &str) {
    let title = media
        .map(|m| m.title.trim())
        .filter(|s| !s.is_empty())
        .unwrap_or("等待播放音乐");
    let artist = media
        .map(|m| {
            let a = m.artist.trim();
            if !a.is_empty() {
                a
            } else {
                let alb = m.album.trim();
                if !alb.is_empty() { alb } else { "正在播放" }
            }
        })
        .unwrap_or("等待音乐同步");
    (title, artist)
}

#[inline]
fn inset(r: D2D_RECT_F, d: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.left + d,
        top: r.top + d,
        right: r.right - d,
        bottom: r.bottom - d,
    }
}
