//! 14 号组件：AI 额度看板（`default` 样式；`small` / `medium` / `square`）。
//!
//! 仅读取宿主脱敏快照 `data.ai_quota`，支持多平台周期限额同心圆环与余额计费展示；
//! 严禁显示 API 密钥、令牌或完整账号地址。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{AIQUOTA_WIDGET_INDEX, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    AiQuotaPlatformKind, AiQuotaPlatformSnapshot, AiQuotaRingRow, AiQuotaWidgetSnapshot, Data,
    primitives::{WidgetDrawCtx, draw_arc_gauge, draw_smart_text},
    rgba,
};

const RING_PALETTE: [[u8; 3]; 4] = [
    [78, 139, 255],
    [46, 212, 138],
    [255, 122, 133],
    [245, 183, 49],
];
const DANGER_RGB: [u8; 3] = [239, 68, 68];

/// 额度状态归类（不直接输出可能包含敏感信息的原始错误文本）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QuotaViewState {
    Unconfigured,
    Expired,
    Error,
    Warning,
    Normal,
}

/// 判断文本是否疑似包含密钥、令牌或完整邮箱地址。
pub(crate) fn looks_sensitive(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    lower.contains('@')
        || lower.contains("sk-")
        || lower.contains("bearer ")
        || lower.contains("api_key")
        || lower.contains("apikey")
        || lower.contains("secret")
        || lower.contains("token")
}

/// 返回可安全展示的平台名称（过滤敏感信息与空值）。
pub(crate) fn safe_provider_label(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || looks_sensitive(trimmed) {
        "AI 平台"
    } else {
        trimmed
    }
}

/// 返回可安全展示的周期行名称（过滤敏感信息与空值）。
pub(crate) fn safe_row_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || looks_sensitive(trimmed) {
        "周期额度"
    } else {
        trimmed
    }
}

/// 返回可安全展示的重置提示文案（过滤疑似敏感内容）。
pub(crate) fn safe_reset_hint(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() || looks_sensitive(trimmed) {
        "—"
    } else {
        trimmed
    }
}

/// 将单个平台快照归类为安全的渲染状态。
pub(crate) fn classify_platform_state(platform: &AiQuotaPlatformSnapshot) -> QuotaViewState {
    let status = platform.status.trim().to_ascii_lowercase();
    if status.contains("unconfigured")
        || status.contains("empty")
        || status == "未配置"
        || status == "未绑定"
    {
        return QuotaViewState::Unconfigured;
    }
    if status.contains("expired") || status.contains("过期") {
        return QuotaViewState::Expired;
    }
    if status.contains("error")
        || status.contains("unauthorized")
        || status.contains("invalid")
        || status.contains("fail")
        || status.contains("异常")
        || status.contains("失败")
    {
        return QuotaViewState::Error;
    }
    match &platform.kind {
        AiQuotaPlatformKind::Rings { rows } => {
            if rows.iter().any(|r| r.remaining_pct.min(100) <= 10) {
                QuotaViewState::Warning
            } else {
                QuotaViewState::Normal
            }
        }
        AiQuotaPlatformKind::Balance { low_warning, .. } => {
            if *low_warning {
                QuotaViewState::Warning
            } else {
                QuotaViewState::Normal
            }
        }
    }
}

/// 计算 Medium 头部滑动 3 标签窗口的起始索引。
pub(crate) fn sliding_tab_window(active_idx: usize, total: usize) -> (usize, usize) {
    if total == 0 {
        return (0, 0);
    }
    let idx = active_idx % total;
    let start = idx.saturating_sub(1).min(total.saturating_sub(3));
    let end = (start + 3).min(total);
    (start, end)
}

fn ring_color(ctx: &WidgetDrawCtx, idx: usize, row: &AiQuotaRingRow) -> [u8; 3] {
    if ctx.is_monochrome() {
        return ctx.theme.ink_rgb;
    }
    if row.remaining_pct.min(100) <= 10 {
        return DANGER_RGB;
    }
    row.color_rgb
        .unwrap_or(RING_PALETTE[idx % RING_PALETTE.len()])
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

fn primary_metric_label(platform: &AiQuotaPlatformSnapshot) -> (String, bool) {
    match &platform.kind {
        AiQuotaPlatformKind::Balance {
            symbol,
            total,
            low_warning,
            ..
        } => (format!("{symbol}{total}"), *low_warning),
        AiQuotaPlatformKind::Rings { rows } => {
            if let Some(lead) = rows.first() {
                let pct = lead.remaining_pct.min(100);
                (format!("{pct}%"), pct <= 10)
            } else {
                ("--".to_string(), false)
            }
        }
    }
}

/// 绘制同心进度环（用于详情视图 56/72/78px 与总览小图标 13/14px）。
fn draw_concentric_rings(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    size_px: f32,
    rows: &[AiQuotaRingRow],
) -> Result<()> {
    let stroke_w = if size_px > 60.0 {
        5.5
    } else if size_px > 30.0 {
        4.0
    } else {
        2.2
    };
    let gap = if size_px > 60.0 {
        7.5
    } else if size_px > 30.0 {
        5.5
    } else {
        3.0
    };
    let max_rings = if size_px > 30.0 { 4 } else { 2 };

    for (i, row) in rows.iter().take(max_rings).enumerate() {
        let radius = size_px * 0.5 - stroke_w - (i as f32) * gap;
        if radius <= 2.5 {
            break;
        }
        let ratio = (f32::from(row.remaining_pct.min(100)) / 100.0).clamp(0.0, 1.0);
        let col = ring_color(ctx, i, row);
        if size_px > 30.0 {
            draw_arc_gauge(ctx, center, radius, stroke_w, ratio, col)?;
        } else {
            ctx.canvas.stroke_circle(
                center,
                radius,
                stroke_w,
                ctx.ink(if ctx.light { 0.12 } else { 0.16 }),
            )?;
            let sweep = ratio * 360.0;
            if sweep > 1.0 {
                ctx.canvas
                    .stroke_arc(center, radius, -90.0, sweep, stroke_w, rgba(col, 0.96))?;
            }
        }
    }
    Ok(())
}

/// 在网格单元格左侧绘制迷你图标（圆环或币种圆标）。
fn draw_platform_mini_icon(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    size_px: f32,
    platform: &AiQuotaPlatformSnapshot,
) -> Result<()> {
    match &platform.kind {
        AiQuotaPlatformKind::Rings { rows } => {
            draw_concentric_rings(ctx, center, size_px, rows)
        }
        AiQuotaPlatformKind::Balance { symbol, .. } => {
            let r = size_px * 0.5;
            ctx.canvas.fill_circle(center, r, chip_bg(ctx))?;
            let rect = D2D_RECT_F {
                left: center.x - r,
                top: center.y - r,
                right: center.x + r,
                bottom: center.y + r,
            };
            let sym = if symbol.trim().is_empty() {
                "$"
            } else {
                symbol.trim()
            };
            let col = if ctx.is_monochrome() {
                ctx.muted()
            } else {
                ctx.accent_primary(0.96)
            };
            ctx.canvas.label(sym, rect, 9.0, col)
        }
    }
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let _style = resolve_known_style_variant(AIQUOTA_WIDGET_INDEX, ctx.style_variant);
    let Some(snap) = data.ai_quota else {
        return draw_empty(ctx);
    };
    if snap.platforms.is_empty() {
        return draw_empty(ctx);
    }

    let total = snap.platforms.len();
    let idx = snap.active_index % total;
    let cur = &snap.platforms[idx];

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
        "未绑定 AI 平台",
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
        "连接订阅或 API 密钥后查看实时额度",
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
    cur: &AiQuotaPlatformSnapshot,
    idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;
    let f = ctx.layout.footer;
    let label = safe_provider_label(&cur.label);
    let state = classify_platform_state(cur);

    ctx.push_action("aiquota.cycle", c);

    draw_smart_text(
        ctx,
        label,
        D2D_RECT_F {
            left: h.left,
            top: h.top,
            right: h.right - 36.0,
            bottom: h.bottom,
        },
        12.0,
        true,
        1,
        ctx.ink(0.86),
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

    match &cur.kind {
        AiQuotaPlatformKind::Balance {
            currency,
            total: total_val,
            gift,
            topup,
            low_warning,
            ..
        } => {
            ctx.canvas.label_left_regular(
                "可用余额",
                D2D_RECT_F {
                    left: c.left,
                    top: h.bottom + 14.0,
                    right: c.right,
                    bottom: h.bottom + 30.0,
                },
                11.0,
                ctx.muted(),
            )?;
            let val_col = if !ctx.is_monochrome() && *low_warning {
                rgba(DANGER_RGB, 0.96)
            } else {
                ctx.ink(0.95)
            };
            let display = if currency.trim().is_empty() {
                total_val.clone()
            } else {
                format!("{total_val} {currency}")
            };
            draw_smart_text(
                ctx,
                &display,
                D2D_RECT_F {
                    left: c.left,
                    top: h.bottom + 30.0,
                    right: c.right,
                    bottom: f.top - 10.0,
                },
                24.0,
                true,
                1,
                val_col,
            )?;
            draw_smart_text(
                ctx,
                &format!("充值 {topup} · 赠送 {gift}"),
                f,
                11.0,
                false,
                1,
                ctx.muted(),
            )?;
        }
        AiQuotaPlatformKind::Rings { rows } => {
            let mid_y = (h.bottom + f.top) * 0.5;
            let ring_sz = 56.0;
            draw_concentric_rings(
                ctx,
                D2D_POINT_2F {
                    x: c.left + ring_sz * 0.5,
                    y: mid_y,
                },
                ring_sz,
                rows,
            )?;
            let right_left = c.left + ring_sz + 8.0;
            if let Some(lead) = rows.first() {
                let pct = lead.remaining_pct.min(100);
                let pct_col = match state {
                    QuotaViewState::Error => rgba(DANGER_RGB, 0.96),
                    _ if !ctx.is_monochrome() && pct <= 10 => rgba(DANGER_RGB, 0.96),
                    _ => ctx.ink(0.95),
                };
                let num_text = match state {
                    QuotaViewState::Expired => "过期".to_string(),
                    QuotaViewState::Error => "异常".to_string(),
                    _ => format!("{pct}%"),
                };
                ctx.canvas.label_right(
                    &num_text,
                    D2D_RECT_F {
                        left: right_left,
                        top: mid_y - 20.0,
                        right: c.right,
                        bottom: mid_y + 6.0,
                    },
                    22.0,
                    pct_col,
                )?;
                draw_smart_text(
                    ctx,
                    safe_row_name(&lead.name),
                    D2D_RECT_F {
                        left: right_left,
                        top: mid_y + 8.0,
                        right: c.right,
                        bottom: mid_y + 24.0,
                    },
                    10.5,
                    false,
                    1,
                    ctx.muted(),
                )?;
                let foot_text = match state {
                    QuotaViewState::Expired => "授权已过期".to_string(),
                    QuotaViewState::Error => "读取异常".to_string(),
                    _ => format!("重置 {}", safe_reset_hint(&lead.reset_hint)),
                };
                draw_smart_text(ctx, &foot_text, f, 11.0, false, 1, ctx.muted())?;
            } else {
                ctx.canvas.label_right(
                    "--",
                    D2D_RECT_F {
                        left: right_left,
                        top: mid_y - 16.0,
                        right: c.right,
                        bottom: mid_y + 12.0,
                    },
                    22.0,
                    ctx.muted(),
                )?;
                draw_smart_text(ctx, "暂无窗口数据", f, 11.0, false, 1, ctx.muted())?;
            }
        }
    }
    Ok(())
}

fn draw_detail_body(
    ctx: &WidgetDrawCtx,
    area: D2D_RECT_F,
    cur: &AiQuotaPlatformSnapshot,
    ring_px: f32,
) -> Result<()> {
    let mid_y = (area.top + area.bottom) * 0.5;
    match &cur.kind {
        AiQuotaPlatformKind::Balance {
            currency,
            symbol,
            total,
            gift,
            topup,
            low_warning,
        } => {
            let chip_sz = 58.0f32.min((area.bottom - area.top - 4.0).max(40.0));
            let chip_rect = D2D_RECT_F {
                left: area.left,
                top: mid_y - chip_sz * 0.5,
                right: area.left + chip_sz,
                bottom: mid_y + chip_sz * 0.5,
            };
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: chip_rect,
                    radiusX: 12.0,
                    radiusY: 12.0,
                },
                chip_bg(ctx),
            )?;
            let sym = if symbol.trim().is_empty() {
                "$"
            } else {
                symbol.trim()
            };
            let sym_col = if ctx.is_monochrome() {
                ctx.muted()
            } else {
                ctx.accent_primary(0.96)
            };
            ctx.canvas.label(
                sym,
                D2D_RECT_F {
                    left: chip_rect.left,
                    top: chip_rect.top + 8.0,
                    right: chip_rect.right,
                    bottom: chip_rect.top + chip_sz * 0.58,
                },
                20.0,
                sym_col,
            )?;
            draw_smart_text(
                ctx,
                safe_provider_label(&cur.label),
                D2D_RECT_F {
                    left: chip_rect.left + 4.0,
                    top: chip_rect.top + chip_sz * 0.58,
                    right: chip_rect.right - 4.0,
                    bottom: chip_rect.bottom - 6.0,
                },
                10.0,
                true,
                1,
                ctx.ink(0.84),
            )?;

            let text_left = chip_rect.right + 14.0;
            let row_h = 16.0;
            let top_y = (mid_y - 34.0).max(area.top);
            ctx.canvas.label_left_regular(
                "可用余额 · 金额计费",
                D2D_RECT_F {
                    left: text_left,
                    top: top_y,
                    right: area.right,
                    bottom: top_y + 14.0,
                },
                10.5,
                ctx.muted(),
            )?;
            let val_col = if !ctx.is_monochrome() && *low_warning {
                rgba(DANGER_RGB, 0.96)
            } else {
                ctx.ink(0.95)
            };
            let total_text = if currency.trim().is_empty() {
                total.clone()
            } else {
                format!("{total} {currency}")
            };
            draw_smart_text(
                ctx,
                &total_text,
                D2D_RECT_F {
                    left: text_left,
                    top: top_y + 14.0,
                    right: area.right,
                    bottom: top_y + 44.0,
                },
                24.0,
                true,
                1,
                val_col,
            )?;
            let r1_top = top_y + 44.0;
            ctx.canvas.label_left_regular(
                "赠送余额",
                D2D_RECT_F {
                    left: text_left,
                    top: r1_top,
                    right: area.right - 90.0,
                    bottom: r1_top + row_h,
                },
                10.5,
                ctx.muted(),
            )?;
            ctx.canvas.label_right(
                &format!("{gift} {currency}"),
                D2D_RECT_F {
                    left: area.right - 90.0,
                    top: r1_top,
                    right: area.right,
                    bottom: r1_top + row_h,
                },
                10.5,
                ctx.ink(0.76),
            )?;
            let r2_top = r1_top + row_h;
            ctx.canvas.label_left_regular(
                "充值余额",
                D2D_RECT_F {
                    left: text_left,
                    top: r2_top,
                    right: area.right - 90.0,
                    bottom: r2_top + row_h,
                },
                10.5,
                ctx.muted(),
            )?;
            ctx.canvas.label_right(
                &format!("{topup} {currency}"),
                D2D_RECT_F {
                    left: area.right - 90.0,
                    top: r2_top,
                    right: area.right,
                    bottom: r2_top + row_h,
                },
                10.5,
                ctx.ink(0.76),
            )?;
        }
        AiQuotaPlatformKind::Rings { rows } => {
            let eff_ring = ring_px.min((area.bottom - area.top).max(40.0));
            draw_concentric_rings(
                ctx,
                D2D_POINT_2F {
                    x: area.left + eff_ring * 0.5,
                    y: mid_y,
                },
                eff_ring,
                rows,
            )?;
            let list_left = area.left + eff_ring + 14.0;
            let count = rows.len().min(4);
            if count == 0 {
                ctx.canvas.label_left_regular(
                    "暂无周期限额数据",
                    D2D_RECT_F {
                        left: list_left,
                        top: mid_y - 10.0,
                        right: area.right,
                        bottom: mid_y + 10.0,
                    },
                    11.5,
                    ctx.muted(),
                )?;
                return Ok(());
            }
            let row_h = 19.0;
            let block_h = count as f32 * row_h;
            let start_y = mid_y - block_h * 0.5;
            let reset_w = 72.0;
            let pct_w = 34.0;
            for (i, row) in rows.iter().take(4).enumerate() {
                let y = start_y + i as f32 * row_h;
                let col = rgba(ring_color(ctx, i, row), 0.96);
                let name_right = (area.right - reset_w - pct_w - 6.0).max(list_left + 40.0);
                draw_smart_text(
                    ctx,
                    safe_row_name(&row.name),
                    D2D_RECT_F {
                        left: list_left,
                        top: y,
                        right: name_right,
                        bottom: y + row_h,
                    },
                    11.0,
                    true,
                    1,
                    col,
                )?;
                ctx.canvas.label_right(
                    &format!("{}%", row.remaining_pct.min(100)),
                    D2D_RECT_F {
                        left: area.right - reset_w - pct_w - 4.0,
                        top: y,
                        right: area.right - reset_w - 4.0,
                        bottom: y + row_h,
                    },
                    11.0,
                    ctx.ink(0.92),
                )?;
                ctx.canvas.label_right(
                    safe_reset_hint(&row.reset_hint),
                    D2D_RECT_F {
                        left: area.right - reset_w,
                        top: y,
                        right: area.right,
                        bottom: y + row_h,
                    },
                    10.5,
                    ctx.muted(),
                )?;
            }
        }
    }
    Ok(())
}

fn draw_overview_grid(
    ctx: &WidgetDrawCtx,
    area: D2D_RECT_F,
    platforms: &[AiQuotaPlatformSnapshot],
    active_idx: usize,
    highlight_active: bool,
    icon_px: f32,
    row_h: f32,
) -> Result<()> {
    let col_gap = 10.0;
    let col_w = ((area.right - area.left - col_gap) * 0.5).max(80.0);
    let max_items = platforms.len().min(8);

    for (i, platform) in platforms.iter().take(max_items).enumerate() {
        let col_i = i % 2;
        let row_i = i / 2;
        let left = area.left + (col_i as f32) * (col_w + col_gap);
        let top = area.top + (row_i as f32) * (row_h + 4.0);
        if top + row_h > area.bottom + 2.0 {
            break;
        }
        let cell = D2D_RECT_F {
            left,
            top,
            right: left + col_w,
            bottom: top + row_h,
        };
        let active = highlight_active && i == active_idx;
        if active {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: cell,
                    radiusX: 7.0,
                    radiusY: 7.0,
                },
                accent_soft(ctx),
            )?;
        }
        ctx.push_action(format!("aiquota.select:{i}"), cell);

        let cy = (cell.top + cell.bottom) * 0.5;
        draw_platform_mini_icon(
            ctx,
            D2D_POINT_2F {
                x: cell.left + 6.0 + icon_px * 0.5,
                y: cy,
            },
            icon_px,
            platform,
        )?;
        let (metric, low) = primary_metric_label(platform);
        let metric_w = 48.0;
        let label_left = cell.left + 6.0 + icon_px + 6.0;
        let label_right = (cell.right - metric_w - 4.0).max(label_left + 20.0);
        let label_col = if active && !ctx.is_monochrome() {
            ctx.accent_primary(0.98)
        } else {
            ctx.ink(0.88)
        };
        draw_smart_text(
            ctx,
            safe_provider_label(&platform.label),
            D2D_RECT_F {
                left: label_left,
                top: cell.top,
                right: label_right,
                bottom: cell.bottom,
            },
            11.0,
            active,
            1,
            label_col,
        )?;
        let metric_col = if !ctx.is_monochrome() && low {
            rgba(DANGER_RGB, 0.96)
        } else {
            ctx.ink(0.82)
        };
        ctx.canvas.label_right(
            &metric,
            D2D_RECT_F {
                left: cell.right - metric_w,
                top: cell.top,
                right: cell.right - 6.0,
                bottom: cell.bottom,
            },
            10.5,
            metric_col,
        )?;
    }
    Ok(())
}

fn draw_medium(
    ctx: &WidgetDrawCtx,
    snap: &AiQuotaWidgetSnapshot,
    cur: &AiQuotaPlatformSnapshot,
    idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let is_overview = snap.overview_mode;
    let header_h = 22.0;
    let header_bottom = c.top + header_h;

    // [全部] 按钮
    let all_rect = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.left + 38.0,
        bottom: header_bottom,
    };
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: all_rect,
            radiusX: 5.0,
            radiusY: 5.0,
        },
        if is_overview {
            accent_soft(ctx)
        } else {
            chip_bg(ctx)
        },
    )?;
    let all_col = if is_overview && !ctx.is_monochrome() {
        ctx.accent_primary(0.98)
    } else {
        ctx.ink(0.84)
    };
    ctx.canvas.label("全部", all_rect, 11.0, all_col)?;
    ctx.push_action("aiquota.toggle_overview", all_rect);

    // 上一平台 `<`
    let prev_rect = D2D_RECT_F {
        left: all_rect.right + 4.0,
        top: c.top,
        right: all_rect.right + 20.0,
        bottom: header_bottom,
    };
    ctx.canvas.label("‹", prev_rect, 13.0, ctx.muted())?;
    ctx.push_action("aiquota.prev", prev_rect);

    // 右侧计数
    let count_w = 48.0;
    let count_rect = D2D_RECT_F {
        left: c.right - count_w,
        top: c.top,
        right: c.right,
        bottom: header_bottom,
    };
    let count_text = if is_overview {
        format!("{total} 平台")
    } else {
        format!("{}/{}", idx + 1, total)
    };
    ctx.canvas
        .label_right(&count_text, count_rect, 10.5, ctx.muted())?;

    // 下一平台 `>`
    let next_rect = D2D_RECT_F {
        left: count_rect.left - 18.0,
        top: c.top,
        right: count_rect.left - 2.0,
        bottom: header_bottom,
    };
    ctx.canvas.label("›", next_rect, 13.0, ctx.muted())?;
    ctx.push_action("aiquota.next", next_rect);

    // 滑动 3 标签窗口
    let tabs_left = prev_rect.right + 2.0;
    let tabs_right = (next_rect.left - 2.0).max(tabs_left + 30.0);
    let (win_start, win_end) = sliding_tab_window(idx, total);
    let tab_count = (win_end - win_start).max(1);
    let tab_w = (tabs_right - tabs_left) / tab_count as f32;
    for (slot_i, p_idx) in (win_start..win_end).enumerate() {
        let p = &snap.platforms[p_idx];
        let tab_rect = D2D_RECT_F {
            left: tabs_left + slot_i as f32 * tab_w,
            top: c.top,
            right: tabs_left + (slot_i + 1) as f32 * tab_w - 2.0,
            bottom: header_bottom,
        };
        let active = !is_overview && p_idx == idx;
        let col = if active {
            if ctx.is_monochrome() {
                ctx.ink(0.95)
            } else {
                ctx.accent_primary(0.98)
            }
        } else {
            ctx.ink(0.55)
        };
        draw_smart_text(
            ctx,
            safe_provider_label(&p.label),
            tab_rect,
            11.0,
            active,
            1,
            col,
        )?;
        ctx.push_action(format!("aiquota.select:{p_idx}"), tab_rect);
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

    let body = D2D_RECT_F {
        left: c.left,
        top: div_y + 8.0,
        right: c.right,
        bottom: c.bottom,
    };
    if is_overview {
        draw_overview_grid(ctx, body, &snap.platforms, idx, false, 13.0, 20.0)
    } else {
        draw_detail_body(ctx, body, cur, 72.0)
    }
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    snap: &AiQuotaWidgetSnapshot,
    cur: &AiQuotaPlatformSnapshot,
    idx: usize,
    total: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;

    ctx.canvas.label_left("AI 额度总览", h, 12.5, ctx.ink(0.92))?;
    ctx.canvas
        .label_right(&format!("{total} 个平台"), h, 11.0, ctx.muted())?;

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

    // 上半区：最多 8 平台 2 列网格
    let grid_area = D2D_RECT_F {
        left: c.left,
        top: top_div_y + 10.0,
        right: c.right,
        bottom: c.bottom - 134.0,
    };
    draw_overview_grid(ctx, grid_area, &snap.platforms, idx, true, 14.0, 26.0)?;

    // 下半区分割线
    let bot_div_y = c.bottom - 122.0;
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

    let sub_h = D2D_RECT_F {
        left: c.left,
        top: bot_div_y + 10.0,
        right: c.right,
        bottom: bot_div_y + 28.0,
    };
    let title_col = if ctx.is_monochrome() {
        ctx.ink(0.94)
    } else {
        ctx.accent_primary(0.98)
    };
    draw_smart_text(
        ctx,
        safe_provider_label(&cur.label),
        D2D_RECT_F {
            left: sub_h.left,
            top: sub_h.top,
            right: sub_h.right - 72.0,
            bottom: sub_h.bottom,
        },
        12.0,
        true,
        1,
        title_col,
    )?;
    let mode_text = match &cur.kind {
        AiQuotaPlatformKind::Balance { .. } => "金额计费",
        AiQuotaPlatformKind::Rings { .. } => "周期限额",
    };
    ctx.canvas
        .label_right(mode_text, sub_h, 11.0, ctx.muted())?;

    let detail_area = D2D_RECT_F {
        left: c.left,
        top: sub_h.bottom + 6.0,
        right: c.right,
        bottom: c.bottom,
    };
    draw_detail_body(ctx, detail_area, cur, 78.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{cards::aiquota, layout::compute_card_layout},
    };

    #[test]
    fn quota_sanitizes_sensitive_strings_and_classifies_states() {
        assert_eq!(safe_provider_label("sk-1234567890abcdef"), "AI 平台");
        assert_eq!(safe_provider_label("user@example.com"), "AI 平台");
        assert_eq!(safe_provider_label("OpenAI"), "OpenAI");
        assert_eq!(safe_reset_hint("Bearer eyJabc"), "—");
        assert_eq!(safe_reset_hint(""), "—");
        assert_eq!(safe_row_name("api_key_secret"), "周期额度");

        let warn = AiQuotaPlatformSnapshot {
            label: "Claude".into(),
            status: "ok".into(),
            kind: AiQuotaPlatformKind::Rings {
                rows: vec![AiQuotaRingRow {
                    name: "5h".into(),
                    remaining_pct: 6,
                    reset_hint: "14天后重置".into(),
                    color_rgb: None,
                }],
            },
        };
        assert_eq!(classify_platform_state(&warn), QuotaViewState::Warning);

        let expired = AiQuotaPlatformSnapshot {
            label: "Gemini".into(),
            status: "expired".into(),
            kind: AiQuotaPlatformKind::Rings { rows: vec![] },
        };
        assert_eq!(classify_platform_state(&expired), QuotaViewState::Expired);

        let err = AiQuotaPlatformSnapshot {
            label: "OpenAI".into(),
            status: "error: sk-secret-leak".into(),
            kind: AiQuotaPlatformKind::Balance {
                currency: "USD".into(),
                symbol: "$".into(),
                total: "0.00".into(),
                gift: "0.00".into(),
                topup: "0.00".into(),
                low_warning: true,
            },
        };
        assert_eq!(classify_platform_state(&err), QuotaViewState::Error);
    }

    #[test]
    fn quota_sliding_window_and_metrics() {
        assert_eq!(sliding_tab_window(0, 0), (0, 0));
        assert_eq!(sliding_tab_window(0, 2), (0, 2));
        assert_eq!(sliding_tab_window(0, 7), (0, 3));
        assert_eq!(sliding_tab_window(1, 7), (0, 3));
        assert_eq!(sliding_tab_window(3, 7), (2, 5));
        assert_eq!(sliding_tab_window(6, 7), (4, 7));

        let bal = AiQuotaPlatformSnapshot {
            label: "DeepSeek".into(),
            status: "ok".into(),
            kind: AiQuotaPlatformKind::Balance {
                currency: "CNY".into(),
                symbol: "¥".into(),
                total: "9.16".into(),
                gift: "0.00".into(),
                topup: "9.16".into(),
                low_warning: false,
            },
        };
        assert_eq!(primary_metric_label(&bal), ("¥9.16".to_string(), false));
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn aiquota_renders_small_medium_and_square() {
        let cfg = DesktopWidgets::default();
        let snap = AiQuotaWidgetSnapshot {
            platforms: vec![
                AiQuotaPlatformSnapshot {
                    label: "Antigravity".into(),
                    status: "ok".into(),
                    kind: AiQuotaPlatformKind::Rings {
                        rows: vec![
                            AiQuotaRingRow {
                                name: "Claude/GPT 本周".into(),
                                remaining_pct: 50,
                                reset_hint: "01-03 05:01".into(),
                                color_rgb: None,
                            },
                            AiQuotaRingRow {
                                name: "Gemini 5 小时".into(),
                                remaining_pct: 77,
                                reset_hint: "12-30 06:41".into(),
                                color_rgb: None,
                            },
                        ],
                    },
                },
                AiQuotaPlatformSnapshot {
                    label: "DeepSeek".into(),
                    status: "ok".into(),
                    kind: AiQuotaPlatformKind::Balance {
                        currency: "CNY".into(),
                        symbol: "¥".into(),
                        total: "9.16".into(),
                        gift: "0.00".into(),
                        topup: "9.16".into(),
                        low_warning: false,
                    },
                },
            ],
            active_index: 0,
            overview_mode: false,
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
                ThemePolarity::Light,
                LocalWallpaperSample::fallback(true),
                65,
                None,
            );
            let layout = compute_card_layout(size_class, w, h);
            let data = Data {
                ai_quota: Some(&snap),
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
                        true,
                        0.0,
                        None,
                    );
                    aiquota::draw(&ctx, &cfg, &data)?;
                    Ok(())
                })
                .unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        }
    }
}
