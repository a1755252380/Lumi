//! 3 号组件：倒数日。
//!
//! 杂志化大数字焦点 + 精密进度细条 + 5 种尺寸规格自适应布局。
//! `Medium` / `Square` / `Wide` 主区域优先展示最近的倒数日，副区域展示其他所有倒数日。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{CountdownItem, WidgetSizeClass},
};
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

/// 计算倒数日排序键：今天最优先，其次未来由近到远，再其次已过由近到远，最后无日期/无效日期。
fn proximity_key(target_date: &str, orig_idx: usize) -> (u8, u64, usize) {
    match days_until(target_date.trim()) {
        Some(d) if d >= 0 => (0, d as u64, orig_idx),
        Some(d) => (1, d.unsigned_abs(), orig_idx),
        None => (2, u64::MAX, orig_idx),
    }
}

/// 按距今天数稳定排序倒数日列表。
fn sort_countdown_items(items: &[CountdownItem]) -> Vec<CountdownItem> {
    let mut indexed: Vec<(usize, &CountdownItem)> = items.iter().enumerate().collect();
    indexed.sort_by_key(|(idx, item)| proximity_key(&item.target_date, *idx));
    indexed.into_iter().map(|(_, item)| item.clone()).collect()
}

fn item_display_fields(item: Option<&CountdownItem>) -> (&str, &str) {
    match item {
        Some(it) => {
            let title = if it.title.trim().is_empty() {
                "专注当下"
            } else {
                it.title.trim()
            };
            (title, it.target_date.trim())
        }
        None => ("专注当下", ""),
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let content = ctx.layout.content;
    let sorted = sort_countdown_items(&cfg.normalized_countdown_items());

    let primary_item = match ctx.size_class {
        WidgetSizeClass::Small | WidgetSizeClass::Banner => {
            if sorted.is_empty() {
                None
            } else {
                sorted.get(cfg.countdown_active_index.min(sorted.len() - 1))
            }
        }
        WidgetSizeClass::Medium | WidgetSizeClass::Wide | WidgetSizeClass::Square => sorted.first(),
    };
    let (title, target_date) = item_display_fields(primary_item);
    let summary = build_summary(target_date);

    let accent_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if summary.is_today {
        ctx.theme.accent.ok
    } else {
        ctx.theme.accent.primary
    };

    let others: &[CountdownItem] = if sorted.len() > 1 {
        &sorted[1..]
    } else {
        &[]
    };

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(
            ctx,
            content,
            cfg,
            sorted.len(),
            title,
            target_date,
            &summary,
            accent_rgb,
        ),
        WidgetSizeClass::Banner => draw_banner(
            ctx,
            content,
            cfg,
            sorted.len(),
            title,
            target_date,
            &summary,
            accent_rgb,
        ),
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            draw_horizontal(ctx, content, title, target_date, &summary, accent_rgb, others)
        }
        WidgetSizeClass::Square => {
            draw_square(ctx, content, title, target_date, &summary, accent_rgb, others)
        }
    }
}

/// 多条倒数日记录时绘制紧凑切换器（‹ 1/N ›），返回实际占用的右侧宽度。
fn draw_countdown_switcher(
    ctx: &WidgetDrawCtx,
    cfg: &DesktopWidgets,
    total: usize,
    right: f32,
    top: f32,
    height: f32,
) -> Result<f32> {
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
    total_items: usize,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let h = (content.bottom - content.top).max(1.0);
    let header_h = (h * 0.22).clamp(16.0, 24.0);
    let sw_w = draw_countdown_switcher(ctx, cfg, total_items, content.right, content.top, header_h)?;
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
    total_items: usize,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let cols = split_horizontal(content, &[0.56, 0.44], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    let title_h = 20.0;
    let sw_w = draw_countdown_switcher(ctx, cfg, total_items, left_r.right, left_r.top + 2.0, title_h)?;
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
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
    others: &[CountdownItem],
) -> Result<()> {
    let left_ratio = if ctx.size_class == WidgetSizeClass::Wide {
        0.42
    } else {
        0.45
    };
    let cols = split_horizontal(content, &[left_ratio, 1.0 - left_ratio], ctx.layout.gap);
    let (left_r, right_r) = (cols[0], cols[1]);

    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top,
            right: left_r.right,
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

    draw_other_countdowns_panel(ctx, right_r, others)
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
    others: &[CountdownItem],
) -> Result<()> {
    let rows = split_vertical(content, &[0.44, 0.56], ctx.layout.gap);
    let (top_r, bottom_r) = (rows[0], rows[1]);

    let date_reserve = if target_date.is_empty() { 0.0 } else { 88.0 };
    draw_smart_text(
        ctx,
        &format!("{} · {title}", summary.prefix),
        D2D_RECT_F {
            left: top_r.left,
            top: top_r.top,
            right: (top_r.right - date_reserve).max(top_r.left + 40.0),
            bottom: top_r.top + 22.0,
        },
        13.5,
        true,
        1,
        ctx.ink(0.95),
    )?;

    if !target_date.is_empty() {
        ctx.canvas.label_right(
            target_date,
            D2D_RECT_F {
                left: (top_r.right - 92.0).max(top_r.left),
                top: top_r.top,
                right: top_r.right,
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

    draw_other_countdowns_panel(ctx, bottom_r, others)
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

fn draw_other_countdowns_panel(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    others: &[CountdownItem],
) -> Result<()> {
    if rect.right - rect.left < 40.0 || rect.bottom - rect.top < 36.0 {
        return Ok(());
    }
    draw_sub_card(ctx, rect, ctx.concentric_radius_for(rect))?;

    let pad_x = 11.0;
    let pad_y = 9.0;
    let head_h = 18.0;
    let icon_sz = 12.0;

    let list_top = rect.top + pad_y + head_h + 4.0;
    let list_bot = rect.bottom - pad_y;
    let list_h = (list_bot - list_top).max(0.0);

    let min_row_h = if ctx.size_class == WidgetSizeClass::Square {
        22.0
    } else {
        20.0
    };
    let max_fit = if list_h >= 14.0 {
        ((list_h / min_row_h).floor() as usize).max(1)
    } else {
        0
    };
    let visible_count = others.len().min(max_fit);

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Calendar,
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

    let mut head_right_reserve = 0.0;
    if others.len() > visible_count && max_fit > 0 {
        let extra = format!("+{}", others.len() - visible_count);
        let extra_w = ctx
            .canvas
            .with_font_family(Some("mono_num"), || ctx.canvas.label_width_semibold(&extra, 10.0))
            .unwrap_or(24.0);
        head_right_reserve = extra_w + 6.0;
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_right(
                &extra,
                D2D_RECT_F {
                    left: (rect.right - pad_x - extra_w - 4.0).max(rect.left + pad_x),
                    top: rect.top + pad_y,
                    right: rect.right - pad_x,
                    bottom: rect.top + pad_y + head_h,
                },
                10.0,
                if ctx.is_monochrome() {
                    ctx.ink(0.82)
                } else {
                    ctx.accent_primary(0.92)
                },
            )
        })?;
    } else if !others.is_empty() {
        let count_label = format!("{}项", others.len());
        let count_w = ctx
            .canvas
            .label_width(&count_label, 10.0)
            .unwrap_or(24.0);
        head_right_reserve = count_w + 6.0;
        ctx.canvas.label_right(
            &count_label,
            D2D_RECT_F {
                left: (rect.right - pad_x - count_w - 4.0).max(rect.left + pad_x),
                top: rect.top + pad_y,
                right: rect.right - pad_x,
                bottom: rect.top + pad_y + head_h,
            },
            10.0,
            ctx.muted(),
        )?;
    }

    draw_smart_text(
        ctx,
        "其他倒数日",
        D2D_RECT_F {
            left: rect.left + pad_x + icon_sz + 5.0,
            top: rect.top + pad_y,
            right: (rect.right - pad_x - head_right_reserve).max(rect.left + pad_x + icon_sz + 24.0),
            bottom: rect.top + pad_y + head_h,
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;

    if list_h < 14.0 {
        return Ok(());
    }

    if others.is_empty() {
        draw_smart_text(
            ctx,
            "暂无其他倒数日",
            D2D_RECT_F {
                left: rect.left + pad_x,
                top: list_top + 2.0,
                right: rect.right - pad_x,
                bottom: list_bot,
            },
            11.5,
            false,
            2,
            ctx.ink(0.62),
        )?;
        return Ok(());
    }

    let row_h = (list_h / visible_count.max(1) as f32).min(30.0);

    for (idx, item) in others.iter().take(visible_count).enumerate() {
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

        let (dot_color, badge, badge_color, title_color) = match days_until(item.target_date.trim()) {
            Some(0) => (
                if ctx.is_monochrome() { ctx.ink(0.55) } else { ctx.accent_ok(0.92) },
                "今天".to_string(),
                if ctx.is_monochrome() { ctx.ink(0.86) } else { ctx.accent_ok(0.95) },
                ctx.ink(0.90),
            ),
            Some(d) if d > 0 => (
                if ctx.is_monochrome() { ctx.ink(0.55) } else { ctx.accent_primary(0.85) },
                format!("{d}天"),
                if ctx.is_monochrome() { ctx.ink(0.86) } else { ctx.accent_primary(0.95) },
                ctx.ink(0.90),
            ),
            Some(d) => (
                if ctx.is_monochrome() { ctx.ink(0.55) } else { ctx.ink(0.40) },
                format!("已过{}天", d.unsigned_abs()),
                ctx.muted(),
                ctx.ink(0.65),
            ),
            None => (
                if ctx.is_monochrome() { ctx.ink(0.55) } else { ctx.ink(0.40) },
                "—".to_string(),
                ctx.muted(),
                ctx.ink(0.65),
            ),
        };

        let dot_cy = row_top + (row_bot - row_top) * 0.5;
        ctx.canvas.fill_circle(
            D2D_POINT_2F {
                x: rect.left + pad_x + 3.0,
                y: dot_cy,
            },
            2.2,
            dot_color,
        )?;

        let badge_w = ctx
            .canvas
            .with_font_family(Some("mono_num"), || ctx.canvas.label_width_semibold(&badge, 10.5))
            .unwrap_or(28.0);
        let badge_left = (rect.right - pad_x - badge_w - 2.0).max(rect.left + pad_x + 24.0);
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_right(
                &badge,
                D2D_RECT_F {
                    left: badge_left,
                    top: row_top + 1.0,
                    right: rect.right - pad_x,
                    bottom: row_bot - 1.0,
                },
                10.5,
                badge_color,
            )
        })?;

        let label = if item.title.trim().is_empty() {
            "未命名"
        } else {
            item.title.trim()
        };
        draw_smart_text(
            ctx,
            label,
            D2D_RECT_F {
                left: rect.left + pad_x + 11.0,
                top: row_top + 1.0,
                right: (badge_left - 6.0).max(rect.left + pad_x + 18.0),
                bottom: row_bot - 1.0,
            },
            11.5,
            false,
            1,
            title_color,
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::sort_countdown_items;
    use lumi_core::desktop_layout::CountdownItem;
    use windows::Win32::System::SystemInformation::GetLocalTime;

    fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
        let y = y - i64::from(m <= 2);
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
        let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        era * 146_097 + doe - 719_468
    }

    fn civil_from_days(z: i64) -> (i64, u32, u32) {
        let z = z + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        (y + i64::from(m <= 2), m as u32, d as u32)
    }

    fn fmt(offset_days: i64) -> String {
        let now = unsafe { GetLocalTime() };
        let base = days_from_civil(now.wYear as i64, now.wMonth as u32, now.wDay as u32);
        let (y, m, d) = civil_from_days(base + offset_days);
        format!("{y:04}-{m:02}-{d:02}")
    }

    fn item(title: &str, target_date: String) -> CountdownItem {
        CountdownItem {
            title: title.into(),
            target_date,
        }
    }

    #[test]
    fn sort_countdown_items_orders_by_proximity_and_keeps_tie_order() {
        let input = vec![
            item("无日期", String::new()),
            item("过去很久", fmt(-10)),
            item("未来十天", fmt(10)),
            item("刚过去", fmt(-2)),
            item("未来三天-A", fmt(3)),
            item("未来三天-B", fmt(3)),
            item("今天", fmt(0)),
            item("无效日期", "not-a-date".into()),
        ];

        let sorted = sort_countdown_items(&input);
        let titles: Vec<&str> = sorted.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            vec![
                "今天",
                "未来三天-A",
                "未来三天-B",
                "未来十天",
                "刚过去",
                "过去很久",
                "无日期",
                "无效日期",
            ]
        );
    }
}
