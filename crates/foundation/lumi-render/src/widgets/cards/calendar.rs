//! 4 号组件：极简日历。
//!
//! - `Small` / `Banner`：今日桌面日历撕页（大号当日数字 + 星期 + 农历与节气）。
//! - `Medium` / `Square` / `Wide`：高对齐月视图 + 翻月/回今日桌面直操 `ActionHit`
//!   （`calendar.prev_month` / `calendar.today` / `calendar.next_month`）。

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

use crate::widgets::{
    Data, civil_to_days,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal},
    lunar_footer_text,
    primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card, draw_sub_card_alpha},
    rgba, upcoming_festival_badge,
};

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

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let now = data.local_time();
    let content = ctx.layout.content;

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, content, now),
        WidgetSizeClass::Banner => draw_banner(ctx, content, now),
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            draw_split_month(ctx, content, now, data.calendar_month_offset)
        }
        WidgetSizeClass::Square => draw_square_month(ctx, content, now, data.calendar_month_offset),
    }
}

fn draw_small(ctx: &WidgetDrawCtx, content: D2D_RECT_F, now: SYSTEMTIME) -> Result<()> {
    let weekday = weekday_cn(now.wDayOfWeek);
    let head_h = 20.0;
    let accent = if ctx.is_monochrome() {
        ctx.ink(0.95)
    } else {
        ctx.accent_primary(1.0)
    };

    draw_smart_text(
        ctx,
        &format!("{}月", now.wMonth),
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.left + 58.0,
            bottom: content.top + head_h,
        },
        13.0,
        true,
        1,
        accent,
    )?;
    ctx.canvas.label_right(
        weekday,
        D2D_RECT_F {
            left: content.left + 54.0,
            top: content.top,
            right: content.right,
            bottom: content.top + head_h,
        },
        11.5,
        ctx.muted(),
    )?;

    let div_y = content.top + head_h + 3.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: content.left,
            y: div_y,
        },
        D2D_POINT_2F {
            x: content.right,
            y: div_y,
        },
        0.75,
        ctx.hairline(),
    )?;

    let foot_h = 18.0;
    let num_r = D2D_RECT_F {
        left: content.left,
        top: div_y + 2.0,
        right: content.right,
        bottom: (content.bottom - foot_h - 2.0).max(div_y + 24.0),
    };
    let num_font = ((num_r.bottom - num_r.top) * 0.78).clamp(32.0, 58.0);
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas
            .label(&now.wDay.to_string(), num_r, num_font, ctx.ink(1.0))
    })?;

    let lunar = lunar_footer_text(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    ctx.canvas.label_regular(
        &lunar,
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - foot_h,
            right: content.right,
            bottom: content.bottom,
        },
        11.0,
        ctx.muted(),
    )
}

fn draw_banner(ctx: &WidgetDrawCtx, content: D2D_RECT_F, now: SYSTEMTIME) -> Result<()> {
    let cols = split_horizontal(content, &[0.34, 0.66], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    draw_sub_card(ctx, left_r, ctx.concentric_radius_for(left_r))?;
    let day_font = ((left_r.bottom - left_r.top) * 0.62).clamp(26.0, 44.0);
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label(
            &now.wDay.to_string(),
            left_r,
            day_font,
            if ctx.is_monochrome() {
                ctx.ink(0.98)
            } else {
                ctx.accent_primary(1.0)
            },
        )
    })?;

    let mid_y = (right_r.top + right_r.bottom) * 0.5;
    draw_smart_text(
        ctx,
        &format!("{}年{}月 · {}", now.wYear, now.wMonth, weekday_cn(now.wDayOfWeek)),
        D2D_RECT_F {
            left: right_r.left,
            top: right_r.top + 6.0,
            right: right_r.right,
            bottom: mid_y + 2.0,
        },
        13.5,
        true,
        1,
        ctx.ink(0.96),
    )?;

    let lunar = lunar_footer_text(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    let festival = upcoming_festival_badge(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    let sub = if !festival.is_empty() {
        format!("{lunar} · {festival}")
    } else {
        lunar
    };
    draw_smart_text(
        ctx,
        &sub,
        D2D_RECT_F {
            left: right_r.left,
            top: mid_y + 4.0,
            right: right_r.right,
            bottom: right_r.bottom - 4.0,
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )
}

fn draw_split_month(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    now: SYSTEMTIME,
    month_offset: i32,
) -> Result<()> {
    let left_ratio = if ctx.size_class == WidgetSizeClass::Wide {
        0.30
    } else {
        0.33
    };
    let cols = split_horizontal(content, &[left_ratio, 1.0 - left_ratio], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    // 左侧：今日撕页摘要卡
    draw_sub_card(ctx, left_r, ctx.concentric_radius_for(left_r))?;
    let pad = 10.0;
    let inner = inset(left_r, pad);
    draw_smart_text(
        ctx,
        weekday_cn(now.wDayOfWeek),
        D2D_RECT_F {
            left: inner.left,
            top: inner.top,
            right: inner.right,
            bottom: inner.top + 18.0,
        },
        11.0,
        true,
        1,
        if ctx.is_monochrome() {
            ctx.ink(0.85)
        } else {
            ctx.accent_primary(0.96)
        },
    )?;

    let day_r = D2D_RECT_F {
        left: inner.left,
        top: inner.top + 18.0,
        right: inner.right,
        bottom: (inner.bottom - 20.0).max(inner.top + 40.0),
    };
    let day_font = ((day_r.bottom - day_r.top) * 0.74).clamp(28.0, 50.0);
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas
            .label_left(&now.wDay.to_string(), day_r, day_font, ctx.ink(0.98))
    })?;

    let lunar = lunar_footer_text(
        i32::from(now.wYear),
        u32::from(now.wMonth),
        u32::from(now.wDay),
    );
    draw_smart_text(
        ctx,
        &lunar,
        D2D_RECT_F {
            left: inner.left,
            top: inner.bottom - 16.0,
            right: inner.right,
            bottom: inner.bottom,
        },
        10.5,
        false,
        1,
        ctx.muted(),
    )?;

    // 右侧：紧凑高对齐月历 + 翻月按钮
    draw_month_grid(ctx, right_r, now, month_offset, false)
}

fn draw_square_month(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    now: SYSTEMTIME,
    month_offset: i32,
) -> Result<()> {
    draw_month_grid(ctx, content, now, month_offset, true)
}

fn draw_month_grid(
    ctx: &WidgetDrawCtx,
    area: D2D_RECT_F,
    now: SYSTEMTIME,
    month_offset: i32,
    show_footer: bool,
) -> Result<()> {
    let total_months = i32::from(now.wYear) * 12 + (i32::from(now.wMonth) - 1) + month_offset;
    let year = total_months.div_euclid(12);
    let month = (total_months.rem_euclid(12) + 1) as u32;

    let head_h = if show_footer { 26.0 } else { 22.0 };
    let head = D2D_RECT_F {
        left: area.left,
        top: area.top,
        right: area.right,
        bottom: area.top + head_h,
    };

    let btn_h = head_h.min(24.0);
    let btn_w = btn_h;
    let today_w = if show_footer { 34.0 } else { 28.0 };
    let gap = 4.0;

    let next_r = D2D_RECT_F {
        left: head.right - btn_w,
        top: head.top,
        right: head.right,
        bottom: head.top + btn_h,
    };
    let today_r = D2D_RECT_F {
        left: next_r.left - gap - today_w,
        top: head.top,
        right: next_r.left - gap,
        bottom: head.top + btn_h,
    };
    let prev_r = D2D_RECT_F {
        left: today_r.left - gap - btn_w,
        top: head.top,
        right: today_r.left - gap,
        bottom: head.top + btn_h,
    };

    draw_smart_text(
        ctx,
        &format!("{year}年{month}月"),
        D2D_RECT_F {
            left: head.left,
            top: head.top,
            right: (prev_r.left - 6.0).max(head.left + 40.0),
            bottom: head.bottom,
        },
        if show_footer { 14.5 } else { 12.5 },
        true,
        1,
        ctx.ink(0.98),
    )?;

    draw_nav_button(ctx, prev_r, "calendar.prev_month", false)?;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::ChevronLeft,
        inset(prev_r, (btn_h * 0.22).max(4.0)),
        ctx.ink(0.90),
        None,
        1.5,
    )?;

    let highlight_today_btn = month_offset != 0;
    draw_nav_button(ctx, today_r, "calendar.today", highlight_today_btn)?;
    ctx.canvas.label(
        "今",
        today_r,
        if show_footer { 11.5 } else { 10.5 },
        if highlight_today_btn && !ctx.is_monochrome() {
            ctx.accent_primary(1.0)
        } else {
            ctx.ink(0.92)
        },
    )?;

    draw_nav_button(ctx, next_r, "calendar.next_month", false)?;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::ChevronRight,
        inset(next_r, (btn_h * 0.22).max(4.0)),
        ctx.ink(0.90),
        None,
        1.5,
    )?;

    let week_h = if show_footer { 20.0 } else { 15.0 };
    let week_r = D2D_RECT_F {
        left: area.left,
        top: head.bottom + if show_footer { 6.0 } else { 3.0 },
        right: area.right,
        bottom: head.bottom + if show_footer { 6.0 } else { 3.0 } + week_h,
    };
    let week_cells = grid_cells(week_r, 7, 1, 2.0, 0.0);
    for (idx, (cell, name)) in week_cells
        .into_iter()
        .zip(["一", "二", "三", "四", "五", "六", "日"])
        .enumerate()
    {
        let col = if idx >= 5 && !ctx.is_monochrome() {
            ctx.accent_primary(0.75)
        } else {
            ctx.muted()
        };
        ctx.canvas
            .label_regular(name, cell, if show_footer { 11.0 } else { 10.0 }, col)?;
    }

    let footer_h = if show_footer { 24.0 } else { 0.0 };
    let days_r = D2D_RECT_F {
        left: area.left,
        top: week_r.bottom + 2.0,
        right: area.right,
        bottom: (area.bottom - footer_h).max(week_r.bottom + 24.0),
    };
    let cells = grid_cells(days_r, 7, 6, 2.0, 1.5);
    let start = civil_to_days(year, month, 1);
    let end = if month == 12 {
        civil_to_days(year + 1, 1, 1)
    } else {
        civil_to_days(year, month + 1, 1)
    };
    let offset = (start + 3).rem_euclid(7) as usize;
    let is_current_month = year == i32::from(now.wYear) && month == u32::from(now.wMonth);

    let cell_h = (days_r.bottom - days_r.top) / 6.0;
    let day_font = (cell_h * 0.56).clamp(9.5, 13.0);

    ctx.canvas.with_font_family(Some("mono_num"), || {
        for day in 1..=(end - start) {
            let idx = offset + (day - 1) as usize;
            let Some(&cell) = cells.get(idx) else {
                break;
            };
            let is_today = is_current_month && day == i64::from(now.wDay);
            let is_weekend = (idx % 7) >= 5;
            if is_today {
                let rad = ((cell.right - cell.left).min(cell.bottom - cell.top) * 0.46)
                    .clamp(7.0, 14.0);
                let fill = if ctx.is_monochrome() {
                    ctx.ink(0.92)
                } else {
                    ctx.accent_primary(1.0)
                };
                ctx.canvas.fill_circle(
                    D2D_POINT_2F {
                        x: (cell.left + cell.right) * 0.5,
                        y: (cell.top + cell.bottom) * 0.5,
                    },
                    rad,
                    fill,
                )?;
            }
            let text_col = if is_today {
                rgba(
                    if ctx.light {
                        [255, 255, 255]
                    } else {
                        [15, 23, 42]
                    },
                    1.0,
                )
            } else if is_weekend {
                ctx.ink(0.68)
            } else {
                ctx.ink(0.92)
            };
            ctx.canvas
                .label(&day.to_string(), cell, day_font, text_col)?;
        }
        Ok(())
    })?;

    if show_footer {
        let div_y = area.bottom - footer_h + 2.0;
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: area.left,
                y: div_y,
            },
            D2D_POINT_2F {
                x: area.right,
                y: div_y,
            },
            0.7,
            ctx.hairline(),
        )?;
        let lunar = lunar_footer_text(
            i32::from(now.wYear),
            u32::from(now.wMonth),
            u32::from(now.wDay),
        );
        let foot_r = D2D_RECT_F {
            left: area.left,
            top: div_y + 4.0,
            right: area.right,
            bottom: area.bottom,
        };
        draw_smart_text(ctx, &lunar, foot_r, 11.0, false, 1, ctx.muted())?;
        let festival = upcoming_festival_badge(
            i32::from(now.wYear),
            u32::from(now.wMonth),
            u32::from(now.wDay),
        );
        if !festival.is_empty() {
            ctx.canvas.label_right(
                &festival,
                foot_r,
                11.0,
                if ctx.is_monochrome() {
                    ctx.ink(0.75)
                } else {
                    ctx.accent_primary(0.90)
                },
            )?;
        }
    }

    Ok(())
}

fn draw_nav_button(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    action_id: &str,
    emphasized: bool,
) -> Result<()> {
    let hovered = ctx.is_hovered_rect(rect);
    let radius = ((rect.bottom - rect.top) * 0.34).clamp(6.0, 9.0);
    if hovered {
        let rr = D2D1_ROUNDED_RECT {
            rect,
            radiusX: radius,
            radiusY: radius,
        };
        ctx.canvas.solid_round_rect(rr, ctx.ink(0.14))?;
        ctx.canvas.stroke_round_rect(rr, ctx.ink(0.28), 0.9)?;
    } else if emphasized {
        draw_sub_card_alpha(ctx, rect, radius, 1.35)?;
    } else {
        draw_sub_card(ctx, rect, radius)?;
    }
    ctx.push_action(action_id, rect);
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
