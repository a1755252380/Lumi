//! 15 号组件：快递追踪（`default` 样式；`small` / `medium` / `square`）。
//!
//! 仅读取宿主快照 `data.parcel`，支持多平台多件包裹切换与筛选；
//! 严禁展示完整运单号或取件码，对上游 `masked_code` 执行防御性脱敏处理。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{PARCEL_WIDGET_INDEX, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data, ParcelItemSnapshot, ParcelWidgetSnapshot,
    primitives::{WidgetDrawCtx, draw_smart_text},
    rgba,
};

const ROUTE_STEPS: [&str; 4] = ["已揽收", "干线中", "派送中", "待取/签收"];

/// 对运单号执行防御性脱敏：仅保留首尾少量字符，中间统一替换为 `****`。
pub(crate) fn sanitize_masked_code(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.contains('*') || trimmed.contains('•') {
        return trimmed.to_string();
    }
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= 4 {
        return "****".to_string();
    }
    let prefix: String = if chars.len() >= 8 {
        chars[..2].iter().collect()
    } else {
        String::new()
    };
    let suffix: String = chars[chars.len() - 4..].iter().collect();
    format!("{prefix}****{suffix}")
}

/// 将进度百分比（0..=100）映射到 4 段路由节点索引 `0..=3`。
pub(crate) fn active_step_index(progress_pct: u8) -> usize {
    match progress_pct.min(100) {
        0..=24 => 0,
        25..=59 => 1,
        60..=94 => 2,
        _ => 3,
    }
}

/// 提取快递平台简称（优先使用 `carrier_short`，否则从 `carrier` 推导）。
pub(crate) fn carrier_short(item: &ParcelItemSnapshot) -> String {
    let s = item.carrier_short.trim();
    if !s.is_empty() {
        return s.to_string();
    }
    let c = item.carrier.trim();
    if c.contains("顺丰") {
        "顺丰".to_string()
    } else if c.contains("京东") {
        "京东".to_string()
    } else if c.contains("驿站") || c.contains("菜鸟") {
        "驿站".to_string()
    } else {
        let short: String = c.chars().take(2).collect();
        if short.is_empty() {
            "快递".to_string()
        } else {
            short
        }
    }
}

/// 按首次出现顺序统计各平台包裹数量。
pub(crate) fn distinct_carriers(items: &[ParcelItemSnapshot]) -> Vec<(String, usize)> {
    let mut out: Vec<(String, usize)> = Vec::new();
    for item in items {
        let short = carrier_short(item);
        if let Some((_, count)) = out.iter_mut().find(|(k, _)| k == &short) {
            *count += 1;
        } else {
            out.push((short, 1));
        }
    }
    out
}

/// 挑选最多 2 件关联包裹（优先同平台其他包裹，再补充其他平台包裹）。
pub(crate) fn pick_siblings<'a>(
    items: &'a [ParcelItemSnapshot],
    global_idx: usize,
) -> Vec<(usize, &'a ParcelItemSnapshot)> {
    let Some(cur) = items.get(global_idx) else {
        return Vec::new();
    };
    let cur_short = carrier_short(cur);
    let mut out = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if i != global_idx && carrier_short(item) == cur_short {
            out.push((i, item));
            if out.len() == 2 {
                return out;
            }
        }
    }
    for (i, item) in items.iter().enumerate() {
        if i != global_idx && carrier_short(item) != cur_short {
            out.push((i, item));
            if out.len() == 2 {
                return out;
            }
        }
    }
    out
}

/// 按平台简称筛选包裹（`"all"` 或空字符串返回全部）。
pub(crate) fn filter_items<'a>(
    items: &'a [ParcelItemSnapshot],
    filter: &str,
) -> Vec<(usize, &'a ParcelItemSnapshot)> {
    let f = filter.trim();
    if f.is_empty() || f.eq_ignore_ascii_case("all") {
        items.iter().enumerate().collect()
    } else {
        items
            .iter()
            .enumerate()
            .filter(|(_, item)| carrier_short(item) == f)
            .collect()
    }
}

fn accent_rgb(ctx: &WidgetDrawCtx) -> [u8; 3] {
    if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else {
        ctx.theme.accent.primary
    }
}

fn accent_soft(ctx: &WidgetDrawCtx) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    if ctx.is_monochrome() {
        ctx.ink(if ctx.light { 0.08 } else { 0.14 })
    } else {
        ctx.accent_primary(if ctx.light { 0.12 } else { 0.18 })
    }
}

fn chip_bg(ctx: &WidgetDrawCtx) -> windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
    ctx.ink(if ctx.light { 0.06 } else { 0.10 })
}

fn stage_text(item: &ParcelItemSnapshot) -> &str {
    let s = item.stage_label.trim();
    if !s.is_empty() {
        s
    } else {
        ROUTE_STEPS[active_step_index(item.progress_pct)]
    }
}

fn item_title(item: &ParcelItemSnapshot) -> String {
    let t = item.item_title.trim();
    if !t.is_empty() {
        t.to_string()
    } else {
        let masked = sanitize_masked_code(&item.masked_code);
        if masked.is_empty() {
            "在途包裹".to_string()
        } else {
            masked
        }
    }
}

/// 绘制紧凑 4 节点横向迷你物流条。
fn draw_mini_route(
    ctx: &WidgetDrawCtx,
    left: f32,
    y: f32,
    width: f32,
    progress_pct: u8,
) -> Result<()> {
    let pad = 4.0;
    let x0 = left + pad;
    let x1 = (left + width - pad).max(x0 + 1.0);
    let span = x1 - x0;
    let active_idx = active_step_index(progress_pct);
    let ratio = active_idx as f32 / 3.0;
    let accent = accent_rgb(ctx);

    ctx.canvas.stroke_line(
        D2D_POINT_2F { x: x0, y },
        D2D_POINT_2F { x: x1, y },
        1.5,
        ctx.ink(if ctx.light { 0.12 } else { 0.18 }),
    )?;
    if ratio > 0.0 {
        ctx.canvas.stroke_line(
            D2D_POINT_2F { x: x0, y },
            D2D_POINT_2F {
                x: x0 + span * ratio,
                y,
            },
            1.5,
            rgba(accent, 0.96),
        )?;
    }
    for i in 0..4 {
        let cx = x0 + span * (i as f32 / 3.0);
        let reached = i <= active_idx;
        let current = i == active_idx;
        let r = if current { 3.8 } else { 2.8 };
        let fill = if reached {
            rgba(accent, 0.98)
        } else {
            ctx.ink(if ctx.light { 0.18 } else { 0.24 })
        };
        ctx.canvas.fill_circle(D2D_POINT_2F { x: cx, y }, r, fill)?;
    }
    Ok(())
}

// 快递服务可能把取件凭证附在时效说明中，整段隐藏以免泄露。
fn safe_eta(text: &str) -> &str {
    if ["取件码", "提货码", "取货码", "验证码"].iter().any(|key| text.contains(key)) {
        "取件信息已隐藏"
    } else {
        text.trim()
    }
}

#[test]
fn pickup_codes_never_appear_in_eta() {
    assert_eq!(safe_eta("今日 17:00 取件码 3-204"), "取件信息已隐藏");
    assert_eq!(safe_eta(" 今日 17:00 "), "今日 17:00");
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let _style = resolve_known_style_variant(PARCEL_WIDGET_INDEX, ctx.style_variant);
    let Some(snap) = data.parcel else {
        return draw_empty(ctx);
    };
    if snap.items.is_empty() {
        return draw_empty(ctx);
    }

    let total = snap.items.len();
    let idx = snap.active_index % total;
    let cur = &snap.items[idx];

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, cur, idx, total),
        WidgetSizeClass::Square => draw_square(ctx, snap, cur, idx, total),
        _ => draw_medium(ctx, snap, cur, idx, total),
    }
}

fn draw_empty(ctx: &WidgetDrawCtx) -> Result<()> {
    let c = ctx.layout.content;
    let mid_y = (c.top + c.bottom) * 0.5;
    ctx.canvas.label(
        "暂无在途快递",
        D2D_RECT_F {
            left: c.left,
            top: mid_y - 18.0,
            right: c.right,
            bottom: mid_y,
        },
        13.0,
        ctx.ink(0.90),
    )?;
    ctx.canvas.label_regular(
        "绑定的手机号暂无待收包裹",
        D2D_RECT_F {
            left: c.left,
            top: mid_y + 2.0,
            right: c.right,
            bottom: mid_y + 22.0,
        },
        11.0,
        ctx.muted(),
    )
}

fn draw_small(
    ctx: &WidgetDrawCtx,
    cur: &ParcelItemSnapshot,
    idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;
    let f = ctx.layout.footer;

    ctx.push_action("parcel.cycle", c);

    let carrier = if cur.carrier.trim().is_empty() {
        "快递追踪"
    } else {
        cur.carrier.trim()
    };
    draw_smart_text(
        ctx,
        carrier,
        D2D_RECT_F {
            left: h.left,
            top: h.top,
            right: h.right - 36.0,
            bottom: h.bottom,
        },
        12.0,
        true,
        1,
        ctx.ink(0.84),
    )?;
    ctx.canvas.label_right(
        &format!("{}/{}", idx + 1, total),
        D2D_RECT_F {
            left: h.right - 36.0,
            top: h.top,
            right: h.right,
            bottom: h.bottom,
        },
        11.0,
        ctx.muted(),
    )?;

    let route_y = h.bottom + 24.0;
    draw_mini_route(ctx, c.left, route_y, c.right - c.left, cur.progress_pct)?;

    draw_smart_text(
        ctx,
        &item_title(cur),
        D2D_RECT_F {
            left: c.left,
            top: route_y + 14.0,
            right: c.right,
            bottom: f.top - 4.0,
        },
        12.5,
        true,
        2,
        ctx.ink(0.92),
    )?;

    let foot = if !safe_eta(&cur.eta_hint).is_empty() {
        format!("{} · {}", stage_text(cur), safe_eta(&cur.eta_hint))
    } else {
        stage_text(cur).to_string()
    };
    draw_smart_text(ctx, &foot, f, 11.0, false, 1, ctx.muted())
}

fn draw_parcel_row(
    ctx: &WidgetDrawCtx,
    row_rect: D2D_RECT_F,
    item: &ParcelItemSnapshot,
    global_idx: usize,
    active: bool,
    show_badge: bool,
    route_w: f32,
) -> Result<()> {
    if active {
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: row_rect,
                radiusX: 6.0,
                radiusY: 6.0,
            },
            accent_soft(ctx),
        )?;
    }
    ctx.push_action(format!("parcel.select:{global_idx}"), row_rect);

    let short = carrier_short(item);
    let cy = (row_rect.top + row_rect.bottom) * 0.5;
    let badge_w = 30.0;
    let mut x = row_rect.left + 4.0;

    if show_badge {
        let badge_rect = D2D_RECT_F {
            left: x,
            top: cy - 8.0,
            right: x + badge_w,
            bottom: cy + 8.0,
        };
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: badge_rect,
                radiusX: 4.0,
                radiusY: 4.0,
            },
            chip_bg(ctx),
        )?;
        ctx.canvas.label(&short, badge_rect, 9.5, ctx.ink(0.80))?;
        x = badge_rect.right + 6.0;
    } else {
        ctx.canvas.label_left_regular(
            &short,
            D2D_RECT_F {
                left: x,
                top: row_rect.top,
                right: x + 26.0,
                bottom: row_rect.bottom,
            },
            10.0,
            ctx.muted(),
        )?;
        x += 28.0;
    }

    let eta_w = 72.0;
    let route_left = row_rect.right - eta_w - route_w - 8.0;
    let title_right = (route_left - 6.0).max(x + 28.0);
    let title_col = if active && !ctx.is_monochrome() {
        ctx.accent_primary(0.98)
    } else {
        ctx.ink(0.86)
    };
    draw_smart_text(
        ctx,
        &item_title(item),
        D2D_RECT_F {
            left: x,
            top: row_rect.top,
            right: title_right,
            bottom: row_rect.bottom,
        },
        11.0,
        active,
        1,
        title_col,
    )?;

    draw_mini_route(ctx, route_left, cy, route_w, item.progress_pct)?;

    ctx.canvas.label_right(
        safe_eta(&item.eta_hint),
        D2D_RECT_F {
            left: row_rect.right - eta_w,
            top: row_rect.top,
            right: row_rect.right - 4.0,
            bottom: row_rect.bottom,
        },
        10.0,
        ctx.muted(),
    )
}

fn draw_medium(
    ctx: &WidgetDrawCtx,
    snap: &ParcelWidgetSnapshot,
    cur: &ParcelItemSnapshot,
    global_idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let is_list = snap.list_mode;
    let cur_short = carrier_short(cur);
    let carriers = distinct_carriers(&snap.items);
    let same_carrier_indices: Vec<usize> = snap
        .items
        .iter()
        .enumerate()
        .filter(|(_, item)| carrier_short(item) == cur_short)
        .map(|(i, _)| i)
        .collect();
    let pos_in_carrier = same_carrier_indices
        .iter()
        .position(|&i| i == global_idx)
        .unwrap_or(0);

    let header_h = 21.0;
    let header_bottom = c.top + header_h;

    // [全部 N] 切换按钮
    let all_w = 50.0;
    let all_rect = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.left + all_w,
        bottom: header_bottom,
    };
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: all_rect,
            radiusX: 5.0,
            radiusY: 5.0,
        },
        if is_list {
            accent_soft(ctx)
        } else {
            chip_bg(ctx)
        },
    )?;
    let all_col = if is_list && !ctx.is_monochrome() {
        ctx.accent_primary(0.98)
    } else {
        ctx.ink(0.84)
    };
    ctx.canvas
        .label(&format!("全部 {total}"), all_rect, 10.5, all_col)?;
    ctx.push_action("parcel.toggle_list", all_rect);

    // 右侧控制区
    let right_limit = if is_list {
        let hint_rect = D2D_RECT_F {
            left: c.right - 74.0,
            top: c.top,
            right: c.right,
            bottom: header_bottom,
        };
        ctx.canvas
            .label_right("点击查看轨迹", hint_rect, 10.5, ctx.muted())?;
        hint_rect.left - 4.0
    } else {
        let next_rect = D2D_RECT_F {
            left: c.right - 16.0,
            top: c.top,
            right: c.right,
            bottom: header_bottom,
        };
        let count_rect = D2D_RECT_F {
            left: next_rect.left - 28.0,
            top: c.top,
            right: next_rect.left,
            bottom: header_bottom,
        };
        let prev_rect = D2D_RECT_F {
            left: count_rect.left - 16.0,
            top: c.top,
            right: count_rect.left,
            bottom: header_bottom,
        };
        ctx.canvas.label("‹", prev_rect, 12.5, ctx.muted())?;
        ctx.canvas.label(
            &format!("{}/{}", pos_in_carrier + 1, same_carrier_indices.len().max(1)),
            count_rect,
            10.5,
            ctx.muted(),
        )?;
        ctx.canvas.label("›", next_rect, 12.5, ctx.muted())?;
        ctx.push_action("parcel.same_carrier_prev", prev_rect);
        ctx.push_action("parcel.same_carrier_next", next_rect);
        prev_rect.left - 4.0
    };

    // 快递平台标签
    let mut tx = all_rect.right + 8.0;
    for (short, count) in carriers.iter().take(4) {
        let tw = 42.0;
        if tx + tw > right_limit {
            break;
        }
        let tab_rect = D2D_RECT_F {
            left: tx,
            top: c.top,
            right: tx + tw,
            bottom: header_bottom,
        };
        let active = !is_list && *short == cur_short;
        let col = if active {
            rgba(accent_rgb(ctx), 0.98)
        } else {
            ctx.ink(0.55)
        };
        draw_smart_text(
            ctx,
            &format!("{short} {count}"),
            tab_rect,
            10.5,
            active,
            1,
            col,
        )?;
        ctx.push_action(format!("parcel.carrier_cycle:{short}"), tab_rect);
        tx = tab_rect.right + 4.0;
    }

    // 头部分割线
    let div_y = header_bottom + 6.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: div_y,
        },
        1.0,
        ctx.hairline(),
    )?;

    if is_list {
        let list_top = div_y + 6.0;
        let row_h = 22.0;
        for (row_i, item) in snap.items.iter().take(4).enumerate() {
            let r_top = list_top + row_i as f32 * (row_h + 2.0);
            if r_top + row_h > c.bottom + 2.0 {
                break;
            }
            let rect = D2D_RECT_F {
                left: c.left,
                top: r_top,
                right: c.right,
                bottom: r_top + row_h,
            };
            draw_parcel_row(ctx, rect, item, row_i, row_i == global_idx, true, 40.0)?;
        }
        return Ok(());
    }

    // 详情区：当前包裹
    let det_top = div_y + 8.0;
    let masked = sanitize_masked_code(&cur.masked_code);
    let code_w = 88.0;
    draw_smart_text(
        ctx,
        &item_title(cur),
        D2D_RECT_F {
            left: c.left,
            top: det_top,
            right: c.right - code_w - 6.0,
            bottom: det_top + 18.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.94),
    )?;
    if !masked.is_empty() {
        ctx.canvas.label_right(
            &masked,
            D2D_RECT_F {
                left: c.right - code_w,
                top: det_top,
                right: c.right,
                bottom: det_top + 18.0,
            },
            10.5,
            ctx.muted(),
        )?;
    }

    let r2_top = det_top + 21.0;
    let r2_mid = r2_top + 9.0;
    draw_mini_route(ctx, c.left, r2_mid, 60.0, cur.progress_pct)?;
    let stage = stage_text(cur);
    let stage_left = c.left + 68.0;
    let stage_w = 48.0;
    ctx.canvas.label_left(
        stage,
        D2D_RECT_F {
            left: stage_left,
            top: r2_top,
            right: stage_left + stage_w,
            bottom: r2_top + 18.0,
        },
        10.5,
        rgba(accent_rgb(ctx), 0.98),
    )?;
    let eta_w = 78.0;
    let detail_left = stage_left + stage_w + 2.0;
    let detail_right = (c.right - eta_w - 4.0).max(detail_left + 12.0);
    if !cur.detail.trim().is_empty() {
        draw_smart_text(
            ctx,
            cur.detail.trim(),
            D2D_RECT_F {
                left: detail_left,
                top: r2_top,
                right: detail_right,
                bottom: r2_top + 18.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }
    ctx.canvas.label_right(
        safe_eta(&cur.eta_hint),
        D2D_RECT_F {
            left: c.right - eta_w,
            top: r2_top,
            right: c.right,
            bottom: r2_top + 18.0,
        },
        10.5,
        ctx.ink(0.84),
    )?;

    // 下方关联包裹分割线
    let mid_div_y = r2_top + 23.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: mid_div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: mid_div_y,
        },
        1.0,
        ctx.hairline(),
    )?;

    let siblings = pick_siblings(&snap.items, global_idx);
    let sib_h = 20.0;
    for (s_i, (orig_idx, item)) in siblings.iter().enumerate() {
        let top = mid_div_y + 5.0 + s_i as f32 * sib_h;
        if top + sib_h > c.bottom + 2.0 {
            break;
        }
        let rect = D2D_RECT_F {
            left: c.left,
            top,
            right: c.right,
            bottom: top + sib_h,
        };
        draw_parcel_row(ctx, rect, item, *orig_idx, false, false, 40.0)?;
    }
    Ok(())
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    snap: &ParcelWidgetSnapshot,
    cur: &ParcelItemSnapshot,
    global_idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;
    let carriers = distinct_carriers(&snap.items);
    let active_filter = snap.carrier_filter.trim();
    let is_all = active_filter.is_empty() || active_filter.eq_ignore_ascii_case("all");

    ctx.canvas.label_left(
        "快递追踪",
        D2D_RECT_F {
            left: h.left,
            top: h.top,
            right: h.left + 68.0,
            bottom: h.bottom,
        },
        12.5,
        ctx.ink(0.92),
    )?;

    // 右侧筛选胶囊（全部 + 各平台）
    let mut pills: Vec<(String, String, bool)> =
        vec![("all".to_string(), format!("全部 {total}"), is_all)];
    for (short, count) in carriers.iter().take(3) {
        pills.push((
            short.clone(),
            format!("{short} {count}"),
            !is_all && active_filter == short,
        ));
    }
    let mut px = h.right;
    for (key, label, active) in pills.into_iter().rev() {
        let pw = 44.0;
        let rect = D2D_RECT_F {
            left: px - pw,
            top: h.top + 1.0,
            right: px,
            bottom: h.bottom - 1.0,
        };
        if active {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect,
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                accent_soft(ctx),
            )?;
        }
        let col = if active && !ctx.is_monochrome() {
            ctx.accent_primary(0.98)
        } else {
            ctx.ink(0.68)
        };
        ctx.canvas.label(&label, rect, 10.0, col)?;
        ctx.push_action(format!("parcel.filter:{key}"), rect);
        px = rect.left - 4.0;
    }

    let top_div_y = h.bottom + 8.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: top_div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: top_div_y,
        },
        1.0,
        ctx.hairline(),
    )?;

    // 列表（最多 5 行）
    let filtered = filter_items(&snap.items, active_filter);
    let list_top = top_div_y + 10.0;
    let row_h = 28.0;
    for (r_i, (orig_idx, item)) in filtered.iter().take(5).enumerate() {
        let top = list_top + r_i as f32 * (row_h + 4.0);
        if top + row_h > c.bottom - 76.0 {
            break;
        }
        let rect = D2D_RECT_F {
            left: c.left,
            top,
            right: c.right,
            bottom: top + row_h,
        };
        draw_parcel_row(ctx, rect, item, *orig_idx, *orig_idx == global_idx, true, 42.0)?;
    }

    // 底部详情分割线
    let bot_div_y = c.bottom - 62.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: bot_div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: bot_div_y,
        },
        1.0,
        ctx.hairline(),
    )?;

    let r1_top = bot_div_y + 10.0;
    let title = format!(
        "{} · {}",
        if cur.carrier.trim().is_empty() {
            "快递"
        } else {
            cur.carrier.trim()
        },
        item_title(cur)
    );
    let masked = sanitize_masked_code(&cur.masked_code);
    let code_w = 88.0;
    draw_smart_text(
        ctx,
        &title,
        D2D_RECT_F {
            left: c.left,
            top: r1_top,
            right: c.right - code_w - 6.0,
            bottom: r1_top + 20.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.94),
    )?;
    if !masked.is_empty() {
        ctx.canvas.label_right(
            &masked,
            D2D_RECT_F {
                left: c.right - code_w,
                top: r1_top,
                right: c.right,
                bottom: r1_top + 20.0,
            },
            10.5,
            ctx.muted(),
        )?;
    }

    let r2_top = r1_top + 24.0;
    let r2_mid = r2_top + 9.0;
    draw_mini_route(ctx, c.left, r2_mid, 72.0, cur.progress_pct)?;
    let stage = stage_text(cur);
    let stage_left = c.left + 80.0;
    let stage_w = 52.0;
    ctx.canvas.label_left(
        stage,
        D2D_RECT_F {
            left: stage_left,
            top: r2_top,
            right: stage_left + stage_w,
            bottom: r2_top + 18.0,
        },
        10.5,
        rgba(accent_rgb(ctx), 0.98),
    )?;
    let eta_w = 80.0;
    let detail_left = stage_left + stage_w + 2.0;
    let detail_right = (c.right - eta_w - 4.0).max(detail_left + 12.0);
    if !cur.detail.trim().is_empty() {
        draw_smart_text(
            ctx,
            cur.detail.trim(),
            D2D_RECT_F {
                left: detail_left,
                top: r2_top,
                right: detail_right,
                bottom: r2_top + 18.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }
    ctx.canvas.label_right(
        safe_eta(&cur.eta_hint),
        D2D_RECT_F {
            left: c.right - eta_w,
            top: r2_top,
            right: c.right,
            bottom: r2_top + 18.0,
        },
        10.5,
        ctx.ink(0.84),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{cards::parcel, layout::compute_card_layout},
    };

    fn sample_items() -> Vec<ParcelItemSnapshot> {
        vec![
            ParcelItemSnapshot {
                carrier_short: "顺丰".into(),
                carrier: "顺丰速运".into(),
                item_title: "Studio Display 桌面支架".into(),
                masked_code: "SF149283749".into(),
                stage_label: "派送中".into(),
                progress_pct: 75,
                detail: "杭州西湖网点派送中".into(),
                eta_hint: "今日 18:00 前".into(),
            },
            ParcelItemSnapshot {
                carrier_short: "顺丰".into(),
                carrier: "顺丰速运".into(),
                item_title: "Mac mini 编织电源线".into(),
                masked_code: "SF****9102".into(),
                stage_label: "干线中".into(),
                progress_pct: 40,
                detail: "上海虹桥发出".into(),
                eta_hint: "明日 10:00 前".into(),
            },
            ParcelItemSnapshot {
                carrier_short: "京东".into(),
                carrier: "京东物流".into(),
                item_title: "无线机械键盘".into(),
                masked_code: "JD****2011".into(),
                stage_label: "干线中".into(),
                progress_pct: 40,
                detail: "杭州分拨中心".into(),
                eta_hint: "明日 12:00 前".into(),
            },
        ]
    }

    #[test]
    fn parcel_masks_full_codes_and_maps_steps() {
        assert_eq!(sanitize_masked_code(""), "");
        assert_eq!(sanitize_masked_code("SF****3749"), "SF****3749");
        assert_eq!(sanitize_masked_code("SF149283749"), "SF****3749");
        assert_eq!(sanitize_masked_code("1234"), "****");
        assert_eq!(active_step_index(0), 0);
        assert_eq!(active_step_index(40), 1);
        assert_eq!(active_step_index(75), 2);
        assert_eq!(active_step_index(100), 3);
    }

    #[test]
    fn parcel_groups_carriers_filters_and_picks_siblings() {
        let items = sample_items();
        let carriers = distinct_carriers(&items);
        assert_eq!(
            carriers,
            vec![("顺丰".to_string(), 2), ("京东".to_string(), 1)]
        );
        let siblings = pick_siblings(&items, 0);
        assert_eq!(siblings.len(), 2);
        assert_eq!(siblings[0].0, 1); // 优先同平台顺丰
        assert_eq!(siblings[1].0, 2); // 其次其他平台京东

        let jd = filter_items(&items, "京东");
        assert_eq!(jd.len(), 1);
        assert_eq!(jd[0].0, 2);
        assert_eq!(filter_items(&items, "all").len(), 3);
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn parcel_renders_small_medium_and_square() {
        let cfg = DesktopWidgets::default();
        let snap = ParcelWidgetSnapshot {
            items: sample_items(),
            active_index: 0,
            carrier_filter: "all".into(),
            list_mode: false,
        };
        for (size_class, [w, h]) in [
            (WidgetSizeClass::Small, [168.0, 168.0]),
            (WidgetSizeClass::Medium, [352.0, 168.0]),
            (WidgetSizeClass::Square, [352.0, 352.0]),
        ] {
            let surface = OffscreenSurface::new(w as u32, h as u32).unwrap();
            let mut pixels = vec![0u8; (w * h * 4.0) as usize];
            let theme = resolve_surface_theme(
                "liquid_glass",
                ThemePolarity::Dark,
                LocalWallpaperSample::fallback(false),
                65,
                None,
            );
            let layout = compute_card_layout(size_class, w, h);
            let data = Data {
                parcel: Some(&snap),
                ..Data::default()
            };
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    let ctx = WidgetDrawCtx::new(
                        canvas,
                        theme,
                        size_class,
                        "default",
                        w,
                        h,
                        layout.outer_radius,
                        layout,
                        false,
                        0.0,
                        None,
                    );
                    parcel::draw(&ctx, &cfg, &data)?;
                    Ok(())
                })
                .unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        }
    }
}
