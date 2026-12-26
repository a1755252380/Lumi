//! 5 号组件：天气与环境（纯 Direct2D 分层矢量天气图标 + 太阳轨迹弧线，无系统 Emoji）。
//!
//! 材质契约联动：`ctx.is_monochrome()`（如墨水暖纸）下严禁橙粉霓虹渐变，
//! 改用高反差单色印刷细线与柔和墨色。

use lumi_core::{
    config::DesktopWidgets, desktop_layout::WidgetSizeClass, event::WeatherSnapshot,
};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal, split_vertical},
    primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card},
};

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let content = ctx.layout.content;
    let Some(w) = data.weather else {
        return draw_empty_state(ctx, content);
    };
    let now = data.local_time();

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, content, w),
        WidgetSizeClass::Banner => draw_banner(ctx, content, w),
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => draw_horizontal(ctx, content, w, now),
        WidgetSizeClass::Square => draw_square(ctx, content, w, now),
    }
}

fn draw_empty_state(ctx: &WidgetDrawCtx, content: D2D_RECT_F) -> Result<()> {
    let icon_sz = if ctx.size_class == WidgetSizeClass::Banner {
        28.0
    } else {
        34.0
    };
    if ctx.size_class == WidgetSizeClass::Banner {
        let cy = (content.top + content.bottom) * 0.5;
        draw_vector_icon(
            ctx.canvas,
            VectorIcon::PartlyCloudy,
            D2D_RECT_F {
                left: content.left + 4.0,
                top: cy - icon_sz * 0.5,
                right: content.left + 4.0 + icon_sz,
                bottom: cy + icon_sz * 0.5,
            },
            ctx.muted(),
            None,
            1.5,
        )?;
        draw_smart_text(
            ctx,
            "等待天气数据同步",
            D2D_RECT_F {
                left: content.left + icon_sz + 14.0,
                top: cy - 16.0,
                right: content.right,
                bottom: cy + 2.0,
            },
            13.0,
            true,
            1,
            ctx.ink(0.82),
        )?;
        draw_smart_text(
            ctx,
            "联网后自动更新当地实况",
            D2D_RECT_F {
                left: content.left + icon_sz + 14.0,
                top: cy + 2.0,
                right: content.right,
                bottom: cy + 18.0,
            },
            11.0,
            false,
            1,
            ctx.muted(),
        )?;
        return Ok(());
    }

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::PartlyCloudy,
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.left + icon_sz,
            bottom: content.top + icon_sz,
        },
        ctx.muted(),
        None,
        1.5,
    )?;
    draw_smart_text(
        ctx,
        "等待天气数据同步",
        D2D_RECT_F {
            left: content.left,
            top: content.top + icon_sz + 10.0,
            right: content.right,
            bottom: content.top + icon_sz + 32.0,
        },
        13.5,
        true,
        1,
        ctx.ink(0.84),
    )?;
    draw_smart_text(
        ctx,
        "离线或尚未获取定位，联网后自动刷新实况",
        D2D_RECT_F {
            left: content.left,
            top: content.top + icon_sz + 34.0,
            right: content.right,
            bottom: content.bottom,
        },
        11.5,
        false,
        2,
        ctx.muted(),
    )
}

fn weather_icon_colors(
    ctx: &WidgetDrawCtx,
) -> (
    windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    Option<windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F>,
) {
    if ctx.is_monochrome() {
        (ctx.ink(0.95), Some(ctx.muted()))
    } else {
        (ctx.accent_primary(1.0), Some(ctx.accent_warn(0.92)))
    }
}

fn draw_small(ctx: &WidgetDrawCtx, content: D2D_RECT_F, w: &WeatherSnapshot) -> Result<()> {
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let icon_sz = 32.0;

    draw_smart_text(
        ctx,
        &w.city,
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.right - icon_sz - 6.0,
            bottom: content.top + 20.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.90),
    )?;
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: content.right - icon_sz,
            top: content.top,
            right: content.right,
            bottom: content.top + icon_sz,
        },
        primary,
        secondary,
        1.65,
    )?;

    let temp_r = D2D_RECT_F {
        left: content.left,
        top: content.top + 22.0,
        right: content.right - icon_sz - 4.0,
        bottom: (content.bottom - 38.0).max(content.top + 60.0),
    };
    let temp_font = ((temp_r.bottom - temp_r.top) * 0.78).clamp(30.0, 44.0);
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas
            .label_left(&format!("{:.0}°", w.temp_c), temp_r, temp_font, ctx.ink(1.0))
    })?;

    draw_smart_text(
        ctx,
        &format!("{} · 体感 {:.0}°", w.condition, w.feels_like_c),
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - 34.0,
            right: content.right,
            bottom: content.bottom - 18.0,
        },
        11.0,
        false,
        1,
        ctx.ink(0.85),
    )?;

    draw_humidity_wind_row(
        ctx,
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - 16.0,
            right: content.right,
            bottom: content.bottom,
        },
        w,
    )
}

fn draw_banner(ctx: &WidgetDrawCtx, content: D2D_RECT_F, w: &WeatherSnapshot) -> Result<()> {
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let cols = split_horizontal(content, &[0.44, 0.56], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    let icon_sz = ((left_r.bottom - left_r.top) * 0.54).clamp(28.0, 40.0);
    let cy = (left_r.top + left_r.bottom) * 0.5;
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: left_r.left,
            top: cy - icon_sz * 0.5,
            right: left_r.left + icon_sz,
            bottom: cy + icon_sz * 0.5,
        },
        primary,
        secondary,
        1.65,
    )?;

    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &format!("{:.0}°", w.temp_c),
            D2D_RECT_F {
                left: left_r.left + icon_sz + 8.0,
                top: left_r.top,
                right: left_r.right,
                bottom: left_r.bottom,
            },
            36.0,
            ctx.ink(1.0),
        )
    })?;

    draw_smart_text(
        ctx,
        &format!("{} · {}", w.city, w.condition),
        D2D_RECT_F {
            left: right_r.left,
            top: right_r.top + 4.0,
            right: right_r.right,
            bottom: right_r.top + 24.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.95),
    )?;

    draw_smart_text(
        ctx,
        &format!("体感 {:.0}°", w.feels_like_c),
        D2D_RECT_F {
            left: right_r.left,
            top: right_r.top + 25.0,
            right: right_r.right,
            bottom: right_r.bottom - 20.0,
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )?;

    draw_humidity_wind_row(
        ctx,
        D2D_RECT_F {
            left: right_r.left,
            top: right_r.bottom - 18.0,
            right: right_r.right,
            bottom: right_r.bottom - 2.0,
        },
        w,
    )
}

fn draw_horizontal(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    let cols = split_horizontal(content, &[0.52, 0.48], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let icon_sz = if ctx.size_class == WidgetSizeClass::Wide {
        48.0
    } else {
        40.0
    };

    draw_smart_text(
        ctx,
        &format!("{} · {}", w.city, w.condition),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top,
            right: left_r.right - icon_sz - 6.0,
            bottom: left_r.top + 22.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.94),
    )?;
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: left_r.right - icon_sz,
            top: left_r.top,
            right: left_r.right,
            bottom: left_r.top + icon_sz,
        },
        primary,
        secondary,
        1.7,
    )?;

    let temp_r = D2D_RECT_F {
        left: left_r.left,
        top: left_r.top + 22.0,
        right: left_r.right - icon_sz - 6.0,
        bottom: (left_r.bottom - 38.0).max(left_r.top + 64.0),
    };
    let temp_font = if ctx.size_class == WidgetSizeClass::Wide {
        52.0
    } else {
        44.0
    };
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas
            .label_left(&format!("{:.0}°", w.temp_c), temp_r, temp_font, ctx.ink(1.0))
    })?;

    draw_smart_text(
        ctx,
        &format!("体感 {:.0}°", w.feels_like_c),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.bottom - 36.0,
            right: left_r.right,
            bottom: left_r.bottom - 18.0,
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )?;

    draw_humidity_wind_row(
        ctx,
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.bottom - 16.0,
            right: left_r.right,
            bottom: left_r.bottom,
        },
        w,
    )?;

    // 右侧：日出日落太阳轨迹卡片
    draw_sun_card(ctx, right_r, w, now)
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    let rows = split_vertical(content, &[0.40, 0.60], ctx.layout.gap);
    let (top_r, rest_r) = (rows[0], rows[1]);
    let sub_rows = split_vertical(rest_r, &[0.42, 0.58], ctx.layout.gap);
    let (metrics_r, sun_r) = (sub_rows[0], sub_rows[1]);

    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let icon_sz = 54.0;

    draw_smart_text(
        ctx,
        &w.city,
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.top,
            right: top_r.right - icon_sz - 10.0,
            bottom: top_r.top + 22.0,
        },
        14.0,
        true,
        1,
        ctx.ink(0.95),
    )?;
    draw_smart_text(
        ctx,
        &w.condition,
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.top + 22.0,
            right: top_r.right - icon_sz - 10.0,
            bottom: top_r.top + 40.0,
        },
        12.0,
        false,
        1,
        ctx.muted(),
    )?;
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: top_r.right - icon_sz,
            top: top_r.top + 4.0,
            right: top_r.right,
            bottom: top_r.top + 4.0 + icon_sz,
        },
        primary,
        secondary,
        1.8,
    )?;

    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &format!("{:.0}°", w.temp_c),
            D2D_RECT_F {
                left: top_r.left,
                top: top_r.top + 42.0,
                right: top_r.right,
                bottom: top_r.bottom,
            },
            54.0,
            ctx.ink(1.0),
        )
    })?;

    // 中部：三栏结构化环境指标（体感 / 湿度 / 风速）
    let cells = grid_cells(metrics_r, 3, 1, 8.0, 0.0);
    if cells.len() == 3 {
        draw_metric_tile(
            ctx,
            cells[0],
            None,
            "体感",
            &format!("{:.0}°", w.feels_like_c),
        )?;
        draw_metric_tile(
            ctx,
            cells[1],
            Some(VectorIcon::Droplet),
            "湿度",
            &format!("{}%", w.humidity),
        )?;
        draw_metric_tile(
            ctx,
            cells[2],
            Some(VectorIcon::Wind),
            "风速",
            &format!("{:.0} km/h", w.wind_speed_kmh),
        )?;
    }

    // 底部：日出日落太阳轨迹卡片
    draw_sun_card(ctx, sun_r, w, now)
}

fn draw_metric_tile(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    icon: Option<VectorIcon>,
    label: &str,
    value: &str,
) -> Result<()> {
    draw_sub_card(ctx, rect, ctx.concentric_radius_for(rect))?;
    let pad = 8.0;
    let label_left = if let Some(ic) = icon {
        draw_vector_icon(
            ctx.canvas,
            ic,
            D2D_RECT_F {
                left: rect.left + pad,
                top: rect.top + pad + 1.0,
                right: rect.left + pad + 12.0,
                bottom: rect.top + pad + 13.0,
            },
            ctx.muted(),
            None,
            1.35,
        )?;
        rect.left + pad + 16.0
    } else {
        rect.left + pad
    };

    draw_smart_text(
        ctx,
        label,
        D2D_RECT_F {
            left: label_left,
            top: rect.top + pad,
            right: rect.right - pad,
            bottom: rect.top + pad + 16.0,
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )?;

    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            value,
            D2D_RECT_F {
                left: rect.left + pad,
                top: rect.top + pad + 18.0,
                right: rect.right - pad,
                bottom: rect.bottom - pad,
            },
            15.0,
            ctx.ink(0.95),
        )
    })
}

fn draw_humidity_wind_row(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    w: &WeatherSnapshot,
) -> Result<()> {
    let mid = (rect.left + rect.right) * 0.5;
    let icon_sz = 11.5;
    let cy = (rect.top + rect.bottom) * 0.5;

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Droplet,
        D2D_RECT_F {
            left: rect.left,
            top: cy - icon_sz * 0.5,
            right: rect.left + icon_sz,
            bottom: cy + icon_sz * 0.5,
        },
        ctx.muted(),
        None,
        1.35,
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left_regular(
            &format!("{}%", w.humidity),
            D2D_RECT_F {
                left: rect.left + icon_sz + 3.0,
                top: rect.top,
                right: mid - 4.0,
                bottom: rect.bottom,
            },
            11.0,
            ctx.muted(),
        )
    })?;

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Wind,
        D2D_RECT_F {
            left: mid,
            top: cy - icon_sz * 0.5,
            right: mid + icon_sz,
            bottom: cy + icon_sz * 0.5,
        },
        ctx.muted(),
        None,
        1.35,
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left_regular(
            &format!("{:.0} km/h", w.wind_speed_kmh),
            D2D_RECT_F {
                left: mid + icon_sz + 3.0,
                top: rect.top,
                right: rect.right,
                bottom: rect.bottom,
            },
            11.0,
            ctx.muted(),
        )
    })
}

fn draw_sun_card(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    if rect.right - rect.left < 60.0 || rect.bottom - rect.top < 48.0 {
        return Ok(());
    }
    draw_sub_card(ctx, rect, ctx.concentric_radius_for(rect))?;

    let pad_x = 12.0;
    let pad_y = 9.0;
    let sunrise_txt = if w.sunrise.trim().is_empty() {
        "06:00"
    } else {
        w.sunrise.trim()
    };
    let sunset_txt = if w.sunset.trim().is_empty() {
        "18:30"
    } else {
        w.sunset.trim()
    };

    // 底部日出 / 日落时间与矢量图标
    let foot_h = 18.0;
    let foot_top = rect.bottom - pad_y - foot_h;
    let icon_sz = 12.0;
    let icon_y = foot_top + (foot_h - icon_sz) * 0.5;
    let sun_icon_col = if ctx.is_monochrome() {
        ctx.ink(0.85)
    } else {
        ctx.accent_warn(0.95)
    };

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Sunrise,
        D2D_RECT_F {
            left: rect.left + pad_x,
            top: icon_y,
            right: rect.left + pad_x + icon_sz,
            bottom: icon_y + icon_sz,
        },
        sun_icon_col,
        None,
        1.35,
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left_regular(
            sunrise_txt,
            D2D_RECT_F {
                left: rect.left + pad_x + icon_sz + 4.0,
                top: foot_top,
                right: (rect.left + rect.right) * 0.5,
                bottom: foot_top + foot_h,
            },
            11.0,
            ctx.ink(0.88),
        )
    })?;

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Sunset,
        D2D_RECT_F {
            left: rect.right - pad_x - icon_sz,
            top: icon_y,
            right: rect.right - pad_x,
            bottom: icon_y + icon_sz,
        },
        sun_icon_col,
        None,
        1.35,
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_right(
            sunset_txt,
            D2D_RECT_F {
                left: (rect.left + rect.right) * 0.5,
                top: foot_top,
                right: rect.right - pad_x - icon_sz - 4.0,
                bottom: foot_top + foot_h,
            },
            11.0,
            ctx.ink(0.88),
        )
    })?;

    // 精致太阳轨迹弧线（暖纸模式下纯单色印刷细线，严禁橙粉渐变）
    let arc_left = rect.left + pad_x + 4.0;
    let arc_right = rect.right - pad_x - 4.0;
    let horizon_y = foot_top - 8.0;
    let arc_top = rect.top + pad_y + 8.0;
    let arc_h = (horizon_y - arc_top).max(12.0);
    let arc_w = (arc_right - arc_left).max(20.0);

    // 地平线细线
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: arc_left,
            y: horizon_y,
        },
        D2D_POINT_2F {
            x: arc_right,
            y: horizon_y,
        },
        if w.is_night { 1.0 } else { 0.85 },
        ctx.ink(if w.is_night {
            0.28
        } else {
            ctx.theme.hairline_alpha.max(0.18)
        }),
    )?;

    let steps = 28usize;
    let mut full_pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let x = arc_left + arc_w * t;
        let y = horizon_y - (t * std::f32::consts::PI).sin() * arc_h;
        full_pts.push((x, y));
    }
    let track_width = if w.is_night { 1.5 } else { 1.4 };
    let track_alpha = if w.is_night {
        if ctx.is_monochrome() { 0.42 } else { 0.40 }
    } else if ctx.is_monochrome() {
        0.28
    } else {
        0.24
    };
    ctx.canvas
        .stroke_polyline(&full_pts, track_width, ctx.ink(track_alpha))?;

    let progress = solar_progress(sunrise_txt, sunset_txt, now);
    let active_steps = ((steps as f32 * progress).round() as usize).clamp(1, steps);
    let active_color = if ctx.is_monochrome() {
        ctx.ink(0.86)
    } else {
        ctx.accent_warn(0.95)
    };
    if active_steps >= 1 && !w.is_night {
        ctx.canvas
            .stroke_polyline(&full_pts[..=active_steps], 2.0, active_color)?;
    }

    let sun_x = arc_left + arc_w * progress;
    let sun_y = horizon_y - (progress * std::f32::consts::PI).sin() * arc_h;
    if w.is_night && !ctx.is_monochrome() {
        ctx.canvas.radial_ellipse(
            D2D_POINT_2F { x: sun_x, y: sun_y },
            6.5,
            6.5,
            ctx.ink(0.22),
            ctx.ink(0.0),
        )?;
    }
    ctx.canvas.fill_circle(
        D2D_POINT_2F { x: sun_x, y: sun_y },
        if w.is_night { 3.6 } else { 4.0 },
        if w.is_night {
            ctx.ink(0.88)
        } else {
            active_color
        },
    )?;

    Ok(())
}

fn parse_hhmm_minutes(s: &str) -> Option<f32> {
    let mut parts = s.trim().split(':');
    let h: f32 = parts.next()?.parse().ok()?;
    let m: f32 = parts.next()?.parse().ok()?;
    if (0.0..=23.0).contains(&h) && (0.0..=59.0).contains(&m) {
        Some(h * 60.0 + m)
    } else {
        None
    }
}

fn solar_progress(sunrise: &str, sunset: &str, now: SYSTEMTIME) -> f32 {
    let cur = f32::from(now.wHour) * 60.0 + f32::from(now.wMinute);
    let sr = parse_hhmm_minutes(sunrise).unwrap_or(360.0);
    let ss = parse_hhmm_minutes(sunset).unwrap_or(1110.0);
    if ss <= sr {
        return 0.5;
    }
    ((cur - sr) / (ss - sr)).clamp(0.0, 1.0)
}
