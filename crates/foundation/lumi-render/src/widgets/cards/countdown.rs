//! 3 号组件：倒数日与专注便签。
//!
//! 杂志化大数字焦点 + 精密进度细条 + 5 种尺寸规格自适应布局。
//! `Medium` / `Square` / `Wide` 承接「本周备忘」清单，全程使用矢量图标，无 Emoji。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data, days_until,
    icons::{VectorIcon, draw_vector_icon},
    layout::{split_horizontal, split_vertical},
    primitives::{WidgetDrawCtx, draw_linear_meter, draw_smart_text, draw_sub_card, draw_sub_card_alpha},
};

struct CountdownSummary {
    prefix: &'static str,
    number: String,
    unit: &'static str,
    ratio: f32,
    is_today: bool,
}

fn build_summary(target_date: &str) -> CountdownSummary {
    match days_until(target_date) {
        Some(0) => CountdownSummary {
            prefix: "今天",
            number: "0".into(),
            unit: "天",
            ratio: 1.0,
            is_today: true,
        },
        Some(d) if d > 0 => {
            let span = if d <= 30 { 30.0 } else { 365.0 };
            let ratio = (1.0 - (d as f32 / span).min(1.0)).clamp(0.08, 0.96);
            CountdownSummary {
                prefix: "距离",
                number: format!("{d}"),
                unit: "天",
                ratio,
                is_today: false,
            }
        }
        Some(d) => CountdownSummary {
            prefix: "已过",
            number: format!("{}", d.unsigned_abs()),
            unit: "天",
            ratio: 1.0,
            is_today: false,
        },
        None => CountdownSummary {
            prefix: "倒数日",
            number: "—".into(),
            unit: "",
            ratio: 0.0,
            is_today: false,
        },
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let content = ctx.layout.content;
    let title = if cfg.countdown_title.trim().is_empty() {
        "专注当下"
    } else {
        cfg.countdown_title.trim()
    };
    let target_date = cfg.countdown_target_date.trim();
    let summary = build_summary(target_date);

    let accent_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if summary.is_today {
        ctx.theme.accent.ok
    } else {
        ctx.theme.accent.primary
    };

    match ctx.size_class {
        WidgetSizeClass::Small => {
            draw_small(ctx, content, cfg, title, target_date, &summary, accent_rgb)
        }
        WidgetSizeClass::Banner => {
            draw_banner(ctx, content, cfg, title, target_date, &summary, accent_rgb)
        }
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            draw_horizontal(ctx, content, cfg, title, target_date, &summary, accent_rgb)
        }
        WidgetSizeClass::Square => {
            draw_square(ctx, content, cfg, title, target_date, &summary, accent_rgb)
        }
    }
}

/// 多条倒数日记录时绘制紧凑切换器（‹ 1/N ›），返回实际占用的右侧宽度。
fn draw_countdown_switcher(
    ctx: &WidgetDrawCtx,
    cfg: &DesktopWidgets,
    right: f32,
    top: f32,
    height: f32,
) -> Result<f32> {
    let total = cfg.countdown_items.len();
    if total <= 1 {
        return Ok(0.0);
    }
    let idx = cfg.countdown_active_index.min(total - 1) + 1;
    let btn_w = 16.0;
    let label_w = if total >= 10 { 32.0 } else { 24.0 };
    let total_w = btn_w * 2.0 + label_w;
    let left = right - total_w;
    let cy = top + height * 0.5;
    let bh = height.min(18.0);
    let bt = cy - bh * 0.5;

    let prev_r = D2D_RECT_F {
        left,
        top: bt,
        right: left + btn_w,
        bottom: bt + bh,
    };
    let label_r = D2D_RECT_F {
        left: prev_r.right,
        top: bt,
        right: prev_r.right + label_w,
        bottom: bt + bh,
    };
    let next_r = D2D_RECT_F {
        left: label_r.right,
        top: bt,
        right,
        bottom: bt + bh,
    };

    let prev_hover = ctx.is_hovered_rect(prev_r);
    draw_sub_card_alpha(ctx, prev_r, 5.0, if prev_hover { 1.0 } else { 0.58 })?;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::ChevronLeft,
        D2D_RECT_F {
            left: prev_r.left + 3.0,
            top: prev_r.top + 3.0,
            right: prev_r.right - 3.0,
            bottom: prev_r.bottom - 3.0,
        },
        if prev_hover { ctx.ink(0.95) } else { ctx.muted() },
        None,
        1.5,
    )?;
    ctx.push_action("countdown.prev", prev_r);

    ctx.canvas.label_regular(
        &format!("{idx}/{total}"),
        label_r,
        10.0,
        ctx.muted(),
    )?;

    let next_hover = ctx.is_hovered_rect(next_r);
    draw_sub_card_alpha(ctx, next_r, 5.0, if next_hover { 1.0 } else { 0.58 })?;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::ChevronRight,
        D2D_RECT_F {
            left: next_r.left + 3.0,
            top: next_r.top + 3.0,
            right: next_r.right - 3.0,
            bottom: next_r.bottom - 3.0,
        },
        if next_hover { ctx.ink(0.95) } else { ctx.muted() },
        None,
        1.5,
    )?;
    ctx.push_action("countdown.next", next_r);

    Ok(total_w + 6.0)
}

fn draw_small(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let h = (content.bottom - content.top).max(1.0);
    let header_h = (h * 0.22).clamp(16.0, 24.0);
    let sw_w = draw_countdown_switcher(ctx, cfg, content.right, content.top, header_h)?;
    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: (content.right - sw_w).max(content.left + 40.0),
            bottom: content.top + header_h,
        },
        12.0,
        false,
        1,
        ctx.muted(),
    )?;

    let meter_h = 5.0;
    let footer_h = if target_date.is_empty() { 10.0 } else { 24.0 };
    let hero_r = D2D_RECT_F {
        left: content.left,
        top: content.top + header_h + 2.0,
        right: content.right,
        bottom: (content.bottom - footer_h).max(content.top + header_h + 28.0),
    };
    draw_hero_number(ctx, hero_r, summary, 42.0)?;

    if !target_date.is_empty() {
        draw_smart_text(
            ctx,
            target_date,
            D2D_RECT_F {
                left: content.left,
                top: content.bottom - footer_h,
                right: content.right,
                bottom: content.bottom - meter_h - 4.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }

    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - meter_h,
            right: content.right,
            bottom: content.bottom,
        },
        summary.ratio,
        accent_rgb,
    )
}

fn draw_banner(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let cols = split_horizontal(content, &[0.56, 0.44], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    let title_h = 20.0;
    let sw_w = draw_countdown_switcher(ctx, cfg, left_r.right, left_r.top + 2.0, title_h)?;
    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top + 2.0,
            right: (left_r.right - sw_w).max(left_r.left + 40.0),
            bottom: left_r.top + title_h + 2.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.96),
    )?;

    if !target_date.is_empty() {
        draw_smart_text(
            ctx,
            target_date,
            D2D_RECT_F {
                left: left_r.left,
                top: left_r.top + title_h + 4.0,
                right: left_r.right,
                bottom: left_r.bottom - 10.0,
            },
            11.0,
            false,
            1,
            ctx.muted(),
        )?;
    }

    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.bottom - 5.0,
            right: left_r.right,
            bottom: left_r.bottom,
        },
        summary.ratio,
        accent_rgb,
    )?;

    draw_hero_number_right(ctx, right_r, summary, 38.0)
}

fn draw_horizontal(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let left_ratio = if ctx.size_class == WidgetSizeClass::Wide {
        0.42
    } else {
        0.45
    };
    let cols = split_horizontal(content, &[left_ratio, 1.0 - left_ratio], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    let sw_w = draw_countdown_switcher(ctx, cfg, left_r.right, left_r.top, 22.0)?;
    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top,
            right: (left_r.right - sw_w).max(left_r.left + 40.0),
            bottom: left_r.top + 22.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.92),
    )?;

    let hero_r = D2D_RECT_F {
        left: left_r.left,
        top: left_r.top + 24.0,
        right: left_r.right,
        bottom: (left_r.bottom - 26.0).max(left_r.top + 56.0),
    };
    let base_font = if ctx.size_class == WidgetSizeClass::Wide {
        48.0
    } else {
        40.0
    };
    draw_hero_number(ctx, hero_r, summary, base_font)?;

    if !target_date.is_empty() {
        draw_smart_text(
            ctx,
            target_date,
            D2D_RECT_F {
                left: left_r.left,
                top: left_r.bottom - 22.0,
                right: left_r.right,
                bottom: left_r.bottom - 8.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }

    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.bottom - 5.0,
            right: left_r.right,
            bottom: left_r.bottom,
        },
        summary.ratio,
        accent_rgb,
    )?;

    let max_items = if ctx.size_class == WidgetSizeClass::Wide {
        3
    } else {
        2
    };
    draw_memo_panel(ctx, right_r, cfg, max_items)
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let rows = split_vertical(content, &[0.44, 0.56], ctx.layout.gap);
    let (top_r, bottom_r) = (rows[0], rows[1]);

    let sw_w = draw_countdown_switcher(ctx, cfg, top_r.right, top_r.top, 22.0)?;
    let date_reserve = if target_date.is_empty() { 0.0 } else { 88.0 };
    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.top,
            right: (top_r.right - sw_w - date_reserve).max(top_r.left + 40.0),
            bottom: top_r.top + 22.0,
        },
        13.5,
        true,
        1,
        ctx.ink(0.95),
    )?;

    if !target_date.is_empty() {
        let date_right = (top_r.right - sw_w).max(top_r.left + 96.0);
        ctx.canvas.label_right(
            target_date,
            D2D_RECT_F {
                left: (date_right - 92.0).max(top_r.left),
                top: top_r.top,
                right: date_right,
                bottom: top_r.top + 22.0,
            },
            11.0,
            ctx.muted(),
        )?;
    }

    let hero_r = D2D_RECT_F {
        left: top_r.left,
        top: top_r.top + 24.0,
        right: top_r.right,
        bottom: (top_r.bottom - 14.0).max(top_r.top + 64.0),
    };
    draw_hero_number(ctx, hero_r, summary, 56.0)?;

    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.bottom - 6.0,
            right: top_r.right,
            bottom: top_r.bottom,
        },
        summary.ratio,
        accent_rgb,
    )?;

    draw_memo_panel(ctx, bottom_r, cfg, 4)
}

fn draw_hero_number(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    summary: &CountdownSummary,
    max_font: f32,
) -> Result<()> {
    let h = (rect.bottom - rect.top).max(18.0);
    let font_size = (h * 0.78).clamp(22.0, max_font);
    let num_color = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else {
        ctx.accent_primary(1.0)
    };

    let measured_w = ctx.canvas.with_font_family(Some("mono_num"), || {
        let w = ctx.canvas.label_width_semibold(&summary.number, font_size)?;
        ctx.canvas.label_left(&summary.number, rect, font_size, num_color)?;
        Ok(w)
    })?;

    if !summary.unit.is_empty() {
        let unit_left = (rect.left + measured_w + 5.0).min(rect.right - 16.0);
        if unit_left < rect.right - 4.0 {
            let unit_font = (font_size * 0.30).clamp(11.0, 14.5);
            let unit_top = rect.top + (h - unit_font) * 0.62;
            ctx.canvas.label_left_regular(
                summary.unit,
                D2D_RECT_F {
                    left: unit_left,
                    top: unit_top,
                    right: rect.right,
                    bottom: rect.bottom,
                },
                unit_font,
                ctx.muted(),
            )?;
        }
    }
    Ok(())
}

fn draw_hero_number_right(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    summary: &CountdownSummary,
    max_font: f32,
) -> Result<()> {
    let h = (rect.bottom - rect.top).max(18.0);
    let font_size = (h * 0.72).clamp(22.0, max_font);
    let num_color = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else {
        ctx.accent_primary(1.0)
    };

    let unit_w = if summary.unit.is_empty() { 0.0 } else { 18.0 };
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_right(
            &summary.number,
            D2D_RECT_F {
                right: (rect.right - unit_w).max(rect.left + 20.0),
                ..rect
            },
            font_size,
            num_color,
        )
    })?;

    if !summary.unit.is_empty() {
        let unit_font = (font_size * 0.32).clamp(11.0, 13.5);
        ctx.canvas.label_right(
            summary.unit,
            D2D_RECT_F {
                left: rect.right - unit_w,
                top: rect.top + (h - unit_font) * 0.62,
                right: rect.right,
                bottom: rect.bottom,
            },
            unit_font,
            ctx.muted(),
        )?;
    }
    Ok(())
}

fn draw_memo_panel(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    cfg: &DesktopWidgets,
    max_items: usize,
) -> Result<()> {
    if rect.right - rect.left < 40.0 || rect.bottom - rect.top < 36.0 {
        return Ok(());
    }
    draw_sub_card(ctx, rect, ctx.concentric_radius_for(rect))?;

    let pad_x = 11.0;
    let pad_y = 9.0;
    let head_h = 18.0;
    let icon_sz = 12.0;

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Pin,
        D2D_RECT_F {
            left: rect.left + pad_x,
            top: rect.top + pad_y + (head_h - icon_sz) * 0.5,
            right: rect.left + pad_x + icon_sz,
            bottom: rect.top + pad_y + (head_h + icon_sz) * 0.5,
        },
        if ctx.is_monochrome() {
            ctx.ink(0.85)
        } else {
            ctx.accent_primary(0.95)
        },
        None,
        1.45,
    )?;

    draw_smart_text(
        ctx,
        "本周备忘",
        D2D_RECT_F {
            left: rect.left + pad_x + icon_sz + 5.0,
            top: rect.top + pad_y,
            right: rect.right - pad_x,
            bottom: rect.top + pad_y + head_h,
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;

    let list_top = rect.top + pad_y + head_h + 4.0;
    let list_bot = rect.bottom - pad_y;
    let list_h = (list_bot - list_top).max(0.0);
    if list_h < 14.0 {
        return Ok(());
    }

    let pending: Vec<(usize, &str)> = cfg
        .todos
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.done && !t.text.trim().is_empty())
        .map(|(idx, t)| (idx, t.text.trim()))
        .take(max_items)
        .collect();

    if pending.is_empty() {
        draw_smart_text(
            ctx,
            "暂无待办",
            D2D_RECT_F {
                left: rect.left + pad_x,
                top: list_top + 2.0,
                right: rect.right - pad_x,
                bottom: list_bot,
            },
            12.0,
            false,
            2,
            ctx.ink(0.75),
        )?;
        return Ok(());
    }

    let count = pending.len().max(1);
    let row_h = (list_h / count as f32).max(16.0);
    let max_lines = if row_h >= 34.0 { 2 } else { 1 };

    for (idx, (orig_idx, text)) in pending.iter().enumerate() {
        let row_top = list_top + idx as f32 * row_h;
        let row_bot = (row_top + row_h).min(list_bot);
        if idx > 0 {
            ctx.canvas.stroke_line(
                D2D_POINT_2F {
                    x: rect.left + pad_x,
                    y: row_top,
                },
                D2D_POINT_2F {
                    x: rect.right - pad_x,
                    y: row_top,
                },
                0.7,
                ctx.hairline(),
            )?;
        }

        let row_r = D2D_RECT_F {
            left: rect.left + pad_x - 4.0,
            top: row_top + 1.0,
            right: rect.right - pad_x + 4.0,
            bottom: row_bot - 1.0,
        };
        if ctx.is_hovered_rect(row_r) {
            draw_sub_card_alpha(ctx, row_r, 6.0, 0.72)?;
        }

        let dot_cy = row_top + (row_bot - row_top) * 0.5;
        ctx.canvas.fill_circle(
            D2D_POINT_2F {
                x: rect.left + pad_x + 3.0,
                y: dot_cy,
            },
            2.2,
            if ctx.is_monochrome() {
                ctx.ink(0.55)
            } else {
                ctx.accent_primary(0.82)
            },
        )?;

        draw_smart_text(
            ctx,
            text,
            D2D_RECT_F {
                left: rect.left + pad_x + 11.0,
                top: row_top + 2.0,
                right: rect.right - pad_x,
                bottom: row_bot - 1.0,
            },
            11.5,
            false,
            max_lines,
            ctx.ink(0.90),
        )?;
        ctx.push_action(format!("todo.toggle:{orig_idx}"), row_r);
    }

    Ok(())
}
