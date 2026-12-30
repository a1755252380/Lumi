//! 5 号组件：天气与环境（纯 Direct2D 分层矢量天气图标 + 太阳轨迹弧线，无系统 Emoji）。
//!
//! P5A 样式变体（通过 `resolve_known_style_variant(5, ctx.style_variant)` 安全回退）：
//! - `solar_arc`（默认）：主实况 + 太阳轨迹弧线
//! - `temp_badge`：醒目气温胶囊徽章 + 核心指标
//! - `dual_metric`：实况气温 / 体感气温双指标并列（体感缺失时优雅降级）
//! - `silhouette`：柔和天气剪影 + 杂志化排版
//!
//! 材质契约联动：`ctx.is_monochrome()`（如墨水暖纸）下严禁橙粉霓虹渐变，
//! 改用高反差单色印刷细线与柔和墨色。

use super::rect;
use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
    event::WeatherSnapshot,
};
use windows::{
    Win32::{
        Foundation::SYSTEMTIME,
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
            D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal, split_vertical},
    primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card, draw_sub_card_alpha},
};

/// 规范化天气样式变体 ID（未知值安全回退到 `solar_arc`）。
pub fn resolve_weather_style(raw: &str) -> &'static str {
    resolve_known_style_variant(5, raw)
}

/// 格式化气温字符串，负数与非有限值安全处理。
pub fn format_temp_c(temp_c: f32) -> String {
    if !temp_c.is_finite() {
        return "--°".to_string();
    }
    let rounded = temp_c.round();
    // 避免出现 "-0°"
    let display = if rounded == 0.0 { 0.0 } else { rounded };
    format!("{display:.0}°")
}

/// 有效体感气温；当体感值缺失（非有限）时优雅降级为实况气温。
pub fn effective_feels_like(w: &WeatherSnapshot) -> (f32, bool) {
    if w.feels_like_c.is_finite() {
        (w.feels_like_c, true)
    } else {
        (w.temp_c, false)
    }
}

/// 判断快照是否处于离线/过期错误状态。
pub fn is_offline_snapshot(w: &WeatherSnapshot) -> bool {
    w.error.as_deref().is_some_and(|e| !e.trim().is_empty())
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let content = ctx.layout.content;
    let Some(w) = data.weather else {
        return draw_empty_state(ctx, content);
    };
    let now = data.local_time();
    let style = resolve_weather_style(ctx.style_variant);

    match style {
        "temp_badge" => draw_temp_badge(ctx, content, w, now),
        "dual_metric" => draw_dual_metric(ctx, content, w, now),
        "silhouette" => draw_silhouette(ctx, content, w, now),
        _ => match ctx.size_class {
            WidgetSizeClass::Banner => draw_banner(ctx, content, w),
            WidgetSizeClass::Wide => draw_horizontal(ctx, content, w, now),
            _ => draw_forecast(ctx, w, now, cfg.effective_ambient(5) && ctx.hover < 0.35),
        },
    }
}

fn draw_offline_pill(ctx: &WidgetDrawCtx, rect: D2D_RECT_F) -> Result<()> {
    let h = rect.bottom - rect.top;
    let radius = (h * 0.5).clamp(5.0, 9.0);
    let fill = if ctx.is_monochrome() {
        ctx.ink(0.10)
    } else {
        ctx.accent_warn(0.16)
    };
    let text_col = if ctx.is_monochrome() {
        ctx.ink(0.86)
    } else {
        ctx.accent_warn(0.96)
    };
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        },
        fill,
    )?;
    ctx.canvas.label_regular("离线", rect, 10.0, text_col)
}

fn feels_summary_text(w: &WeatherSnapshot) -> String {
    let (feels, has_real) = effective_feels_like(w);
    if has_real {
        format!("体感 {}", format_temp_c(feels))
    } else {
        format!("实况 {}", format_temp_c(feels))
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

fn weather_icon_colors(ctx: &WidgetDrawCtx) -> (D2D1_COLOR_F, Option<D2D1_COLOR_F>) {
    if ctx.is_monochrome() {
        (ctx.ink(0.95), Some(ctx.muted()))
    } else {
        (ctx.accent_primary(1.0), Some(ctx.accent_warn(0.92)))
    }
}

fn display_city(w: &WeatherSnapshot) -> &str {
    let c = w.city.trim();
    if c.is_empty() { "当前位置" } else { c }
}

fn display_condition(w: &WeatherSnapshot) -> &str {
    let c = w.condition.trim();
    if c.is_empty() { "实况" } else { c }
}

// ============================================================================
// Style: temp_badge — 醒目气温胶囊徽章
// ============================================================================

fn draw_temp_badge(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let offline = is_offline_snapshot(w);
    let city = display_city(w);
    let cond = display_condition(w);

    match ctx.size_class {
        WidgetSizeClass::Small => {
            let head_right = if offline {
                let pr = D2D_RECT_F {
                    left: content.right - 34.0,
                    top: content.top + 1.0,
                    right: content.right,
                    bottom: content.top + 17.0,
                };
                draw_offline_pill(ctx, pr)?;
                pr.left - 4.0
            } else {
                content.right
            };
            draw_smart_text(
                ctx,
                city,
                D2D_RECT_F {
                    left: content.left,
                    top: content.top,
                    right: head_right.max(content.left + 40.0),
                    bottom: content.top + 20.0,
                },
                12.0,
                true,
                1,
                ctx.ink(0.92),
            )?;

            let badge_r = D2D_RECT_F {
                left: content.left,
                top: content.top + 28.0,
                right: content.right,
                bottom: (content.bottom - 38.0).max(content.top + 78.0),
            };
            draw_sub_card_alpha(ctx, badge_r, ctx.concentric_radius_for(badge_r).min(16.0), 0.92)?;
            let icon_sz = 28.0;
            let cy = (badge_r.top + badge_r.bottom) * 0.5;
            draw_vector_icon(
                ctx.canvas,
                icon,
                D2D_RECT_F {
                    left: badge_r.left + 10.0,
                    top: cy - icon_sz * 0.5,
                    right: badge_r.left + 10.0 + icon_sz,
                    bottom: cy + icon_sz * 0.5,
                },
                primary,
                secondary,
                1.6,
            )?;
            let temp_font = ((badge_r.bottom - badge_r.top) * 0.58).clamp(24.0, 38.0);
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_right(
                    &format_temp_c(w.temp_c),
                    D2D_RECT_F {
                        left: badge_r.left + icon_sz + 12.0,
                        top: badge_r.top,
                        right: badge_r.right - 10.0,
                        bottom: badge_r.bottom,
                    },
                    temp_font,
                    ctx.ink(1.0),
                )
            })?;

            draw_smart_text(
                ctx,
                &format!("{cond} · {}", feels_summary_text(w)),
                D2D_RECT_F {
                    left: content.left,
                    top: content.bottom - 32.0,
                    right: content.right,
                    bottom: content.bottom - 16.0,
                },
                11.0,
                false,
                1,
                ctx.ink(0.84),
            )?;
            draw_humidity_wind_row(
                ctx,
                D2D_RECT_F {
                    left: content.left,
                    top: content.bottom - 15.0,
                    right: content.right,
                    bottom: content.bottom,
                },
                w,
            )
        }
        WidgetSizeClass::Banner => {
            let cols = split_horizontal(content, &[0.46, 0.54], ctx.layout.gap);
            let (badge_r, right_r) = (cols[0], cols[1]);
            draw_sub_card_alpha(ctx, badge_r, ctx.concentric_radius_for(badge_r).min(14.0), 0.92)?;
            let icon_sz = 26.0;
            let cy = (badge_r.top + badge_r.bottom) * 0.5;
            draw_vector_icon(
                ctx.canvas,
                icon,
                D2D_RECT_F {
                    left: badge_r.left + 8.0,
                    top: cy - icon_sz * 0.5,
                    right: badge_r.left + 8.0 + icon_sz,
                    bottom: cy + icon_sz * 0.5,
                },
                primary,
                secondary,
                1.55,
            )?;
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_right(
                    &format_temp_c(w.temp_c),
                    D2D_RECT_F {
                        left: badge_r.left + icon_sz + 10.0,
                        top: badge_r.top,
                        right: badge_r.right - 8.0,
                        bottom: badge_r.bottom,
                    },
                    28.0,
                    ctx.ink(1.0),
                )
            })?;

            let head_right = if offline {
                let pr = D2D_RECT_F {
                    left: right_r.right - 34.0,
                    top: right_r.top + 3.0,
                    right: right_r.right,
                    bottom: right_r.top + 19.0,
                };
                draw_offline_pill(ctx, pr)?;
                pr.left - 4.0
            } else {
                right_r.right
            };
            draw_smart_text(
                ctx,
                city,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 2.0,
                    right: head_right.max(right_r.left + 40.0),
                    bottom: right_r.top + 22.0,
                },
                12.5,
                true,
                1,
                ctx.ink(0.95),
            )?;
            draw_smart_text(
                ctx,
                &format!("{cond} · {}", feels_summary_text(w)),
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 23.0,
                    right: right_r.right,
                    bottom: right_r.bottom - 18.0,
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
                    top: right_r.bottom - 16.0,
                    right: right_r.right,
                    bottom: right_r.bottom - 1.0,
                },
                w,
            )
        }
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            let cols = split_horizontal(content, &[0.46, 0.54], ctx.layout.gap);
            let (badge_r, right_r) = (cols[0], cols[1]);
            draw_sub_card_alpha(ctx, badge_r, ctx.concentric_radius_for(badge_r).min(16.0), 0.92)?;
            let icon_sz = if ctx.size_class == WidgetSizeClass::Wide {
                44.0
            } else {
                36.0
            };
            draw_vector_icon(
                ctx.canvas,
                icon,
                D2D_RECT_F {
                    left: badge_r.left + 12.0,
                    top: badge_r.top + 12.0,
                    right: badge_r.left + 12.0 + icon_sz,
                    bottom: badge_r.top + 12.0 + icon_sz,
                },
                primary,
                secondary,
                1.7,
            )?;
            if offline {
                draw_offline_pill(
                    ctx,
                    D2D_RECT_F {
                        left: badge_r.right - 46.0,
                        top: badge_r.top + 12.0,
                        right: badge_r.right - 12.0,
                        bottom: badge_r.top + 29.0,
                    },
                )?;
            }
            let temp_font = if ctx.size_class == WidgetSizeClass::Wide {
                50.0
            } else {
                42.0
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_left(
                    &format_temp_c(w.temp_c),
                    D2D_RECT_F {
                        left: badge_r.left + 12.0,
                        top: badge_r.top + icon_sz + 8.0,
                        right: badge_r.right - 12.0,
                        bottom: badge_r.bottom - 10.0,
                    },
                    temp_font,
                    ctx.ink(1.0),
                )
            })?;

            draw_smart_text(
                ctx,
                city,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 2.0,
                    right: right_r.right,
                    bottom: right_r.top + 22.0,
                },
                14.0,
                true,
                1,
                ctx.ink(0.96),
            )?;
            draw_smart_text(
                ctx,
                &format!("{cond} · {}", feels_summary_text(w)),
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 24.0,
                    right: right_r.right,
                    bottom: right_r.top + 42.0,
                },
                11.5,
                false,
                1,
                ctx.muted(),
            )?;
            draw_sun_card(
                ctx,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 48.0,
                    right: right_r.right,
                    bottom: right_r.bottom - 20.0,
                },
                w,
                now,
            )?;
            draw_humidity_wind_row(
                ctx,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.bottom - 16.0,
                    right: right_r.right,
                    bottom: right_r.bottom,
                },
                w,
            )
        }
        WidgetSizeClass::Square => draw_square(ctx, content, w, now),
    }
}

// ============================================================================
// Style: dual_metric — 实况气温 / 体感气温双指标并列（体感缺失优雅降级）
// ============================================================================

fn draw_dual_metric(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    let (feels, has_feels) = effective_feels_like(w);
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let offline = is_offline_snapshot(w);
    let city = display_city(w);
    let cond = display_condition(w);

    let head_h = 22.0;
    let icon_sz = 20.0;
    let offline_w = if offline { 38.0 } else { 0.0 };
    if offline {
        draw_offline_pill(
            ctx,
            D2D_RECT_F {
                left: content.right - icon_sz - offline_w,
                top: content.top + 2.0,
                right: content.right - icon_sz - 4.0,
                bottom: content.top + 19.0,
            },
        )?;
    }
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: content.right - icon_sz,
            top: content.top + 1.0,
            right: content.right,
            bottom: content.top + 1.0 + icon_sz,
        },
        primary,
        secondary,
        1.5,
    )?;
    draw_smart_text(
        ctx,
        &format!("{city} · {cond}"),
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: (content.right - icon_sz - offline_w - 6.0).max(content.left + 40.0),
            bottom: content.top + head_h,
        },
        12.0,
        true,
        1,
        ctx.ink(0.94),
    )?;

    let foot_h = if ctx.size_class == WidgetSizeClass::Square {
        92.0
    } else {
        20.0
    };
    let cards_r = D2D_RECT_F {
        left: content.left,
        top: content.top + head_h + 6.0,
        right: content.right,
        bottom: (content.bottom - foot_h - 6.0).max(content.top + head_h + 44.0),
    };
    let cols = split_horizontal(cards_r, &[1.0, 1.0], 8.0);
    let temp_font = if ctx.size_class == WidgetSizeClass::Small {
        26.0
    } else if ctx.size_class == WidgetSizeClass::Banner {
        24.0
    } else {
        38.0
    };

    // 左侧：实况气温
    let mid = (cards_r.left + cards_r.right) * 0.5;
    ctx.canvas.stroke_polyline(&[(mid, cards_r.top + 6.0), (mid, cards_r.bottom - 6.0)], 1.0, ctx.hairline())?;
    draw_smart_text(
        ctx,
        "实况",
        D2D_RECT_F {
            left: cols[0].left + 10.0,
            top: cols[0].top + 7.0,
            right: cols[0].right - 10.0,
            bottom: cols[0].top + 22.0,
        },
        10.5,
        false,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &format_temp_c(w.temp_c),
            D2D_RECT_F {
                left: cols[0].left + 10.0,
                top: cols[0].top + 20.0,
                right: cols[0].right - 8.0,
                bottom: cols[0].bottom - 6.0,
            },
            temp_font,
            ctx.ink(1.0),
        )
    })?;

    let (label, value) = if has_feels {
        ("体感", format_temp_c(feels))
    } else if let Some(day) = w.daily.first().filter(|d| d.max_c.is_finite() && d.min_c.is_finite()) {
        ("最高 / 最低", format!("{}/{}", format_temp_c(day.max_c), format_temp_c(day.min_c)))
    } else {
        ("体感", "—".to_owned())
    };
    draw_smart_text(
        ctx,
        label,
        D2D_RECT_F {
            left: cols[1].left + 10.0,
            top: cols[1].top + 7.0,
            right: cols[1].right - 10.0,
            bottom: cols[1].top + 22.0,
        },
        10.5,
        false,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &value,
            D2D_RECT_F {
                left: cols[1].left + 10.0,
                top: cols[1].top + 20.0,
                right: cols[1].right - 8.0,
                bottom: cols[1].bottom - 6.0,
            },
            if value.contains('/') { temp_font * 0.62 } else { temp_font },
            ctx.ink(if has_feels { 0.90 } else { 0.68 }),
        )
    })?;

    if ctx.size_class == WidgetSizeClass::Square {
        draw_sun_card(
            ctx,
            D2D_RECT_F {
                left: content.left,
                top: cards_r.bottom + 8.0,
                right: content.right,
                bottom: content.bottom - 22.0,
            },
            w,
            now,
        )?;
    }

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

// ============================================================================
// Style: silhouette — 柔和天气剪影 + 杂志化排版
// ============================================================================

fn draw_silhouette(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
) -> Result<()> {
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let sil_color = if ctx.is_monochrome() {
        ctx.ink(0.14)
    } else {
        ctx.accent_primary(0.22)
    };
    let sil_sec = if ctx.is_monochrome() {
        Some(ctx.ink(0.08))
    } else {
        Some(ctx.accent_warn(0.18))
    };

    let ch = content.bottom - content.top;
    let cw = content.right - content.left;
    let sil_sz = (cw.min(ch) * 0.62).clamp(52.0, 128.0);
    draw_vector_icon(
        ctx.canvas,
        icon,
        D2D_RECT_F {
            left: content.right - sil_sz + 8.0,
            top: content.top - 4.0,
            right: content.right + 8.0,
            bottom: content.top - 4.0 + sil_sz,
        },
        sil_color,
        sil_sec,
        2.2,
    )?;

    let city = display_city(w);
    let cond = display_condition(w);
    let offline = is_offline_snapshot(w);
    let head_right = if offline {
        let pr = D2D_RECT_F {
            left: content.right - 34.0,
            top: content.top + 1.0,
            right: content.right,
            bottom: content.top + 17.0,
        };
        draw_offline_pill(ctx, pr)?;
        pr.left - 6.0
    } else {
        content.right
    };

    draw_smart_text(
        ctx,
        city,
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: head_right.max(content.left + 40.0),
            bottom: content.top + 20.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.92),
    )?;

    let temp_font = match ctx.size_class {
        WidgetSizeClass::Banner => 34.0,
        WidgetSizeClass::Small => 46.0,
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => 56.0,
        WidgetSizeClass::Square => 64.0,
    };
    let bottom_reserve = if ctx.size_class == WidgetSizeClass::Square {
        104.0
    } else {
        38.0
    };
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &format_temp_c(w.temp_c),
            D2D_RECT_F {
                left: content.left,
                top: content.top + 20.0,
                right: content.right,
                bottom: (content.bottom - bottom_reserve).max(content.top + 60.0),
            },
            temp_font,
            ctx.ink(1.0),
        )
    })?;

    if ctx.size_class == WidgetSizeClass::Square {
        draw_sun_card(
            ctx,
            D2D_RECT_F {
                left: content.left,
                top: content.bottom - 98.0,
                right: content.right,
                bottom: content.bottom - 22.0,
            },
            w,
            now,
        )?;
    } else {
        draw_smart_text(
            ctx,
            &format!("{cond} · {}", feels_summary_text(w)),
            D2D_RECT_F {
                left: content.left,
                top: content.bottom - 34.0,
                right: content.right,
                bottom: content.bottom - 17.0,
            },
            11.0,
            false,
            1,
            ctx.ink(0.84),
        )?;
    }

    draw_humidity_wind_row(
        ctx,
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - 15.0,
            right: content.right,
            bottom: content.bottom,
        },
        w,
    )
}

// ============================================================================
// Style: solar_arc（默认）— 主实况 + 太阳轨迹弧线
// ============================================================================


fn draw_forecast(
    ctx: &WidgetDrawCtx,
    w: &WeatherSnapshot,
    now: SYSTEMTIME,
    quiet: bool,
) -> Result<()> {
    let c = ctx.canvas;
    let small = ctx.size_class == WidgetSizeClass::Small;
    let square = ctx.size_class == WidgetSizeClass::Square;
    let pad = if square { 20. } else { 16. };
    let offline = is_offline_snapshot(w);
    let temp = format_temp_c(w.temp_c);
    let range = w
        .daily
        .first()
        .filter(|d| d.max_c.is_finite() && d.min_c.is_finite())
        .map(|d| format!("{}/{}", format_temp_c(d.max_c), format_temp_c(d.min_c)))
        .unwrap_or_default();
    let icon = if small {
        28.
    } else if square {
        46.
    } else if quiet {
        44.
    } else {
        38.
    };
    let (fg, bg) = weather_icon_colors(ctx);
    let fg = if w.code == 0 && !w.is_night && !ctx.is_monochrome() {
        ctx.accent_warn(1.)
    } else {
        fg
    };
    draw_vector_icon(
        c,
        VectorIcon::from_weather_code(w.code, w.is_night),
        rect(
            ctx.width - pad - icon,
            if quiet && !square && !small { 62. } else { pad },
            icon,
            icon,
        ),
        if quiet { ctx.muted() } else { fg },
        if quiet { None } else { bg },
        1.6,
    )?;
    let city_w = if small {
        100.
    } else if square {
        250.
    } else {
        165.
    };
    let badge = offline && !small;
    draw_smart_text(
        ctx,
        display_city(w),
        rect(pad, pad, city_w - if badge { 52. } else { 0. }, 22.),
        if small {
            12.
        } else if square {
            15.
        } else {
            13.
        },
        true,
        1,
        ctx.ink(1.),
    )?;
    if badge {
        draw_offline_pill(ctx, rect(pad + city_w - 48., pad, 46., 21.))?;
    }
    let (y, size) = if small {
        (68., 44.)
    } else if square {
        (74., 64.)
    } else if quiet {
        (47., 54.)
    } else {
        (46., 50.)
    };
    c.with_font_family(Some("display_num"), || {
        c.label_left(
            &temp,
            rect(pad, y, if square { 166. } else { 136. }, size + 10.),
            size,
            ctx.ink(1.),
        )
    })?;
    if small {
        draw_smart_text(
            ctx,
            display_condition(w),
            rect(pad, 127., 69., 24.),
            12.,
            false,
            1,
            ctx.ink(0.88),
        )?;
        return c.label_right(
            if offline {
                "离线"
            } else if quiet {
                "静默"
            } else {
                &range
            },
            rect(86., 127., 66., 24.),
            12.,
            if offline {
                ctx.accent_warn(1.)
            } else {
                ctx.muted()
            },
        );
    }
    let slots: Vec<_> = w
        .slots
        .iter()
        .filter(|s| s.temp_c.is_finite() && !s.hour.is_empty())
        .take(4)
        .collect();
    let mut stats = Vec::new();
    if w.feels_like_c.is_finite() {
        stats.push(format!("体感 {}", format_temp_c(w.feels_like_c)));
    }
    if w.humidity <= 100 {
        stats.push(format!("湿度 {}%", w.humidity));
    }
    let wind = if w.wind_speed_kmh.is_finite() && w.wind_speed_kmh >= 0. {
        format!("风速 {:.0} km/h", w.wind_speed_kmh)
    } else {
        String::new()
    };
    let solar = matches!((parse_hhmm_minutes(&w.sunrise),parse_hhmm_minutes(&w.sunset)),(Some(a),Some(b)) if a<b);
    if !square {
        let x = pad
            + c.with_font_family(Some("display_num"), || c.label_width_semibold(&temp, size))?
                .min(133.)
            + 6.;
        draw_smart_text(
            ctx,
            display_condition(w),
            rect(x, 77., 190. - x, 24.),
            13.,
            false,
            1,
            ctx.ink(0.9),
        )?;
        if quiet {
            return c.label_left_regular(
                "静默模式 · 仅保留核心气温",
                rect(pad, 124., 220., 26.),
                12.,
                ctx.muted(),
            );
        }
        c.label_left_regular(
            &stats.join(" · "),
            rect(pad, 114., 180., 20.),
            12.,
            ctx.muted(),
        )?;
        c.label_left_regular(&wind, rect(pad, 134., 180., 20.), 12., ctx.muted())?;
        c.label_left(&range, rect(202., 22., 88., 24.), 14., ctx.ink(0.9))?;
        if slots.len() >= 2 {
            let min = slots.iter().map(|s| s.temp_c).fold(f32::INFINITY, f32::min);
            let max = slots
                .iter()
                .map(|s| s.temp_c)
                .fold(f32::NEG_INFINITY, f32::max);
            let pts: Vec<_> = slots
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    (
                        205. + 124. * i as f32 / (slots.len() - 1) as f32,
                        86. - 14. * (s.temp_c - min) / (max - min).max(1.),
                    )
                })
                .collect();
            c.fill_linear_polygon(&pts, 95., ctx.accent_primary(0.14), ctx.accent_primary(0.))?;
            c.stroke_polyline(&pts, 1.8, ctx.accent_primary(1.))?;
            for (x, y) in pts {
                c.fill_circle(D2D_POINT_2F { x, y }, 2.2, ctx.accent_primary(1.))?;
            }
        } else {
            c.label_regular("暂无逐时预报", rect(200., 68., 136., 24.), 12., ctx.muted())?;
        }
        if solar {
            c.label_regular(
                &format!("↑ {}    ↓ {}", w.sunrise, w.sunset),
                rect(198., 122., 142., 24.),
                12.,
                ctx.muted(),
            )?;
        }
        return Ok(());
    }
    let desc = if let Some(aqi) = w.aqi {
        format!("{} · AQI {aqi}", display_condition(w))
    } else {
        display_condition(w).into()
    };
    draw_smart_text(
        ctx,
        &desc,
        rect(pad, 42., 248., 22.),
        12.,
        false,
        1,
        ctx.muted(),
    )?;
    c.label_right(
        &stats.join(" · "),
        rect(180., 93., 152., 22.),
        12.,
        ctx.muted(),
    )?;
    c.label_right(&wind, rect(180., 117., 152., 22.), 12., ctx.muted())?;
    for y in [164., 263.] {
        c.stroke_polyline(&[(20., y), (332., y)], 1., ctx.hairline())?;
    }
    if solar {
        c.label_left_regular(
            &format!("日出 {}", w.sunrise),
            rect(20., 176., 120., 22.),
            12.,
            ctx.muted(),
        )?;
        c.label_right(
            &format!("日落 {}", w.sunset),
            rect(212., 176., 120., 22.),
            12.,
            ctx.muted(),
        )?;
        let t = solar_progress(&w.sunrise, &w.sunset, now);
        let arc = |u: f32| (60. + 232. * u, 237. - 76. * u * (1. - u));
        c.stroke_polyline(&[(44., 237.), (308., 237.)], 1., ctx.track())?;
        for i in (0..78).step_by(2) {
            c.stroke_polyline(
                &[arc(i as f32 / 78.), arc((i + 1) as f32 / 78.)],
                1.5,
                ctx.ink(0.24),
            )?;
        }
        let path: Vec<_> = (0..=48).map(|i| arc(t * i as f32 / 48.)).collect();
        let warm = if quiet || ctx.is_monochrome() {
            ctx.muted()
        } else {
            ctx.accent_warn(1.)
        };
        c.stroke_polyline(&path, 2., warm)?;
        let (x, y) = arc(t);
        c.fill_circle(D2D_POINT_2F { x, y }, 4.5, warm)?;
    } else {
        c.label_regular(
            "暂无日出日落数据",
            rect(20., 195., 312., 28.),
            12.,
            ctx.muted(),
        )?;
    }
    if slots.is_empty() {
        return c.label_regular("暂无逐时预报", rect(20., 285., 312., 28.), 12., ctx.muted());
    }
    let width = 312. / slots.len() as f32;
    for (i, s) in slots.iter().enumerate() {
        let x = 20. + i as f32 * width;
        c.label_regular(&s.hour, rect(x, 277., width, 22.), 12., ctx.muted())?;
        c.label(
            &format_temp_c(s.temp_c),
            rect(x, 301., width, 24.),
            14.,
            ctx.ink(1.),
        )?;
    }
    Ok(())
}

fn draw_banner(ctx: &WidgetDrawCtx, content: D2D_RECT_F, w: &WeatherSnapshot) -> Result<()> {
    let icon = VectorIcon::from_weather_code(w.code, w.is_night);
    let (primary, secondary) = weather_icon_colors(ctx);
    let cols = split_horizontal(content, &[0.44, 0.56], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);
    let offline = is_offline_snapshot(w);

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
            &format_temp_c(w.temp_c),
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

    let head_right = if offline {
        let pr = D2D_RECT_F {
            left: right_r.right - 34.0,
            top: right_r.top + 5.0,
            right: right_r.right,
            bottom: right_r.top + 21.0,
        };
        draw_offline_pill(ctx, pr)?;
        pr.left - 4.0
    } else {
        right_r.right
    };

    draw_smart_text(
        ctx,
        &format!("{} · {}", display_city(w), display_condition(w)),
        D2D_RECT_F {
            left: right_r.left,
            top: right_r.top + 4.0,
            right: head_right.max(right_r.left + 40.0),
            bottom: right_r.top + 24.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.95),
    )?;

    draw_smart_text(
        ctx,
        &feels_summary_text(w),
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
    let offline = is_offline_snapshot(w);

    draw_smart_text(
        ctx,
        &format!("{} · {}", display_city(w), display_condition(w)),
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
        ctx.canvas.label_left(&format_temp_c(w.temp_c), temp_r, temp_font, ctx.ink(1.0))
    })?;

    let feels_right = if offline {
        let pr = D2D_RECT_F {
            left: left_r.right - 36.0,
            top: left_r.bottom - 36.0,
            right: left_r.right,
            bottom: left_r.bottom - 19.0,
        };
        draw_offline_pill(ctx, pr)?;
        pr.left - 4.0
    } else {
        left_r.right
    };

    draw_smart_text(
        ctx,
        &feels_summary_text(w),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.bottom - 36.0,
            right: feels_right.max(left_r.left + 40.0),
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
    let offline = is_offline_snapshot(w);

    let city_right = if offline {
        let pr = D2D_RECT_F {
            left: top_r.right - icon_sz - 46.0,
            top: top_r.top + 2.0,
            right: top_r.right - icon_sz - 10.0,
            bottom: top_r.top + 19.0,
        };
        draw_offline_pill(ctx, pr)?;
        pr.left - 6.0
    } else {
        top_r.right - icon_sz - 10.0
    };

    draw_smart_text(
        ctx,
        display_city(w),
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.top,
            right: city_right.max(top_r.left + 40.0),
            bottom: top_r.top + 22.0,
        },
        14.0,
        true,
        1,
        ctx.ink(0.95),
    )?;
    draw_smart_text(
        ctx,
        display_condition(w),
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
            &format_temp_c(w.temp_c),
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
    let (feels, has_feels) = effective_feels_like(w);
    let cells = grid_cells(metrics_r, 3, 1, 8.0, 0.0);
    if cells.len() == 3 {
        draw_metric_tile(
            ctx,
            cells[0],
            None,
            if has_feels { "体感" } else { "实况" },
            &format_temp_c(feels),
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

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot(temp_c: f32, feels_like_c: f32, error: Option<&str>) -> WeatherSnapshot {
        WeatherSnapshot {
            city: "乌鲁木齐市·天山区高新北区".into(),
            latitude: 43.8,
            longitude: 87.6,
            temp_c,
            feels_like_c,
            condition: "小雪".into(),
            humidity: 78,
            wind_speed_kmh: 24.0,
            wind_direction_deg: 10.0,
            uv_index: 1.0,
            aqi: Some(32),
            pm2_5: Some(12.0),
            sunrise: "08:15".into(),
            sunset: "18:30".into(),
            updated_at: "12:00".into(),
            code: 71,
            is_night: false,
            slots: Vec::new(),
            daily: Vec::new(),
            error: error.map(Into::into),
        }
    }

    #[test]
    fn weather_style_resolution_falls_back_to_solar_arc() {
        assert_eq!(resolve_weather_style("solar_arc"), "solar_arc");
        assert_eq!(resolve_weather_style("temp_badge"), "temp_badge");
        assert_eq!(resolve_weather_style("dual_metric"), "dual_metric");
        assert_eq!(resolve_weather_style("silhouette"), "silhouette");
        assert_eq!(resolve_weather_style("unknown_style"), "solar_arc");
        assert_eq!(resolve_weather_style(""), "solar_arc");
    }

    #[test]
    fn format_temp_handles_negative_zero_and_nan() {
        assert_eq!(format_temp_c(-18.4), "-18°");
        assert_eq!(format_temp_c(-0.2), "0°");
        assert_eq!(format_temp_c(22.6), "23°");
        assert_eq!(format_temp_c(f32::NAN), "--°");
    }

    #[test]
    fn dual_metric_degrades_gracefully_when_feels_like_missing() {
        let valid = sample_snapshot(20.0, 18.0, None);
        assert_eq!(effective_feels_like(&valid), (18.0, true));

        let missing = sample_snapshot(-18.0, f32::NAN, None);
        assert_eq!(effective_feels_like(&missing), (-18.0, false));
    }

    #[test]
    fn offline_snapshot_detects_non_empty_error() {
        assert!(!is_offline_snapshot(&sample_snapshot(20.0, 19.0, None)));
        assert!(!is_offline_snapshot(&sample_snapshot(20.0, 19.0, Some("  "))));
        assert!(is_offline_snapshot(&sample_snapshot(
            20.0,
            19.0,
            Some("network timeout")
        )));
    }
}
