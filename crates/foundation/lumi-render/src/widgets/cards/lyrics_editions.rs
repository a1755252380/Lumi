//! 歌词卡片左侧图形和歌词区共用一份尺寸计算，避免预览、实际绘制和命中位置偏移。
use super::*;
use crate::widgets::primitives::draw_sub_card;
use std::f32::consts::TAU;

pub(super) fn art_bounds(
    size: WidgetSizeClass,
    style: &str,
    content: D2D_RECT_F,
) -> Option<(D2D_RECT_F, f32)> {
    let compact = size == WidgetSizeClass::Small;
    let h = content.bottom - content.top;
    let w = content.right - content.left;
    let width = match style {
        "orbit" => (w * 0.30).min(h * 0.89),
        "cassette" => (w * 0.33).min(h * 1.15),
        "ticket" => (w * 0.21).clamp(52.0, 88.0),
        _ => return None,
    };
    // 窄方卡将图形放入标题行；歌词仍占整行。
    if compact {
        return Some((
            D2D_RECT_F {
                right: content.left + 19.0,
                bottom: content.top + 19.0,
                ..content
            },
            0.0,
        ));
    }
    Some((
        D2D_RECT_F {
            right: content.left + width,
            ..content
        },
        width + 10.0,
    ))
}

pub(super) fn draw(
    ctx: &WidgetDrawCtx,
    data: &Data,
    rect: D2D_RECT_F,
    rgb: [u8; 3],
    playing: bool,
    style_variant: &str,
) -> Result<()> {
    let center = D2D_POINT_2F {
        x: (rect.left + rect.right) * 0.5,
        y: (rect.top + rect.bottom) * 0.5,
    };
    let width = rect.right - rect.left;
    let accent = rgba(rgb, if playing { 0.95 } else { 0.65 });
    let progress = data.media_progress.filter(|p| {
        p.duration_seconds.is_finite() && p.duration_seconds > 0.0 && p.position_seconds.is_finite()
    });
    let fraction = progress.map_or(0.0, |p| p.fraction(playing));
    let c = ctx.canvas;
    let compact = ctx.size_class == WidgetSizeClass::Small;
    let spin = if playing && ctx.motion_allowed && data.media_spin_rad.is_finite() {
        data.media_spin_rad
    } else {
        0.0
    };
    match style_variant {
        "orbit" => {
            let radius = width * 0.46;
            c.stroke_circle(center, radius, 1.0, ctx.ink(0.21))?;
            c.stroke_arc(center, radius, -90.0, 360.0 * fraction, 2.0, accent)?;
            let angle = TAU * fraction;
            c.fill_circle(
                D2D_POINT_2F {
                    x: center.x + radius * angle.sin(),
                    y: center.y - radius * angle.cos(),
                },
                (radius * 0.09).clamp(1.5, 4.5),
                accent,
            )?;
            let r = radius * 0.79;
            if let Some(art) = data.media.and_then(|m| m.artwork.as_ref())
                && let Ok(bitmap) = c.artwork_bitmap(art)
            {
                c.rounded_bitmap(
                    &bitmap,
                    D2D_RECT_F {
                        left: center.x - r,
                        right: center.x + r,
                        top: center.y - r,
                        bottom: center.y + r,
                    },
                    r,
                    1.0,
                )?;
            } else {
                c.fill_circle(center, r, rgba(rgb, 0.14))?;
                for (i, scale) in [0.48, 0.28, 0.12].into_iter().enumerate() {
                    c.stroke_circle(center, r * scale, 1.1, ctx.ink(0.25 + i as f32 * 0.14))?;
                }
                c.fill_circle(center, r * 0.08, accent)?;
            }
            if !compact {
                for i in 0..36 {
                    let a = i as f32 * TAU / 36.0;
                    c.fill_circle(
                        D2D_POINT_2F {
                            x: center.x + a.cos() * radius * 0.90,
                            y: center.y + a.sin() * radius * 0.90,
                        },
                        if i % 3 == 0 { 1.1 } else { 0.55 },
                        ctx.ink(0.48),
                    )?;
                }
            }
        }
        "ticket" => {
            let sep = rect.right - 1.0;
            let mut y = rect.top + 2.0;
            while y < rect.bottom {
                c.fill_circle(D2D_POINT_2F { x: sep, y }, 0.85, ctx.ink(0.35))?;
                y += 5.0;
            }
            let left = rect.left + 1.0;
            let right = sep - if compact { 3.0 } else { 8.0 };
            let bar_y = if compact { center.y } else { center.y + 14.0 };
            let bar_h = if compact { 5.0 } else { 9.0 };
            let mut x = left;
            for weight in [
                1., 2., 1., 3., 1., 2., 2., 1., 3., 1., 1., 2., 1., 3., 1., 2., 1., 1.,
            ]
            .into_iter()
            .cycle()
            {
                if x + weight > right {
                    break;
                }
                c.stroke_line(
                    D2D_POINT_2F {
                        x,
                        y: bar_y - bar_h,
                    },
                    D2D_POINT_2F {
                        x,
                        y: bar_y + bar_h,
                    },
                    weight,
                    if x - left < (right - left) * fraction {
                        accent
                    } else {
                        ctx.ink(0.45)
                    },
                )?;
                x += weight + 1.65;
            }
            if !compact {
                let time = progress
                    .map(|p| {
                        let sec = (p.duration_seconds * fraction as f64) as u64;
                        format!("{:02}:{:02}", sec / 60, sec % 60)
                    })
                    .unwrap_or_else(|| "—:—".into());
                c.label(
                    &time,
                    D2D_RECT_F {
                        left,
                        right,
                        top: center.y - 24.,
                        bottom: center.y - 2.,
                    },
                    (width * 0.225).clamp(11., 16.),
                    ctx.ink(0.92),
                )?;
            }
        }
        "cassette" => {
            let h = width * 0.64;
            let body = D2D_RECT_F {
                top: center.y - h * 0.5,
                bottom: center.y + h * 0.5,
                ..rect
            };
            let radius = width * 0.09;
            draw_sub_card(ctx, body, radius)?;
            c.stroke_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: body,
                    radiusX: radius,
                    radiusY: radius,
                },
                ctx.ink(0.34),
                1.,
            )?;
            if !compact {
                for i in 0..3 {
                    let y = body.top + width * (0.09 + i as f32 * 0.038);
                    c.stroke_line(
                        D2D_POINT_2F {
                            x: body.left + radius,
                            y,
                        },
                        D2D_POINT_2F {
                            x: body.right - radius,
                            y,
                        },
                        width * 0.023,
                        rgba(rgb, 0.90 - i as f32 * 0.22),
                    )?;
                }
                c.stroke_line(
                    D2D_POINT_2F {
                        x: body.left + width * 0.26,
                        y: body.bottom - radius,
                    },
                    D2D_POINT_2F {
                        x: body.right - width * 0.26,
                        y: body.bottom - radius,
                    },
                    2.0,
                    ctx.ink(0.35),
                )?;
            }
            for (direction, amount) in [(-1., 1. - fraction), (1., fraction)] {
                let hub = D2D_POINT_2F {
                    x: center.x + direction * width * 0.205,
                    y: center.y + width * 0.033,
                };
                let r = width * 0.085;
                c.fill_circle(hub, r * (1.22 + amount * 0.55), ctx.ink(0.24))?;
                c.stroke_circle(hub, r, 1.25, ctx.ink(0.85))?;
                if !compact {
                    for i in 0..5 {
                        let a = i as f32 * TAU / 5.0 + spin * 2.0;
                        c.fill_circle(
                            D2D_POINT_2F {
                                x: hub.x + r * 0.63 * a.cos(),
                                y: hub.y + r * 0.63 * a.sin(),
                            },
                            r * 0.16,
                            accent,
                        )?;
                    }
                }
            }
        }
        _ => {}
    }
    Ok(())
}
