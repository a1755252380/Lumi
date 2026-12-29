//! 12 号组件：照片相框（`fullbleed` 全出血 / `polaroid` 拍立得白底画框；支持 `small` / `medium` / `square`）。
//!
//! 说明：当前 `PhotoWidgetSnapshot` 仅包含元数据（`title`/`caption`/`exif`/`index`/`total`），
//! 尚未携带预解码位图字段；本实现绝不在 UI 绘制路径执行磁盘 IO，待宿主提供位图快照后即可无缝替换占位画幅。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_GRADIENT_STOP},
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    primitives::{WidgetDrawCtx, draw_smart_text},
    rgba,
};

fn dir_basename(path: &str) -> &str {
    let trimmed = path.trim().trim_end_matches(['\\', '/']);
    trimmed
        .rsplit(['\\', '/'])
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or(trimmed)
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let Some(snap) = data.photo else {
        return draw_empty(ctx, &cfg.photo_dir);
    };

    let caption = if !snap.caption.trim().is_empty() {
        snap.caption.trim()
    } else if !snap.title.trim().is_empty() {
        snap.title.trim()
    } else {
        "未命名照片"
    };
    let exif = snap.exif.trim();

    if ctx.style_variant == "polaroid" {
        draw_polaroid(ctx, caption, exif, snap.index, snap.total)
    } else {
        draw_fullbleed(ctx, caption, exif, snap.index, snap.total)
    }
}

fn draw_empty(ctx: &WidgetDrawCtx, photo_dir: &str) -> Result<()> {
    let c = ctx.layout.content;
    let cy = (c.top + c.bottom) * 0.5;
    let dir_trimmed = photo_dir.trim();

    let (title, subtitle) = if dir_trimmed.is_empty() {
        ("未选择相册", "可在组件设置中关联本地照片文件夹".to_string())
    } else {
        ("相册暂无照片", format!("目录：{}", dir_basename(dir_trimmed)))
    };

    ctx.canvas.label(
        title,
        D2D_RECT_F {
            left: c.left,
            top: cy - 22.0,
            right: c.right,
            bottom: cy - 2.0,
        },
        13.0,
        ctx.ink(0.92),
    )?;
    draw_smart_text(
        ctx,
        &subtitle,
        D2D_RECT_F {
            left: c.left + 8.0,
            top: cy + 2.0,
            right: c.right - 8.0,
            bottom: cy + 24.0,
        },
        11.5,
        false,
        2,
        ctx.muted(),
    )?;
    ctx.push_action("photo.select_dir", c);
    Ok(())
}

/// 在给定矩形内绘制大气感渐变照片占位画幅（不触碰文件系统）。
fn draw_photo_matte(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    radius: f32,
    index: usize,
    total: usize,
) -> Result<()> {
    let rr = D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    };

    let (top_rgb, bot_rgb) = if ctx.is_monochrome() {
        ([64, 62, 58], [32, 30, 28])
    } else {
        match index % 3 {
            0 => ([54, 78, 108], [26, 38, 56]),
            1 => ([88, 66, 98], [34, 28, 48]),
            _ => ([48, 86, 82], [22, 42, 44]),
        }
    };

    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba(top_rgb, 0.96),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgba(bot_rgb, 0.98),
        },
    ];
    ctx.canvas.linear_round_rect(
        rr,
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: rect.left,
                y: rect.top,
            },
            endPoint: D2D_POINT_2F {
                x: rect.right,
                y: rect.bottom,
            },
        },
        &stops,
    )?;

    // 极简山丘光影剪影装饰
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let icon_s = (w.min(h) * 0.24).clamp(18.0, 32.0);
    let icon_r = D2D_RECT_F {
        left: rect.left + (w - icon_s) * 0.5,
        top: rect.top + (h - icon_s) * 0.44,
        right: rect.left + (w + icon_s) * 0.5,
        bottom: rect.top + (h + icon_s) * 0.44,
    };
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Sun,
        icon_r,
        rgba([255, 255, 255], 0.28),
        None,
        1.4,
    )?;

    // 右上角照片索引角标
    if total > 1 {
        let badge_w = if total >= 10 { 42.0 } else { 34.0 };
        let badge_r = D2D_RECT_F {
            left: rect.right - badge_w - 8.0,
            top: rect.top + 8.0,
            right: rect.right - 8.0,
            bottom: rect.top + 26.0,
        };
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: badge_r,
                radiusX: 9.0,
                radiusY: 9.0,
            },
            rgba([0, 0, 0], 0.36),
        )?;
        let display_idx = (index % total) + 1;
        ctx.canvas.label(
            &format!("{display_idx}/{total}"),
            badge_r,
            10.5,
            rgba([255, 255, 255], 0.90),
        )?;
    }

    Ok(())
}

fn draw_fullbleed(
    ctx: &WidgetDrawCtx,
    caption: &str,
    exif: &str,
    index: usize,
    total: usize,
) -> Result<()> {
    let inset = 3.0;
    let frame = D2D_RECT_F {
        left: inset,
        top: inset,
        right: ctx.width - inset,
        bottom: ctx.height - inset,
    };
    let radius = (ctx.outer_radius - inset).max(10.0);
    draw_photo_matte(ctx, frame, radius, index, total)?;

    // 底部柔和暗部渐隐确保字幕在亮色图片上依然可读
    let scrim_h = ((frame.bottom - frame.top) * 0.42).clamp(40.0, 74.0);
    let scrim_r = D2D_RECT_F {
        left: frame.left,
        top: frame.bottom - scrim_h,
        right: frame.right,
        bottom: frame.bottom,
    };
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba([0, 0, 0], 0.0),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: rgba([0, 0, 0], 0.62),
        },
    ];
    ctx.canvas.linear_round_rect(
        D2D1_ROUNDED_RECT {
            rect: scrim_r,
            radiusX: radius,
            radiusY: radius,
        },
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: scrim_r.left,
                y: scrim_r.top,
            },
            endPoint: D2D_POINT_2F {
                x: scrim_r.left,
                y: scrim_r.bottom,
            },
        },
        &stops,
    )?;

    let text_b = frame.bottom - 10.0;
    let text_t = text_b - 20.0;
    let show_exif = ctx.size_class != WidgetSizeClass::Small && !exif.is_empty();
    let cap_r = if show_exif {
        let exif_w = ((frame.right - frame.left) * 0.44).clamp(64.0, 148.0);
        let exif_r = D2D_RECT_F {
            left: frame.right - 12.0 - exif_w,
            top: text_t,
            right: frame.right - 12.0,
            bottom: text_b,
        };
        draw_smart_text(
            ctx,
            exif,
            exif_r,
            11.0,
            false,
            1,
            rgba([255, 255, 255], 0.80),
        )?;
        D2D_RECT_F {
            left: frame.left + 12.0,
            top: text_t,
            right: exif_r.left - 10.0,
            bottom: text_b,
        }
    } else {
        D2D_RECT_F {
            left: frame.left + 12.0,
            top: text_t,
            right: frame.right - 12.0,
            bottom: text_b,
        }
    };
    draw_smart_text(
        ctx,
        caption,
        cap_r,
        12.5,
        true,
        1,
        rgba([255, 255, 255], 0.96),
    )?;
    ctx.push_action("photo.next", frame);
    Ok(())
}

fn draw_polaroid(
    ctx: &WidgetDrawCtx,
    caption: &str,
    exif: &str,
    index: usize,
    total: usize,
) -> Result<()> {
    // 拍立得标志性浅暖白画框（与内容字色成对保证高对比度）
    let pad = if ctx.size_class == WidgetSizeClass::Small {
        8.0
    } else {
        11.0
    };
    let footer_h = if ctx.size_class == WidgetSizeClass::Small {
        28.0
    } else {
        36.0
    };
    let frame = D2D_RECT_F {
        left: 3.0,
        top: 3.0,
        right: ctx.width - 3.0,
        bottom: ctx.height - 3.0,
    };
    let outer_r = (ctx.outer_radius - 3.0).max(10.0);
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: frame,
            radiusX: outer_r,
            radiusY: outer_r,
        },
        rgba([248, 246, 242], 0.96),
    )?;
    ctx.canvas.stroke_round_rect(
        D2D1_ROUNDED_RECT {
            rect: frame,
            radiusX: outer_r,
            radiusY: outer_r,
        },
        rgba([28, 30, 34], 0.12),
        1.0,
    )?;

    let img_r = D2D_RECT_F {
        left: frame.left + pad,
        top: frame.top + pad,
        right: frame.right - pad,
        bottom: frame.bottom - footer_h,
    };
    draw_photo_matte(ctx, img_r, (outer_r - pad).max(6.0), index, total)?;

    let cap_t = img_r.bottom + 4.0;
    let cap_b = frame.bottom - 6.0;
    let dark_ink = rgba([32, 34, 38], 0.92);
    let muted_ink = rgba([72, 76, 84], 0.72);
    let show_exif = ctx.size_class != WidgetSizeClass::Small && !exif.is_empty();

    let cap_r = if show_exif {
        let exif_w = ((img_r.right - img_r.left) * 0.44).clamp(64.0, 148.0);
        let exif_r = D2D_RECT_F {
            left: img_r.right - exif_w,
            top: cap_t,
            right: img_r.right,
            bottom: cap_b,
        };
        draw_smart_text(ctx, exif, exif_r, 11.0, false, 1, muted_ink)?;
        D2D_RECT_F {
            left: img_r.left,
            top: cap_t,
            right: exif_r.left - 8.0,
            bottom: cap_b,
        }
    } else {
        D2D_RECT_F {
            left: img_r.left,
            top: cap_t,
            right: img_r.right,
            bottom: cap_b,
        }
    };
    draw_smart_text(ctx, caption, cap_r, 12.5, true, 1, dark_ink)?;
    ctx.push_action("photo.next", frame);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{PhotoWidgetSnapshot, layout::compute_card_layout},
    };

    #[test]
    fn dir_basename_extracts_folder_name() {
        assert_eq!(dir_basename(r"C:\Users\demo\Pictures\Travel\"), "Travel");
        assert_eq!(dir_basename("/photos/summer"), "summer");
        assert_eq!(dir_basename("Wallpapers"), "Wallpapers");
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn photo_renders_fullbleed_and_polaroid_distinctly() {
        let surface = OffscreenSurface::new(360, 180).unwrap();
        let mut full_px = vec![0u8; 360 * 180 * 4];
        let mut pol_px = vec![0u8; 360 * 180 * 4];
        let snap = PhotoWidgetSnapshot {
            title: "湖畔晨光".into(),
            caption: "意大利科莫湖 · 清晨薄雾".into(),
            exif: "35mm f/1.8 1/500s ISO 100 · Leica M11".into(),
            index: 0,
            total: 3,
        };
        let cfg = DesktopWidgets {
            photo_dir: r"C:\Pictures\Como".into(),
            ..Default::default()
        };
        let data = Data {
            photo: Some(&snap),
            ..Default::default()
        };
        let theme = resolve_surface_theme(
            "liquid_glass",
            ThemePolarity::Dark,
            LocalWallpaperSample::fallback(false),
            65,
            None,
        );
        let layout = compute_card_layout(WidgetSizeClass::Medium, 352.0, 168.0);
        for (style, buf) in [("fullbleed", &mut full_px), ("polaroid", &mut pol_px)] {
            surface
                .draw_rgba(96, buf, |canvas| {
                    let ctx = WidgetDrawCtx::new(
                        canvas,
                        theme,
                        WidgetSizeClass::Medium,
                        style,
                        352.0,
                        168.0,
                        layout.outer_radius,
                        layout,
                        false,
                        0.0,
                        None,
                    );
                    draw(&ctx, &cfg, &data)?;
                    assert!(
                        ctx.take_actions()
                            .iter()
                            .any(|h| h.action_id == "photo.next")
                    );
                    Ok(())
                })
                .unwrap();
        }
        assert_ne!(full_px, pol_px);
    }
}
