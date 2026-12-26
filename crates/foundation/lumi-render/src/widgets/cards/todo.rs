//! 7 号组件：今日待办（支持 `todo.toggle:<orig_idx>` 与 `todo.toggle_hide_done` 桌面直操，全 5 档尺寸自适应）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::grid_cells,
    primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card_alpha},
};

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let c = ctx.layout.content;
    let hide_done = cfg.cards[7].hide_done;
    let left_count = cfg.todos.iter().filter(|t| !t.done).count();
    let compact = matches!(
        ctx.size_class,
        WidgetSizeClass::Small | WidgetSizeClass::Banner
    );

    // 轻量顶栏：左侧剩余计数 + 右上角“隐藏/显示已完成”矢量图标按钮
    let header_h = if compact { 20.0 } else { 24.0 };
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + header_h,
    };

    let count_text = if cfg.todos.is_empty() {
        "今日待办".to_string()
    } else if left_count == 0 {
        "全部完成".to_string()
    } else {
        format!("{left_count} 项待办")
    };

    let btn_size = header_h;
    let toggle_r = D2D_RECT_F {
        left: head_r.right - btn_size,
        top: head_r.top,
        right: head_r.right,
        bottom: head_r.bottom,
    };

    draw_smart_text(
        ctx,
        &count_text,
        D2D_RECT_F {
            left: head_r.left + 2.0,
            top: head_r.top,
            right: toggle_r.left - 8.0,
            bottom: head_r.bottom,
        },
        if compact { 11.5 } else { 12.5 },
        true,
        1,
        ctx.ink(0.92),
    )?;

    let toggle_hovered = ctx.is_hovered_rect(toggle_r);
    let toggle_alpha = if toggle_hovered {
        1.0
    } else if hide_done {
        0.92
    } else {
        0.65
    };
    draw_sub_card_alpha(ctx, toggle_r, btn_size * 0.35, toggle_alpha)?;

    let eye_color = if hide_done {
        if ctx.is_monochrome() {
            ctx.ink(0.96)
        } else {
            ctx.accent_primary(1.0)
        }
    } else if toggle_hovered {
        ctx.ink(0.92)
    } else {
        ctx.muted()
    };
    let icon_pad = (btn_size * 0.22).max(3.5);
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::EyeOff,
        D2D_RECT_F {
            left: toggle_r.left + icon_pad,
            top: toggle_r.top + icon_pad,
            right: toggle_r.right - icon_pad,
            bottom: toggle_r.bottom - icon_pad,
        },
        eye_color,
        None,
        1.45,
    )?;
    ctx.push_action("todo.toggle_hide_done", toggle_r);

    // 过滤后仍保留原始下标 `orig_idx`，确保直操精准命中
    let max_items = match ctx.size_class {
        WidgetSizeClass::Banner => 2,
        WidgetSizeClass::Small => 3,
        WidgetSizeClass::Medium => 4,
        WidgetSizeClass::Wide => 6,
        WidgetSizeClass::Square => 7,
    };

    let visible: Vec<(usize, &str, bool)> = cfg
        .todos
        .iter()
        .enumerate()
        .filter(|(_, t)| !hide_done || !t.done)
        .take(max_items)
        .map(|(idx, t)| (idx, t.text.as_str(), t.done))
        .collect();

    let list_r = D2D_RECT_F {
        left: c.left,
        top: head_r.bottom + if compact { 6.0 } else { 8.0 },
        right: c.right,
        bottom: c.bottom,
    };

    if visible.is_empty() {
        return draw_empty_state(ctx, list_r, cfg.todos.is_empty());
    }

    if ctx.size_class == WidgetSizeClass::Wide && visible.len() > 3 {
        let rows = visible.len().div_ceil(2).min(3);
        let cells = grid_cells(list_r, 2, rows, 8.0, 6.0);
        for ((orig_idx, text, done), cell) in visible.into_iter().zip(cells) {
            draw_todo_row(ctx, orig_idx, text, done, cell, false)?;
        }
        return Ok(());
    }

    let gap = if compact { 5.0 } else { 6.0 };
    let avail_h = (list_r.bottom - list_r.top).max(1.0);
    let count = visible.len();
    let max_row_h = match ctx.size_class {
        WidgetSizeClass::Banner => 26.0,
        WidgetSizeClass::Small => 32.0,
        WidgetSizeClass::Medium => 34.0,
        WidgetSizeClass::Wide => 42.0,
        WidgetSizeClass::Square => 40.0,
    };
    let row_h = ((avail_h - gap * (count.saturating_sub(1) as f32)) / count as f32)
        .clamp(22.0, max_row_h);

    for (i, (orig_idx, text, done)) in visible.into_iter().enumerate() {
        let y = list_r.top + i as f32 * (row_h + gap);
        if y + 18.0 > list_r.bottom {
            break;
        }
        let row_r = D2D_RECT_F {
            left: list_r.left,
            top: y,
            right: list_r.right,
            bottom: (y + row_h).min(list_r.bottom),
        };
        draw_todo_row(ctx, orig_idx, text, done, row_r, compact)?;
    }

    Ok(())
}

/// 绘制单条待办行并注册 `todo.toggle:<orig_idx>` 动作热区。
fn draw_todo_row(
    ctx: &WidgetDrawCtx,
    orig_idx: usize,
    text: &str,
    done: bool,
    row_r: D2D_RECT_F,
    compact: bool,
) -> Result<()> {
    let h = row_r.bottom - row_r.top;
    let hovered = ctx.is_hovered_rect(row_r);
    let radius = ctx.concentric_radius_for(row_r).min(10.0);

    draw_sub_card_alpha(
        ctx,
        row_r,
        radius,
        if hovered {
            1.0
        } else if done {
            0.55
        } else {
            0.78
        },
    )?;

    let icon_s = if compact { 12.5 } else { 14.0 };
    let icon_l = row_r.left + if compact { 7.0 } else { 9.0 };
    let icon_t = row_r.top + (h - icon_s) * 0.5;
    let icon_color = if done {
        if ctx.is_monochrome() {
            ctx.ink(0.75)
        } else {
            ctx.accent_ok(1.0)
        }
    } else if hovered {
        ctx.ink(0.90)
    } else {
        ctx.muted()
    };

    draw_vector_icon(
        ctx.canvas,
        if done {
            VectorIcon::Check
        } else {
            VectorIcon::Circle
        },
        D2D_RECT_F {
            left: icon_l,
            top: icon_t,
            right: icon_l + icon_s,
            bottom: icon_t + icon_s,
        },
        icon_color,
        None,
        if done { 1.9 } else { 1.4 },
    )?;

    let text_l = icon_l + icon_s + if compact { 6.0 } else { 8.0 };
    let text_r = D2D_RECT_F {
        left: text_l,
        top: row_r.top + 2.0,
        right: row_r.right - 8.0,
        bottom: row_r.bottom - 2.0,
    };
    let max_lines = if h >= 36.0 { 2 } else { 1 };
    let font_size = if compact { 11.0 } else { 12.0 };
    let text_color = if done {
        ctx.muted()
    } else {
        ctx.ink(0.95)
    };

    draw_smart_text(ctx, text, text_r, font_size, false, max_lines, text_color)?;

    // 已完成项绘制柔和水平删除线
    if done && text_r.right > text_r.left + 8.0 {
        let strike_y = (row_r.top + row_r.bottom) * 0.5;
        let strike_end = (text_r.left + (text_r.right - text_r.left) * 0.72).min(text_r.right - 2.0);
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: text_r.left,
                y: strike_y,
            },
            D2D_POINT_2F {
                x: strike_end,
                y: strike_y,
            },
            1.0,
            ctx.ink(0.32),
        )?;
    }

    ctx.push_action(format!("todo.toggle:{orig_idx}"), row_r);
    Ok(())
}

/// 待办空态（无条目或全部完成）。
fn draw_empty_state(ctx: &WidgetDrawCtx, rect: D2D_RECT_F, no_items: bool) -> Result<()> {
    let h = rect.bottom - rect.top;
    if h < 20.0 {
        return Ok(());
    }
    draw_sub_card_alpha(ctx, rect, ctx.concentric_radius_for(rect).min(12.0), 0.48)?;

    let icon_s = 16.0;
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let icon = if no_items {
        VectorIcon::Circle
    } else {
        VectorIcon::Check
    };
    let icon_color = if no_items {
        ctx.muted()
    } else if ctx.is_monochrome() {
        ctx.ink(0.85)
    } else {
        ctx.accent_ok(1.0)
    };

    if h >= 58.0 {
        draw_vector_icon(
            ctx.canvas,
            icon,
            D2D_RECT_F {
                left: cx - icon_s * 0.5,
                top: cy - icon_s - 4.0,
                right: cx + icon_s * 0.5,
                bottom: cy - 4.0,
            },
            icon_color,
            None,
            1.6,
        )?;
        ctx.canvas.label_regular(
            if no_items {
                "在编辑面板添加待办"
            } else {
                "今日事项已全部完成"
            },
            D2D_RECT_F {
                left: rect.left + 10.0,
                top: cy + 2.0,
                right: rect.right - 10.0,
                bottom: rect.bottom - 6.0,
            },
            11.5,
            ctx.muted(),
        )?;
    } else {
        draw_vector_icon(
            ctx.canvas,
            icon,
            D2D_RECT_F {
                left: rect.left + 10.0,
                top: cy - icon_s * 0.5,
                right: rect.left + 10.0 + icon_s,
                bottom: cy + icon_s * 0.5,
            },
            icon_color,
            None,
            1.5,
        )?;
        draw_smart_text(
            ctx,
            if no_items {
                "在编辑面板添加待办"
            } else {
                "今日事项已全部完成"
            },
            D2D_RECT_F {
                left: rect.left + 32.0,
                top: rect.top + 4.0,
                right: rect.right - 10.0,
                bottom: rect.bottom - 4.0,
            },
            11.5,
            false,
            1,
            ctx.muted(),
        )?;
    }
    Ok(())
}
