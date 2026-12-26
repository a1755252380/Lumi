//! 0 号组件：艺术时钟（支持 `minimal_poster` / `mechanical_flip` / `swiss_analog` / `editorial_serif`）。

use std::f32::consts::TAU;

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F},
            D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

use crate::{
    surface::ChartMode,
    widgets::{
        Data, lunar_footer_text,
        primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card},
        rgba, upcoming_festival_badge,
    },
};

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let now = data.local_time();
    match ctx.style_variant {
        "mechanical_flip" => draw_mechanical_flip(ctx, cfg, now),
        "swiss_analog" => draw_swiss_analog(ctx, cfg, now),
        "editorial_serif" => draw_editorial_serif(ctx, cfg, now),
        _ => draw_minimal_poster(ctx, cfg, now),
    }
}

fn weekday_cn(dow: u16) -> &'static str {
    match dow {
        0 => "星期日",
        1 => "星期一",
        2 => "星期二",
        3 => "星期三",
        4 => "星期四",
        5 => "星期五",
        _ => "星期六",
    }
}

fn weekday_short_cn(dow: u16) -> &'static str {
    match dow {
        0 => "周日",
        1 => "周一",
        2 => "周二",
        3 => "周三",
        4 => "周四",
        5 => "周五",
        _ => "周六",
    }
}

fn format_date(now: SYSTEMTIME, compact: bool) -> String {
    if compact {
        format!("{}月{}日 {}", now.wMonth, now.wDay, weekday_short_cn(now.wDayOfWeek))
    } else {
        format!("{}月{}日 · {}", now.wMonth, now.wDay, weekday_cn(now.wDayOfWeek))
    }
}

fn draw_minimal_poster(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, now: SYSTEMTIME) -> Result<()> {
    let content = ctx.layout.content;
    let cw = (content.right - content.left).max(1.0);
    let ch = (content.bottom - content.top).max(1.0);
    let hhmm = format!("{:02}:{:02}", now.wHour, now.wMinute);
    let sec_str = format!("{:02}", now.wSecond);

    if ctx.size_class == WidgetSizeClass::Banner {
        // Banner：左侧大字时间，右侧日期与农历
        let left_ratio = if cfg.clock_show_date {
            if cfg.clock_show_seconds { 0.64 } else { 0.56 }
        } else {
            1.0
        };
        let split_x = content.left + cw * left_ratio;
        let time_r = D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: split_x,
            bottom: content.bottom,
        };
        let time_w = (time_r.right - time_r.left).max(1.0);
        let time_sz = if cfg.clock_show_seconds {
            (ch * 0.44).min(time_w * 0.19).clamp(18.0, 32.0)
        } else {
            (ch * 0.60).min(time_w * 0.28).clamp(24.0, 42.0)
        };
        let display = if cfg.clock_show_seconds {
            format!("{hhmm}:{sec_str}")
        } else {
            hhmm
        };
        ctx.canvas.with_font_family(Some("mono_num"), || {
            if cfg.clock_show_date {
                ctx.canvas.label_left(&display, time_r, time_sz, ctx.ink(1.0))
            } else {
                ctx.canvas.label(&display, time_r, time_sz, ctx.ink(1.0))
            }
        })?;
        if cfg.clock_show_date {
            let right_r = D2D_RECT_F {
                left: split_x + 8.0,
                top: content.top + ch * 0.16,
                right: content.right,
                bottom: content.bottom - ch * 0.14,
            };
            let date_r = D2D_RECT_F {
                bottom: right_r.top + (right_r.bottom - right_r.top) * 0.54,
                ..right_r
            };
            let lunar_r = D2D_RECT_F {
                top: date_r.bottom,
                ..right_r
            };
            ctx.canvas.label_right(
                &format_date(now, true),
                date_r,
                (ch * 0.19).clamp(11.0, 14.0),
                ctx.ink(0.88),
            )?;
            let lunar = lunar_footer_text(i32::from(now.wYear), u32::from(now.wMonth), u32::from(now.wDay));
            if !lunar.is_empty() {
                ctx.canvas.label_right(
                    &lunar,
                    lunar_r,
                    (ch * 0.155).clamp(10.0, 12.0),
                    ctx.muted(),
                )?;
            }
        }
        return Ok(());
    }

    let show_lunar = matches!(ctx.size_class, WidgetSizeClass::Square | WidgetSizeClass::Wide);
    let footer_h = if cfg.clock_show_date {
        if show_lunar { 40.0 } else { 22.0 }
    } else {
        0.0
    };
    let time_area_h = (ch - footer_h).max(32.0);
    let time_r = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.right,
        bottom: content.top + time_area_h,
    };

    let base_sz = match ctx.size_class {
        WidgetSizeClass::Small => (cw * 0.29).min(time_area_h * 0.52).clamp(28.0, 46.0),
        WidgetSizeClass::Medium => (cw * 0.21).min(time_area_h * 0.62).clamp(36.0, 62.0),
        WidgetSizeClass::Square => (cw * 0.24).min(time_area_h * 0.34).clamp(44.0, 76.0),
        WidgetSizeClass::Wide => (cw * 0.17).min(time_area_h * 0.60).clamp(48.0, 82.0),
        WidgetSizeClass::Banner => 36.0,
    };

    if cfg.clock_show_seconds && ctx.size_class == WidgetSizeClass::Small {
        // Small 下主时间 + 下方克制秒数徽标，避免 8 字符横向挤爆
        let main_r = D2D_RECT_F {
            left: time_r.left,
            top: time_r.top + time_area_h * 0.08,
            right: time_r.right,
            bottom: time_r.top + time_area_h * 0.68,
        };
        let sec_r = D2D_RECT_F {
            left: time_r.left,
            top: main_r.bottom - 2.0,
            right: time_r.right,
            bottom: time_r.bottom,
        };
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(&hhmm, main_r, base_sz, ctx.ink(1.0))?;
            ctx.canvas
                .label_regular(&format!(":{sec_str}"), sec_r, (base_sz * 0.34).clamp(11.0, 16.0), ctx.muted())
        })?;
    } else {
        let display = if cfg.clock_show_seconds {
            format!("{hhmm}:{sec_str}")
        } else {
            hhmm
        };
        let adj_sz = if cfg.clock_show_seconds {
            base_sz * 0.78
        } else {
            base_sz
        };
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(&display, time_r, adj_sz, ctx.ink(1.0))
        })?;
    }

    if cfg.clock_show_date {
        let date_str = format_date(now, ctx.size_class == WidgetSizeClass::Small);
        let date_r = D2D_RECT_F {
            left: content.left,
            top: content.bottom - footer_h,
            right: content.right,
            bottom: content.bottom - if show_lunar { 18.0 } else { 0.0 },
        };
        ctx.canvas.label_regular(
            &date_str,
            date_r,
            if ctx.size_class == WidgetSizeClass::Small { 11.5 } else { 13.0 },
            ctx.ink(0.76),
        )?;
        if show_lunar {
            let lunar = lunar_footer_text(i32::from(now.wYear), u32::from(now.wMonth), u32::from(now.wDay));
            if !lunar.is_empty() {
                let lunar_r = D2D_RECT_F {
                    left: content.left,
                    top: content.bottom - 18.0,
                    right: content.right,
                    bottom: content.bottom,
                };
                ctx.canvas.label_regular(&lunar, lunar_r, 11.5, ctx.muted())?;
            }
        }
    }

    Ok(())
}

fn draw_mechanical_flip(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, now: SYSTEMTIME) -> Result<()> {
    let content = ctx.layout.content;
    let cw = (content.right - content.left).max(1.0);
    let ch = (content.bottom - content.top).max(1.0);
    let gap = ctx.layout.gap.clamp(6.0, 12.0);

    let show_sec_tile = cfg.clock_show_seconds
        && matches!(ctx.size_class, WidgetSizeClass::Medium | WidgetSizeClass::Wide);
    let footer_h = if cfg.clock_show_date && ctx.size_class != WidgetSizeClass::Banner {
        22.0
    } else {
        0.0
    };

    let avail_h = (ch - footer_h).max(40.0);
    let (tiles_area, banner_date_area) = if ctx.size_class == WidgetSizeClass::Banner && cfg.clock_show_date {
        let split = content.left + cw * 0.62;
        (
            D2D_RECT_F {
                right: split - 6.0,
                ..content
            },
            Some(D2D_RECT_F {
                left: split + 2.0,
                ..content
            }),
        )
    } else {
        (
            D2D_RECT_F {
                bottom: content.bottom - footer_h,
                ..content
            },
            None,
        )
    };

    let tw = (tiles_area.right - tiles_area.left).max(1.0);
    let th = (tiles_area.bottom - tiles_area.top).max(1.0);
    let tile_count = if show_sec_tile { 3 } else { 2 };
    let max_tile_w = (tw - gap * (tile_count as f32 - 1.0)) / tile_count as f32;
    let tile_h = avail_h.min(th).min(max_tile_w * 1.18).max(36.0);
    let tile_w = max_tile_w.min(tile_h * 1.08);
    let total_w = tile_w * tile_count as f32 + gap * (tile_count as f32 - 1.0);
    let start_x = tiles_area.left + (tw - total_w) * 0.5;
    let top_y = tiles_area.top + (th - tile_h) * 0.5;

    let values: Vec<String> = if show_sec_tile {
        vec![
            format!("{:02}", now.wHour),
            format!("{:02}", now.wMinute),
            format!("{:02}", now.wSecond),
        ]
    } else {
        vec![format!("{:02}", now.wHour), format!("{:02}", now.wMinute)]
    };

    let font_sz = (tile_h * 0.56).clamp(22.0, 64.0);
    let upper_shade = if ctx.is_monochrome() {
        ctx.ink(0.03)
    } else if ctx.light {
        rgba([255, 255, 255], 0.16)
    } else {
        rgba([255, 255, 255], 0.045)
    };
    let lower_shade = if ctx.is_monochrome() {
        ctx.ink(0.06)
    } else if ctx.light {
        rgba([0, 0, 0], 0.045)
    } else {
        rgba([0, 0, 0], 0.16)
    };
    let seam_color = if ctx.light {
        ctx.ink(0.22)
    } else {
        rgba([0, 0, 0], 0.52)
    };

    for (idx, val) in values.iter().enumerate() {
        let x0 = start_x + idx as f32 * (tile_w + gap);
        let tile = D2D_RECT_F {
            left: x0,
            top: top_y,
            right: x0 + tile_w,
            bottom: top_y + tile_h,
        };
        let r = ctx.concentric_radius_for(tile).clamp(6.0, 14.0);
        draw_sub_card(ctx, tile, r)?;

        let mid_y = top_y + tile_h * 0.5;
        // 上下半页微妙明暗差
        let top_half = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                bottom: mid_y,
                ..tile
            },
            radiusX: r,
            radiusY: r,
        };
        let bot_half = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                top: mid_y,
                ..tile
            },
            radiusX: r,
            radiusY: r,
        };
        ctx.canvas.solid_round_rect(top_half, upper_shade)?;
        ctx.canvas.solid_round_rect(bot_half, lower_shade)?;

        // 数字
        let is_sec = idx == 2;
        let digit_color = if is_sec { ctx.ink(0.76) } else { ctx.ink(0.98) };
        let digit_sz = if is_sec { font_sz * 0.86 } else { font_sz };
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(val, tile, digit_sz, digit_color)
        })?;

        // 机械中缝折痕 + 顶部微反光
        ctx.canvas.stroke_line(
            D2D_POINT_2F { x: tile.left + 2.0, y: mid_y },
            D2D_POINT_2F { x: tile.right - 2.0, y: mid_y },
            1.2,
            seam_color,
        )?;
        ctx.canvas.stroke_line(
            D2D_POINT_2F { x: tile.left + 4.0, y: mid_y + 1.2 },
            D2D_POINT_2F { x: tile.right - 4.0, y: mid_y + 1.2 },
            0.7,
            ctx.hairline(),
        )?;

        // 左右机械铰链刻槽
        let hinge_w = 2.6;
        let hinge_h = (tile_h * 0.12).clamp(4.0, 8.0);
        for hx in [tile.left + 1.0, tile.right - hinge_w - 1.0] {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: hx,
                        top: mid_y - hinge_h * 0.5,
                        right: hx + hinge_w,
                        bottom: mid_y + hinge_h * 0.5,
                    },
                    radiusX: 1.0,
                    radiusY: 1.0,
                },
                seam_color,
            )?;
        }
    }

    if let Some(date_area) = banner_date_area {
        let date_str = format_date(now, true);
        let sub = if cfg.clock_show_seconds {
            format!(":{:02} · {date_str}", now.wSecond)
        } else {
            date_str
        };
        ctx.canvas.label_right(&sub, date_area, 12.0, ctx.muted())?;
    } else if cfg.clock_show_date {
        let mut date_str = format_date(now, ctx.size_class == WidgetSizeClass::Small);
        if cfg.clock_show_seconds && !show_sec_tile {
            date_str = format!("{date_str} · {:02}s", now.wSecond);
        }
        let date_r = D2D_RECT_F {
            left: content.left,
            top: content.bottom - 20.0,
            right: content.right,
            bottom: content.bottom,
        };
        ctx.canvas.label_regular(&date_str, date_r, 12.0, ctx.muted())?;
    }

    Ok(())
}

fn draw_swiss_analog(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, now: SYSTEMTIME) -> Result<()> {
    let content = ctx.layout.content;
    let cw = (content.right - content.left).max(1.0);
    let ch = (content.bottom - content.top).max(1.0);

    match ctx.size_class {
        WidgetSizeClass::Small => {
            let footer_h = if cfg.clock_show_date { 18.0 } else { 0.0 };
            let dial_h = (ch - footer_h).max(40.0);
            let radius = (cw.min(dial_h) * 0.46).max(20.0);
            let center = D2D_POINT_2F {
                x: (content.left + content.right) * 0.5,
                y: content.top + dial_h * 0.5,
            };
            draw_analog_dial(ctx, center, radius, now, cfg.clock_show_seconds)?;
            if cfg.clock_show_date {
                let date_r = D2D_RECT_F {
                    left: content.left,
                    top: content.bottom - 16.0,
                    right: content.right,
                    bottom: content.bottom,
                };
                ctx.canvas
                    .label_regular(&format_date(now, true), date_r, 11.0, ctx.muted())?;
            }
        }
        WidgetSizeClass::Square => {
            let dial_h = ch * 0.68;
            let radius = (cw.min(dial_h) * 0.45).max(32.0);
            let center = D2D_POINT_2F {
                x: (content.left + content.right) * 0.5,
                y: content.top + dial_h * 0.5,
            };
            draw_analog_dial(ctx, center, radius, now, cfg.clock_show_seconds)?;

            let info_top = content.top + dial_h + 4.0;
            let hhmm = if cfg.clock_show_seconds {
                format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
            } else {
                format!("{:02}:{:02}", now.wHour, now.wMinute)
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(
                    &hhmm,
                    D2D_RECT_F {
                        left: content.left,
                        top: info_top,
                        right: content.right,
                        bottom: info_top + 28.0,
                    },
                    22.0,
                    ctx.ink(0.96),
                )
            })?;
            if cfg.clock_show_date {
                let lunar = lunar_footer_text(i32::from(now.wYear), u32::from(now.wMonth), u32::from(now.wDay));
                let meta = if lunar.is_empty() {
                    format_date(now, false)
                } else {
                    format!("{} · {lunar}", format_date(now, true))
                };
                ctx.canvas.label_regular(
                    &meta,
                    D2D_RECT_F {
                        left: content.left,
                        top: info_top + 30.0,
                        right: content.right,
                        bottom: content.bottom,
                    },
                    11.5,
                    ctx.muted(),
                )?;
            }
        }
        WidgetSizeClass::Banner | WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            // 左侧瑞士表盘，右侧数字时间 + 日期/农历
            let dial_d = ch.min(cw * 0.42).max(44.0);
            let radius = dial_d * 0.47;
            let center = D2D_POINT_2F {
                x: content.left + dial_d * 0.5 + 2.0,
                y: (content.top + content.bottom) * 0.5,
            };
            draw_analog_dial(ctx, center, radius, now, cfg.clock_show_seconds)?;

            let right_left = content.left + dial_d + ctx.layout.gap.max(12.0);
            let right_r = D2D_RECT_F {
                left: right_left,
                top: content.top,
                right: content.right,
                bottom: content.bottom,
            };
            let hhmm = if cfg.clock_show_seconds {
                format!("{:02}:{:02}:{:02}", now.wHour, now.wMinute, now.wSecond)
            } else {
                format!("{:02}:{:02}", now.wHour, now.wMinute)
            };
            let time_sz = match ctx.size_class {
                WidgetSizeClass::Banner => (ch * 0.42).clamp(20.0, 30.0),
                WidgetSizeClass::Wide => (ch * 0.34).clamp(32.0, 48.0),
                _ => (ch * 0.32).clamp(24.0, 38.0),
            };
            let time_bot = if cfg.clock_show_date {
                right_r.top + ch * 0.58
            } else {
                right_r.bottom
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_left(
                    &hhmm,
                    D2D_RECT_F {
                        bottom: time_bot,
                        ..right_r
                    },
                    time_sz,
                    ctx.ink(0.98),
                )
            })?;
            if cfg.clock_show_date {
                let date_r = D2D_RECT_F {
                    left: right_r.left,
                    top: time_bot,
                    right: right_r.right,
                    bottom: time_bot + 20.0,
                };
                draw_smart_text(
                    ctx,
                    &format_date(now, ctx.size_class == WidgetSizeClass::Banner),
                    date_r,
                    12.5,
                    false,
                    1,
                    ctx.ink(0.80),
                )?;
                if ctx.size_class != WidgetSizeClass::Banner {
                    let lunar = lunar_footer_text(
                        i32::from(now.wYear),
                        u32::from(now.wMonth),
                        u32::from(now.wDay),
                    );
                    if !lunar.is_empty() {
                        draw_smart_text(
                            ctx,
                            &lunar,
                            D2D_RECT_F {
                                left: right_r.left,
                                top: date_r.bottom + 2.0,
                                right: right_r.right,
                                bottom: right_r.bottom,
                            },
                            11.5,
                            false,
                            1,
                            ctx.muted(),
                        )?;
                    }
                }
            }
        }
    }
    Ok(())
}

fn draw_analog_dial(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    now: SYSTEMTIME,
    show_seconds: bool,
) -> Result<()> {
    // 外圈轨道
    ctx.canvas.stroke_circle(center, radius, 1.2, ctx.hairline())?;
    if ctx.theme.chart_mode == ChartMode::CncPrecision {
        ctx.canvas
            .stroke_circle(center, radius - 3.0, 0.7, ctx.ink(0.14))?;
    }

    // 12 个小时刻度
    for i in 0..12 {
        let angle = (i as f32 / 12.0) * TAU - TAU * 0.25;
        let is_cardinal = i % 3 == 0;
        let outer_r = radius - 3.5;
        let inner_r = if is_cardinal {
            radius - (radius * 0.20).clamp(6.0, 13.0)
        } else {
            radius - (radius * 0.12).clamp(3.5, 8.0)
        };
        let p0 = D2D_POINT_2F {
            x: center.x + angle.cos() * inner_r,
            y: center.y + angle.sin() * inner_r,
        };
        let p1 = D2D_POINT_2F {
            x: center.x + angle.cos() * outer_r,
            y: center.y + angle.sin() * outer_r,
        };
        ctx.canvas.stroke_line(
            p0,
            p1,
            if is_cardinal { 2.0 } else { 1.1 },
            if is_cardinal { ctx.ink(0.85) } else { ctx.ink(0.42) },
        )?;
    }

    let sec = f32::from(now.wSecond);
    let min = f32::from(now.wMinute) + sec / 60.0;
    let hour = f32::from(now.wHour % 12) + min / 60.0;

    let hour_a = (hour / 12.0) * TAU - TAU * 0.25;
    let min_a = (min / 60.0) * TAU - TAU * 0.25;
    let sec_a = (sec / 60.0) * TAU - TAU * 0.25;

    // 时针
    ctx.canvas.stroke_line(
        center,
        D2D_POINT_2F {
            x: center.x + hour_a.cos() * (radius * 0.50),
            y: center.y + hour_a.sin() * (radius * 0.50),
        },
        (radius * 0.065).clamp(2.2, 3.8),
        ctx.ink(0.96),
    )?;

    // 分针
    ctx.canvas.stroke_line(
        center,
        D2D_POINT_2F {
            x: center.x + min_a.cos() * (radius * 0.74),
            y: center.y + min_a.sin() * (radius * 0.74),
        },
        (radius * 0.045).clamp(1.6, 2.6),
        ctx.ink(0.90),
    )?;

    // 秒针（瑞士铁路风格配重尾）
    if show_seconds {
        let sec_color = if ctx.is_monochrome() {
            ctx.ink(0.80)
        } else {
            ctx.accent_warn(0.95)
        };
        let tail = D2D_POINT_2F {
            x: center.x - sec_a.cos() * (radius * 0.18),
            y: center.y - sec_a.sin() * (radius * 0.18),
        };
        let tip = D2D_POINT_2F {
            x: center.x + sec_a.cos() * (radius * 0.80),
            y: center.y + sec_a.sin() * (radius * 0.80),
        };
        ctx.canvas.stroke_line(tail, tip, 1.15, sec_color)?;
    }

    // 中心轴钉
    ctx.canvas.fill_circle(center, (radius * 0.075).clamp(2.4, 4.2), ctx.ink(0.96))?;
    if !ctx.is_monochrome() {
        ctx.canvas
            .fill_circle(center, (radius * 0.035).clamp(1.2, 2.0), ctx.accent_warn(0.95))?;
    }
    Ok(())
}

fn draw_editorial_serif(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, now: SYSTEMTIME) -> Result<()> {
    let content = ctx.layout.content;
    let cw = (content.right - content.left).max(1.0);
    let ch = (content.bottom - content.top).max(1.0);
    let hhmm = format!("{:02}:{:02}", now.wHour, now.wMinute);
    let display = if cfg.clock_show_seconds && ctx.size_class != WidgetSizeClass::Small {
        format!("{hhmm}:{:02}", now.wSecond)
    } else {
        hhmm
    };

    let footer_h = if cfg.clock_show_date {
        match ctx.size_class {
            WidgetSizeClass::Banner => 22.0,
            WidgetSizeClass::Small => 26.0,
            _ => 34.0,
        }
    } else {
        0.0
    };
    let time_h = (ch - footer_h - if cfg.clock_show_date { 8.0 } else { 0.0 }).max(32.0);
    let time_r = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.right,
        bottom: content.top + time_h,
    };

    let mut font_sz = match ctx.size_class {
        WidgetSizeClass::Small => (cw * 0.30).min(time_h * 0.56).clamp(28.0, 44.0),
        WidgetSizeClass::Banner => (ch * 0.52).clamp(24.0, 38.0),
        WidgetSizeClass::Medium => (cw * 0.21).min(time_h * 0.66).clamp(36.0, 62.0),
        WidgetSizeClass::Square => (cw * 0.25).min(time_h * 0.36).clamp(44.0, 76.0),
        WidgetSizeClass::Wide => (cw * 0.17).min(time_h * 0.64).clamp(46.0, 80.0),
    };
    if cfg.clock_show_seconds && ctx.size_class != WidgetSizeClass::Small {
        font_sz *= 0.80;
    }

    if cfg.clock_show_seconds && ctx.size_class == WidgetSizeClass::Small {
        let main_r = D2D_RECT_F {
            left: time_r.left,
            top: time_r.top + time_h * 0.06,
            right: time_r.right,
            bottom: time_r.top + time_h * 0.70,
        };
        let sec_r = D2D_RECT_F {
            left: time_r.left,
            top: main_r.bottom - 2.0,
            right: time_r.right,
            bottom: time_r.bottom,
        };
        ctx.canvas.with_font_family(Some("editorial_serif"), || {
            ctx.canvas.label(&display, main_r, font_sz, ctx.ink(0.98))?;
            ctx.canvas.label_regular(
                &format!(":{:02}", now.wSecond),
                sec_r,
                (font_sz * 0.34).clamp(11.0, 15.0),
                ctx.muted(),
            )
        })?;
    } else {
        ctx.canvas.with_font_family(Some("editorial_serif"), || {
            ctx.canvas.label(&display, time_r, font_sz, ctx.ink(0.98))
        })?;
    }

    if cfg.clock_show_date {
        let rule_y = time_r.bottom + 3.0;
        let rule_pad = (cw * 0.08).min(24.0);
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: content.left + rule_pad,
                y: rule_y,
            },
            D2D_POINT_2F {
                x: content.right - rule_pad,
                y: rule_y,
            },
            0.8,
            ctx.hairline(),
        )?;

        let lunar = lunar_footer_text(i32::from(now.wYear), u32::from(now.wMonth), u32::from(now.wDay));
        let badge = upcoming_festival_badge(i32::from(now.wYear), u32::from(now.wMonth), u32::from(now.wDay));
        let date_text = if ctx.size_class == WidgetSizeClass::Small || lunar.is_empty() {
            format_date(now, ctx.size_class == WidgetSizeClass::Small)
        } else {
            format!("{} · {lunar}", format_date(now, false))
        };

        let footer_r = D2D_RECT_F {
            left: content.left,
            top: rule_y + 4.0,
            right: content.right,
            bottom: content.bottom,
        };

        if !badge.is_empty() && matches!(ctx.size_class, WidgetSizeClass::Medium | WidgetSizeClass::Square | WidgetSizeClass::Wide) {
            let pill_w = (ctx.canvas.label_width(&badge, 10.5).unwrap_or(48.0) + 16.0).clamp(44.0, 120.0);
            let pill_h = 20.0;
            let pill_y = footer_r.top + ((footer_r.bottom - footer_r.top) - pill_h).max(0.0) * 0.5;
            let pill_r = D2D_RECT_F {
                left: footer_r.right - pill_w,
                top: pill_y,
                right: footer_r.right,
                bottom: pill_y + pill_h,
            };
            draw_sub_card(ctx, pill_r, pill_h * 0.5)?;
            ctx.canvas.label(&badge, pill_r, 10.5, ctx.ink(0.84))?;
            draw_smart_text(
                ctx,
                &date_text,
                D2D_RECT_F {
                    right: pill_r.left - 8.0,
                    ..footer_r
                },
                12.0,
                false,
                1,
                ctx.muted(),
            )?;
        } else {
            ctx.canvas.label_regular(&date_text, footer_r, 12.0, ctx.muted())?;
        }
    }

    Ok(())
}
