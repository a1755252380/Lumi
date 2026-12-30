//! 7 号组件：今日待办（支持 `todo.toggle:<orig_idx>` 与 `todo.toggle_hide_done` 桌面直操，全 5 档尺寸自适应）。
//!
//! P5A 样式变体（通过 `resolve_known_style_variant(7, ctx.style_variant)` 安全回退）：
//! - `clean_list`（默认）：清爽待办列表 + 顶栏剩余计数与隐藏已完成开关
//! - `focus_first`：聚焦首条未完成待办大卡，其余条目紧凑排列
//! - `progress_ring`：完成度圆环（`done / total`）+ 交互待办列表

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{Todo, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal},
    primitives::{WidgetDrawCtx, draw_arc_gauge, draw_smart_text, draw_sub_card_alpha},
};

/// 规范化待办样式变体 ID（未知值安全回退到 `clean_list`）。
pub fn resolve_todo_style(raw: &str) -> &'static str {
    resolve_known_style_variant(7, raw)
}

/// 统计待办总量、已完成数量、剩余数量与完成比例。
pub fn compute_todo_stats(todos: &[Todo]) -> (usize, usize, usize, f32) {
    let total = todos.len();
    let done = todos.iter().filter(|t| t.done).count();
    let left = total.saturating_sub(done);
    let ratio = if total == 0 {
        0.0
    } else {
        (done as f32 / total as f32).clamp(0.0, 1.0)
    };
    (total, done, left, ratio)
}

/// 过滤可见待办，始终保留原始数组下标 `orig_idx` 以保证 `todo.toggle:<orig_idx>` 精准命中。
pub fn visible_todo_items(todos: &[Todo], hide_done: bool, max_items: usize) -> Vec<(usize, &Todo)> {
    todos
        .iter()
        .enumerate()
        .filter(|(_, t)| !hide_done || !t.done)
        .take(max_items)
        .collect()
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let c = ctx.layout.content;
    let hide_done = cfg.cards[7].hide_done;
    let style = resolve_todo_style(ctx.style_variant);
    let compact = matches!(
        ctx.size_class,
        WidgetSizeClass::Small | WidgetSizeClass::Banner
    );

    match style {
        "focus_first" => draw_focus_first(ctx, cfg, c, hide_done, compact),
        "progress_ring" => draw_progress_ring(ctx, cfg, c, hide_done, compact),
        _ => draw_clean_list(ctx, cfg, c, hide_done, compact),
    }
}

fn draw_hide_done_button(ctx: &WidgetDrawCtx, toggle_r: D2D_RECT_F, hide_done: bool) -> Result<()> {
    let btn_size = (toggle_r.bottom - toggle_r.top).max(1.0);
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
    Ok(())
}

// ============================================================================
// Style: focus_first — 聚焦首条未完成待办
// ============================================================================

fn draw_focus_first(
    ctx: &WidgetDrawCtx,
    cfg: &DesktopWidgets,
    c: D2D_RECT_F,
    hide_done: bool,
    compact: bool,
) -> Result<()> {
    let (_total, _done, left_count, _ratio) = compute_todo_stats(&cfg.todos);
    let header_h = if compact { 20.0 } else { 22.0 };
    let toggle_r = D2D_RECT_F {
        left: c.right - header_h,
        top: c.top,
        right: c.right,
        bottom: c.top + header_h,
    };
    draw_smart_text(
        ctx,
        if cfg.todos.is_empty() {
            "今日聚焦"
        } else if left_count == 0 {
            "全部完成"
        } else {
            "优先专注"
        },
        D2D_RECT_F {
            left: c.left + 2.0,
            top: c.top,
            right: toggle_r.left - 8.0,
            bottom: c.top + header_h,
        },
        if compact { 11.5 } else { 12.5 },
        true,
        1,
        ctx.ink(0.92),
    )?;
    draw_hide_done_button(ctx, toggle_r, hide_done)?;

    let body_r = D2D_RECT_F {
        left: c.left,
        top: c.top + header_h + 6.0,
        right: c.right,
        bottom: c.bottom,
    };

    let focus_item = cfg.todos.iter().enumerate().find(|(_, t)| !t.done);
    let Some((focus_idx, focus_todo)) = focus_item else {
        return draw_empty_state(ctx, body_r, cfg.todos.is_empty());
    };

    let focus_h = match ctx.size_class {
        WidgetSizeClass::Banner => (body_r.bottom - body_r.top).max(28.0),
        WidgetSizeClass::Small => ((body_r.bottom - body_r.top) * 0.56).clamp(44.0, 68.0),
        WidgetSizeClass::Square => 64.0,
        _ => 52.0,
    };
    let focus_r = D2D_RECT_F {
        left: body_r.left,
        top: body_r.top,
        right: body_r.right,
        bottom: (body_r.top + focus_h).min(body_r.bottom),
    };
    let hovered = ctx.is_hovered_rect(focus_r);
    draw_sub_card_alpha(
        ctx,
        focus_r,
        ctx.concentric_radius_for(focus_r).min(12.0),
        if hovered { 1.0 } else { 0.92 },
    )?;

    let check_s = if compact { 16.0 } else { 18.0 };
    let check_l = focus_r.left + 10.0;
    let check_t = focus_r.top + (focus_r.bottom - focus_r.top - check_s) * 0.5;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Circle,
        D2D_RECT_F {
            left: check_l,
            top: check_t,
            right: check_l + check_s,
            bottom: check_t + check_s,
        },
        if ctx.is_monochrome() {
            ctx.ink(0.92)
        } else {
            ctx.accent_primary(0.96)
        },
        None,
        1.7,
    )?;
    draw_smart_text(
        ctx,
        &focus_todo.text,
        D2D_RECT_F {
            left: check_l + check_s + 9.0,
            top: focus_r.top + 6.0,
            right: focus_r.right - 10.0,
            bottom: focus_r.bottom - 6.0,
        },
        if compact { 12.0 } else { 13.5 },
        true,
        2,
        ctx.ink(0.98),
    )?;
    ctx.push_action(format!("todo.toggle:{focus_idx}"), focus_r);

    let rest_top = focus_r.bottom + 7.0;
    if rest_top + 20.0 > body_r.bottom {
        return Ok(());
    }
    let max_rest = match ctx.size_class {
        WidgetSizeClass::Small => 1,
        WidgetSizeClass::Square => 5,
        _ => 2,
    };
    let rest: Vec<(usize, &Todo)> = cfg
        .todos
        .iter()
        .enumerate()
        .filter(|(idx, t)| *idx != focus_idx && (!hide_done || !t.done))
        .take(max_rest)
        .collect();
    if rest.is_empty() {
        return Ok(());
    }

    let gap = 5.0;
    let count = rest.len();
    let row_h = ((body_r.bottom - rest_top - gap * (count.saturating_sub(1) as f32)) / count as f32)
        .clamp(22.0, 34.0);
    for (i, (orig_idx, item)) in rest.into_iter().enumerate() {
        let y = rest_top + i as f32 * (row_h + gap);
        if y + 18.0 > body_r.bottom {
            break;
        }
        draw_todo_row(
            ctx,
            orig_idx,
            &item.text,
            item.done,
            D2D_RECT_F {
                left: body_r.left,
                top: y,
                right: body_r.right,
                bottom: (y + row_h).min(body_r.bottom),
            },
            compact,
        )?;
    }
    Ok(())
}

// ============================================================================
// Style: progress_ring — 完成度圆环 + 待办列表
// ============================================================================

fn draw_progress_ring(
    ctx: &WidgetDrawCtx,
    cfg: &DesktopWidgets,
    c: D2D_RECT_F,
    hide_done: bool,
    compact: bool,
) -> Result<()> {
    let (total, done, left_count, ratio) = compute_todo_stats(&cfg.todos);
    let ring_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if total > 0 && left_count == 0 {
        ctx.theme.accent.ok
    } else {
        ctx.theme.accent.primary
    };

    if ctx.size_class == WidgetSizeClass::Small {
        let top_h = 46.0;
        let radius = 19.0;
        let center = D2D_POINT_2F {
            x: c.left + radius + 2.0,
            y: c.top + radius + 2.0,
        };
        if total == 0 {
            ctx.canvas.stroke_circle(center, radius, 4.0, ctx.hairline())?;
        } else {
            draw_arc_gauge(ctx, center, radius, 4.0, ratio, ring_rgb)?;
        }
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(
                &format!("{done}/{total}"),
                D2D_RECT_F {
                    left: center.x - radius,
                    top: center.y - 10.0,
                    right: center.x + radius,
                    bottom: center.y + 10.0,
                },
                10.0,
                ctx.ink(0.95),
            )
        })?;
        let toggle_r = D2D_RECT_F {
            left: c.right - 20.0,
            top: c.top + 2.0,
            right: c.right,
            bottom: c.top + 22.0,
        };
        draw_hide_done_button(ctx, toggle_r, hide_done)?;
        draw_smart_text(
            ctx,
            if total == 0 {
                "今日待办"
            } else if left_count == 0 {
                "全部完成"
            } else {
                "进度"
            },
            D2D_RECT_F {
                left: center.x + radius + 8.0,
                top: c.top + 4.0,
                right: toggle_r.left - 4.0,
                bottom: c.top + 22.0,
            },
            11.5,
            true,
            1,
            ctx.ink(0.94),
        )?;
        draw_smart_text(
            ctx,
            &format!("剩 {left_count} 项"),
            D2D_RECT_F {
                left: center.x + radius + 8.0,
                top: c.top + 22.0,
                right: c.right,
                bottom: c.top + 40.0,
            },
            10.0,
            false,
            1,
            ctx.muted(),
        )?;

        let list_r = D2D_RECT_F {
            left: c.left,
            top: c.top + top_h,
            right: c.right,
            bottom: c.bottom,
        };
        let visible = visible_todo_items(&cfg.todos, hide_done, 2);
        if visible.is_empty() {
            return draw_empty_state(ctx, list_r, cfg.todos.is_empty());
        }
        let gap = 5.0;
        let row_h = ((list_r.bottom - list_r.top - gap * (visible.len().saturating_sub(1) as f32))
            / visible.len() as f32)
            .clamp(22.0, 32.0);
        for (i, (orig_idx, item)) in visible.into_iter().enumerate() {
            let y = list_r.top + i as f32 * (row_h + gap);
            draw_todo_row(
                ctx,
                orig_idx,
                &item.text,
                item.done,
                D2D_RECT_F {
                    left: list_r.left,
                    top: y,
                    right: list_r.right,
                    bottom: (y + row_h).min(list_r.bottom),
                },
                true,
            )?;
        }
        return Ok(());
    }

    let cols = split_horizontal(c, &[0.28, 0.72], 12.0);
    let (ring_col, list_col) = (cols[0], cols[1]);
    draw_sub_card_alpha(ctx, ring_col, ctx.concentric_radius_for(ring_col).min(14.0), 0.72)?;
    let radius = ((ring_col.right - ring_col.left).min(ring_col.bottom - ring_col.top) * 0.34)
        .clamp(18.0, 38.0);
    let center = D2D_POINT_2F {
        x: (ring_col.left + ring_col.right) * 0.5,
        y: (ring_col.top + ring_col.bottom) * 0.5 - 6.0,
    };
    if total == 0 {
        ctx.canvas.stroke_circle(center, radius, 5.0, ctx.hairline())?;
    } else {
        draw_arc_gauge(ctx, center, radius, 5.0, ratio, ring_rgb)?;
    }
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label(
            &format!("{}%", (ratio * 100.0).round() as i32),
            D2D_RECT_F {
                left: center.x - radius,
                top: center.y - 12.0,
                right: center.x + radius,
                bottom: center.y + 12.0,
            },
            14.0,
            ctx.ink(0.96),
        )
    })?;
    ctx.canvas.label_regular(
        &format!("{done}/{total}"),
        D2D_RECT_F {
            left: ring_col.left + 4.0,
            top: ring_col.bottom - 20.0,
            right: ring_col.right - 4.0,
            bottom: ring_col.bottom - 5.0,
        },
        10.0,
        ctx.muted(),
    )?;

    draw_clean_list(ctx, cfg, list_col, hide_done, compact)
}

// ============================================================================
// Style: clean_list（默认）— 清爽待办列表
// ============================================================================

fn draw_clean_list(
    ctx: &WidgetDrawCtx,
    cfg: &DesktopWidgets,
    c: D2D_RECT_F,
    hide_done: bool,
    compact: bool,
) -> Result<()> {
    let (_total, _done, left_count, _ratio) = compute_todo_stats(&cfg.todos);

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
    draw_hide_done_button(ctx, toggle_r, hide_done)?;

    // 过滤后仍保留原始下标 `orig_idx`，确保直操精准命中
    let max_items = match ctx.size_class {
        WidgetSizeClass::Banner => 2,
        WidgetSizeClass::Small => 3,
        WidgetSizeClass::Medium => 4,
        WidgetSizeClass::Wide => 6,
        WidgetSizeClass::Square => 7,
    };

    let visible = visible_todo_items(&cfg.todos, hide_done, max_items);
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
        for ((orig_idx, item), cell) in visible.into_iter().zip(cells) {
            draw_todo_row(ctx, orig_idx, &item.text, item.done, cell, false)?;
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

    for (i, (orig_idx, item)) in visible.into_iter().enumerate() {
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
        draw_todo_row(ctx, orig_idx, &item.text, item.done, row_r, compact)?;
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
    let text_color = if done { ctx.muted() } else { ctx.ink(0.95) };

    draw_smart_text(ctx, text, text_r, font_size, false, max_lines, text_color)?;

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
                "在日常工具中添加待办"
            } else {
                "已全部完成"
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
                "在日常工具中添加待办"
            } else {
                "已全部完成"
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

#[cfg(test)]
mod tests {
    use super::*;

    fn todo(text: &str, done: bool) -> Todo {
        Todo {
            text: text.into(),
            done,
            ..Default::default()
        }
    }

    #[test]
    fn todo_style_resolution_falls_back_to_clean_list() {
        assert_eq!(resolve_todo_style("clean_list"), "clean_list");
        assert_eq!(resolve_todo_style("focus_first"), "focus_first");
        assert_eq!(resolve_todo_style("progress_ring"), "progress_ring");
        assert_eq!(resolve_todo_style("unknown"), "clean_list");
    }

    #[test]
    fn todo_stats_handle_empty_and_mixed() {
        assert_eq!(compute_todo_stats(&[]), (0, 0, 0, 0.0));
        let items = vec![todo("A", true), todo("B", false), todo("C", true), todo("D", false)];
        assert_eq!(compute_todo_stats(&items), (4, 2, 2, 0.5));
    }

    #[test]
    fn visible_todo_items_preserve_original_indices_when_hide_done() {
        let items = vec![todo("A", true), todo("B", false), todo("C", true), todo("D", false)];
        let visible = visible_todo_items(&items, true, 10);
        let indices: Vec<usize> = visible.iter().map(|(idx, _)| *idx).collect();
        assert_eq!(indices, vec![1, 3]);
    }
}
