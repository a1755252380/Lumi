//! 3 号组件：倒数日。
//!
//! P5A 样式变体（通过 `resolve_known_style_variant(3, ctx.style_variant)` 安全回退）：
//! - `milestone`（默认）：杂志化大数字焦点 + 精密进度细条 + 副列表
//! - `days_badge`：醒目圆角天数徽章卡片
//! - `ticket_stamp`：纪念票券/登机牌虚线裁切版式
//!
//! `Medium` / `Square` / `Wide` 主区域优先展示最近的倒数日，副区域展示其他所有倒数日。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{CountdownItem, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data, days_until,
    icons::{VectorIcon, draw_vector_icon},
    layout::{split_horizontal, split_vertical},
    primitives::{
        WidgetDrawCtx, draw_linear_meter, draw_smart_text, draw_sub_card, draw_sub_card_alpha,
    },
};

/// 规范化倒数日样式变体 ID（未知值安全回退到 `milestone`）。
pub fn resolve_countdown_style(raw: &str) -> &'static str {
    resolve_known_style_variant(3, raw)
}

struct CountdownSummary {
    prefix: &'static str,
    number: String,
    unit: &'static str,
    ratio: f32,
    is_today: bool,
    is_past: bool,
}

fn build_summary(target_date: &str) -> CountdownSummary {
    match days_until(target_date) {
        Some(0) => CountdownSummary {
            prefix: "今天",
            number: "0".into(),
            unit: "天",
            ratio: 1.0,
            is_today: true,
            is_past: false,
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
                is_past: false,
            }
        }
        Some(d) => CountdownSummary {
            prefix: "已过",
            number: format!("{}", d.unsigned_abs()),
            unit: "天",
            ratio: 1.0,
            is_today: false,
            is_past: true,
        },
        None => CountdownSummary {
            prefix: "倒数日",
            number: "—".into(),
            unit: "",
            ratio: 0.0,
            is_today: false,
            is_past: false,
        },
    }
}

/// 根据天数数字位数自适应缩放字号，避免 4 位数（如 `1284`）溢出裁切。
fn adaptive_number_font(base_font: f32, number: &str) -> f32 {
    let digits = number.chars().count();
    let scale = match digits {
        0..=2 => 1.0,
        3 => 0.88,
        4 => 0.72,
        _ => 0.60,
    };
    (base_font * scale).max(18.0)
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

fn summary_number_color(ctx: &WidgetDrawCtx, summary: &CountdownSummary) -> [u8; 3] {
    if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if summary.is_today {
        ctx.theme.accent.ok
    } else {
        ctx.theme.accent.primary
    }
}

fn draw_dashed_vertical_line(
    ctx: &WidgetDrawCtx,
    x: f32,
    top: f32,
    bottom: f32,
    dash: f32,
    gap: f32,
) -> Result<()> {
    let mut y = top;
    let col = ctx.hairline();
    while y < bottom {
        let seg_end = (y + dash).min(bottom);
        ctx.canvas.stroke_line(
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x, y: seg_end },
            1.0,
            col,
        )?;
        y += dash + gap;
    }
    Ok(())
}

fn draw_dashed_horizontal_line(
    ctx: &WidgetDrawCtx,
    left: f32,
    right: f32,
    y: f32,
    dash: f32,
    gap: f32,
) -> Result<()> {
    let mut x = left;
    let col = ctx.hairline();
    while x < right {
        let seg_end = (x + dash).min(right);
        ctx.canvas.stroke_line(
            D2D_POINT_2F { x, y },
            D2D_POINT_2F { x: seg_end, y },
            1.0,
            col,
        )?;
        x += dash + gap;
    }
    Ok(())
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let content = ctx.layout.content;
    let sorted = sort_countdown_items(&cfg.normalized_countdown_items());
    let style = resolve_countdown_style(ctx.style_variant);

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
    let accent_rgb = summary_number_color(ctx, &summary);
    let others: &[CountdownItem] = if sorted.len() > 1 {
        &sorted[1..]
    } else {
        &[]
    };

    match style {
        "days_badge" => draw_days_badge(
            ctx,
            content,
            cfg,
            sorted.len(),
            title,
            target_date,
            &summary,
            accent_rgb,
            others,
        ),
        "ticket_stamp" => draw_ticket_stamp(
            ctx,
            content,
            cfg,
            sorted.len(),
            title,
            target_date,
            &summary,
            accent_rgb,
            others,
        ),
        _ => match ctx.size_class {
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
        },
    }
}

// ============================================================================
// Style: days_badge — 醒目圆角天数徽章卡片
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_days_badge(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    total_items: usize,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    accent_rgb: [u8; 3],
    others: &[CountdownItem],
) -> Result<()> {
    let badge_fg = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else if summary.is_past {
        ctx.muted()
    } else {
        ctx.accent_primary(1.0)
    };

    match ctx.size_class {
        WidgetSizeClass::Small => {
            let sw_w = draw_countdown_switcher(ctx, cfg, total_items, content.right, content.top, 18.0)?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: content.left,
                    top: content.top,
                    right: (content.right - sw_w).max(content.left + 32.0),
                    bottom: content.top + 18.0,
                },
                11.0,
                true,
                1,
                ctx.muted(),
            )?;

            let badge_r = D2D_RECT_F {
                left: content.left,
                top: content.top + 24.0,
                right: content.right,
                bottom: (content.bottom - 42.0).max(content.top + 70.0),
            };
            draw_sub_card_alpha(ctx, badge_r, ctx.concentric_radius_for(badge_r).min(16.0), 0.94)?;
            let base = ((badge_r.bottom - badge_r.top) * 0.66).clamp(24.0, 44.0);
            let font = adaptive_number_font(base, &summary.number);
            let num_text = if summary.unit.is_empty() {
                summary.number.clone()
            } else {
                format!("{}{}", summary.number, summary.unit)
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(&num_text, badge_r, font, badge_fg)
            })?;

            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: content.left,
                    top: badge_r.bottom + 6.0,
                    right: content.right,
                    bottom: content.bottom - 16.0,
                },
                12.0,
                true,
                1,
                ctx.ink(0.95),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: content.left,
                        top: content.bottom - 15.0,
                        right: content.right,
                        bottom: content.bottom,
                    },
                    10.5,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            Ok(())
        }
        WidgetSizeClass::Banner => {
            let cols = split_horizontal(content, &[0.38, 0.62], ctx.layout.gap);
            let (badge_r, right_r) = (cols[0], cols[1]);
            draw_sub_card_alpha(ctx, badge_r, ctx.concentric_radius_for(badge_r).min(14.0), 0.94)?;
            let font = adaptive_number_font(30.0, &summary.number);
            let num_text = if summary.unit.is_empty() {
                summary.number.clone()
            } else {
                format!("{}{}", summary.number, summary.unit)
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(&num_text, badge_r, font, badge_fg)
            })?;

            let sw_w =
                draw_countdown_switcher(ctx, cfg, total_items, right_r.right, right_r.top + 4.0, 18.0)?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 4.0,
                    right: (right_r.right - sw_w).max(right_r.left + 32.0),
                    bottom: right_r.top + 22.0,
                },
                11.0,
                false,
                1,
                ctx.muted(),
            )?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: right_r.left,
                    top: right_r.top + 22.0,
                    right: right_r.right,
                    bottom: right_r.bottom - 18.0,
                },
                13.5,
                true,
                1,
                ctx.ink(0.96),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: right_r.left,
                        top: right_r.bottom - 17.0,
                        right: right_r.right,
                        bottom: right_r.bottom,
                    },
                    10.5,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            Ok(())
        }
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            let cols = split_horizontal(content, &[0.46, 0.54], ctx.layout.gap);
            let (left_r, right_r) = (cols[0], cols[1]);
            draw_sub_card_alpha(ctx, left_r, ctx.concentric_radius_for(left_r).min(16.0), 0.92)?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: left_r.left + 12.0,
                    top: left_r.top + 10.0,
                    right: left_r.right - 12.0,
                    bottom: left_r.top + 26.0,
                },
                11.0,
                true,
                1,
                ctx.muted(),
            )?;
            let hero_r = D2D_RECT_F {
                left: left_r.left + 12.0,
                top: left_r.top + 26.0,
                right: left_r.right - 12.0,
                bottom: left_r.bottom - 36.0,
            };
            draw_hero_number(ctx, hero_r, summary, 42.0)?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: left_r.left + 12.0,
                    top: left_r.bottom - 34.0,
                    right: left_r.right - 12.0,
                    bottom: left_r.bottom - 16.0,
                },
                12.0,
                true,
                1,
                ctx.ink(0.95),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: left_r.left + 12.0,
                        top: left_r.bottom - 17.0,
                        right: left_r.right - 12.0,
                        bottom: left_r.bottom - 4.0,
                    },
                    10.0,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            draw_other_countdowns_panel(ctx, right_r, others)
        }
        WidgetSizeClass::Square => {
            let rows = split_vertical(content, &[0.46, 0.54], ctx.layout.gap);
            let (top_r, bot_r) = (rows[0], rows[1]);
            draw_sub_card_alpha(ctx, top_r, ctx.concentric_radius_for(top_r).min(16.0), 0.92)?;
            let inner = split_horizontal(
                D2D_RECT_F {
                    left: top_r.left + 14.0,
                    top: top_r.top + 12.0,
                    right: top_r.right - 14.0,
                    bottom: top_r.bottom - 14.0,
                },
                &[0.54, 0.46],
                10.0,
            );
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: inner[0].left,
                    top: inner[0].top,
                    right: inner[0].right,
                    bottom: inner[0].top + 18.0,
                },
                11.5,
                false,
                1,
                ctx.muted(),
            )?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: inner[0].left,
                    top: inner[0].top + 22.0,
                    right: inner[0].right,
                    bottom: inner[0].bottom - 20.0,
                },
                16.0,
                true,
                2,
                ctx.ink(0.96),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: inner[0].left,
                        top: inner[0].bottom - 18.0,
                        right: inner[0].right,
                        bottom: inner[0].bottom,
                    },
                    11.0,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            draw_hero_number_right(ctx, inner[1], summary, 52.0)?;
            draw_linear_meter(
                ctx,
                D2D_RECT_F {
                    left: top_r.left + 14.0,
                    top: top_r.bottom - 10.0,
                    right: top_r.right - 14.0,
                    bottom: top_r.bottom - 5.0,
                },
                summary.ratio,
                accent_rgb,
            )?;
            draw_other_countdowns_panel(ctx, bot_r, others)
        }
    }
}

// ============================================================================
// Style: ticket_stamp — 纪念票券/登机牌虚线裁切版式
// ============================================================================

#[allow(clippy::too_many_arguments)]
fn draw_ticket_stamp(
    ctx: &WidgetDrawCtx,
    content: D2D_RECT_F,
    cfg: &DesktopWidgets,
    total_items: usize,
    title: &str,
    target_date: &str,
    summary: &CountdownSummary,
    _accent_rgb: [u8; 3],
    others: &[CountdownItem],
) -> Result<()> {
    let fg = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else if summary.is_past {
        ctx.muted()
    } else {
        ctx.accent_primary(1.0)
    };

    match ctx.size_class {
        WidgetSizeClass::Small => {
            draw_sub_card_alpha(ctx, content, ctx.concentric_radius_for(content).min(14.0), 0.76)?;
            let pad = 10.0;
            let sw_w = draw_countdown_switcher(
                ctx,
                cfg,
                total_items,
                content.right - pad,
                content.top + pad,
                16.0,
            )?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: content.left + pad,
                    top: content.top + pad,
                    right: (content.right - pad - sw_w).max(content.left + pad + 32.0),
                    bottom: content.top + pad + 16.0,
                },
                10.5,
                true,
                1,
                fg,
            )?;
            let stub_y = content.bottom - 52.0;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: content.left + pad,
                    top: content.top + pad + 18.0,
                    right: content.right - pad,
                    bottom: stub_y - 6.0,
                },
                13.0,
                true,
                2,
                ctx.ink(0.95),
            )?;
            draw_dashed_horizontal_line(
                ctx,
                content.left + 8.0,
                content.right - 8.0,
                stub_y,
                4.0,
                3.0,
            )?;
            let stub_r = D2D_RECT_F {
                left: content.left + pad,
                top: stub_y + 4.0,
                right: content.right - pad,
                bottom: content.bottom - 6.0,
            };
            let font = adaptive_number_font(30.0, &summary.number);
            let txt = if summary.unit.is_empty() {
                summary.number.clone()
            } else {
                format!("{}{}", summary.number, summary.unit)
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_left(&txt, stub_r, font, fg)
            })?;
            if !target_date.is_empty() {
                ctx.canvas.label_right(
                    target_date,
                    D2D_RECT_F {
                        left: stub_r.left + 58.0,
                        top: stub_r.top + 14.0,
                        right: stub_r.right,
                        bottom: stub_r.bottom,
                    },
                    9.5,
                    ctx.muted(),
                )?;
            }
            Ok(())
        }
        WidgetSizeClass::Banner => {
            draw_sub_card_alpha(ctx, content, ctx.concentric_radius_for(content).min(14.0), 0.76)?;
            let div_x = content.left + (content.right - content.left) * 0.62;
            let sw_w = draw_countdown_switcher(
                ctx,
                cfg,
                total_items,
                div_x - 10.0,
                content.top + 8.0,
                16.0,
            )?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: content.left + 12.0,
                    top: content.top + 8.0,
                    right: (div_x - 12.0 - sw_w).max(content.left + 44.0),
                    bottom: content.top + 24.0,
                },
                10.5,
                true,
                1,
                fg,
            )?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: content.left + 12.0,
                    top: content.top + 24.0,
                    right: div_x - 10.0,
                    bottom: content.bottom - 22.0,
                },
                13.5,
                true,
                1,
                ctx.ink(0.96),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: content.left + 12.0,
                        top: content.bottom - 20.0,
                        right: div_x - 10.0,
                        bottom: content.bottom - 6.0,
                    },
                    10.0,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            draw_dashed_vertical_line(ctx, div_x, content.top + 6.0, content.bottom - 6.0, 4.0, 3.0)?;
            let stub_r = D2D_RECT_F {
                left: div_x + 8.0,
                top: content.top + 6.0,
                right: content.right - 10.0,
                bottom: content.bottom - 6.0,
            };
            let font = adaptive_number_font(32.0, &summary.number);
            let txt = if summary.unit.is_empty() {
                summary.number.clone()
            } else {
                format!("{}{}", summary.number, summary.unit)
            };
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(&txt, stub_r, font, fg)
            })
        }
        WidgetSizeClass::Medium | WidgetSizeClass::Wide => {
            let cols = split_horizontal(content, &[0.58, 0.42], 0.0);
            let (left_r, right_r) = (cols[0], cols[1]);
            draw_sub_card_alpha(ctx, content, ctx.concentric_radius_for(content).min(16.0), 0.72)?;
            draw_smart_text(
                ctx,
                &format!("{} · {}", summary.prefix, if target_date.is_empty() { "纪念日" } else { target_date }),
                D2D_RECT_F {
                    left: left_r.left + 14.0,
                    top: left_r.top + 12.0,
                    right: left_r.right - 12.0,
                    bottom: left_r.top + 28.0,
                },
                11.0,
                true,
                1,
                fg,
            )?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: left_r.left + 14.0,
                    top: left_r.top + 30.0,
                    right: left_r.right - 12.0,
                    bottom: left_r.top + 74.0,
                },
                16.5,
                true,
                2,
                ctx.ink(0.96),
            )?;
            let next_info = others.first().map(|it| it.title.trim()).unwrap_or("无更多日程");
            draw_smart_text(
                ctx,
                &format!("下一项 · {next_info}"),
                D2D_RECT_F {
                    left: left_r.left + 14.0,
                    top: left_r.bottom - 26.0,
                    right: left_r.right - 12.0,
                    bottom: left_r.bottom - 10.0,
                },
                10.5,
                false,
                1,
                ctx.muted(),
            )?;

            draw_dashed_vertical_line(
                ctx,
                left_r.right,
                content.top + 10.0,
                content.bottom - 10.0,
                5.0,
                4.0,
            )?;

            let font = adaptive_number_font(46.0, &summary.number);
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(
                    &summary.number,
                    D2D_RECT_F {
                        left: right_r.left + 8.0,
                        top: right_r.top + 12.0,
                        right: right_r.right - 8.0,
                        bottom: right_r.bottom - 30.0,
                    },
                    font,
                    fg,
                )
            })?;
            if !summary.unit.is_empty() {
                ctx.canvas.label_regular(
                    summary.unit,
                    D2D_RECT_F {
                        left: right_r.left + 8.0,
                        top: right_r.bottom - 32.0,
                        right: right_r.right - 8.0,
                        bottom: right_r.bottom - 10.0,
                    },
                    12.0,
                    ctx.muted(),
                )?;
            }
            Ok(())
        }
        WidgetSizeClass::Square => {
            let rows = split_vertical(content, &[0.46, 0.54], 0.0);
            let (top_r, bot_r) = (rows[0], rows[1]);
            draw_sub_card_alpha(ctx, top_r, ctx.concentric_radius_for(top_r).min(14.0), 0.72)?;
            draw_smart_text(
                ctx,
                summary.prefix,
                D2D_RECT_F {
                    left: top_r.left + 14.0,
                    top: top_r.top + 12.0,
                    right: top_r.right - 14.0,
                    bottom: top_r.top + 28.0,
                },
                11.5,
                true,
                1,
                fg,
            )?;
            draw_smart_text(
                ctx,
                title,
                D2D_RECT_F {
                    left: top_r.left + 14.0,
                    top: top_r.top + 30.0,
                    right: top_r.right * 0.62,
                    bottom: top_r.bottom - 26.0,
                },
                17.0,
                true,
                2,
                ctx.ink(0.96),
            )?;
            if !target_date.is_empty() {
                draw_smart_text(
                    ctx,
                    target_date,
                    D2D_RECT_F {
                        left: top_r.left + 14.0,
                        top: top_r.bottom - 24.0,
                        right: top_r.right * 0.62,
                        bottom: top_r.bottom - 8.0,
                    },
                    11.0,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
            draw_hero_number_right(
                ctx,
                D2D_RECT_F {
                    left: top_r.right * 0.60,
                    top: top_r.top + 24.0,
                    right: top_r.right - 14.0,
                    bottom: top_r.bottom - 14.0,
                },
                summary,
                52.0,
            )?;
            draw_dashed_horizontal_line(
                ctx,
                content.left + 10.0,
                content.right - 10.0,
                top_r.bottom,
                5.0,
                4.0,
            )?;
            draw_other_countdowns_panel(
                ctx,
                D2D_RECT_F {
                    left: bot_r.left,
                    top: bot_r.top + 8.0,
                    right: bot_r.right,
                    bottom: bot_r.bottom,
                },
                others,
            )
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

    ctx.canvas
        .label_regular(&format!("{idx}/{total}"), label_r, 10.0, ctx.muted())?;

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

#[allow(clippy::too_many_arguments)]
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
    let sw_w =
        draw_countdown_switcher(ctx, cfg, total_items, content.right, content.top, header_h)?;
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

#[allow(clippy::too_many_arguments)]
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
    let sw_w =
        draw_countdown_switcher(ctx, cfg, total_items, left_r.right, left_r.top + 2.0, title_h)?;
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
    let base = (h * 0.78).clamp(22.0, max_font);
    let font_size = adaptive_number_font(base, &summary.number);
    let num_color = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else if summary.is_past {
        ctx.muted()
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
    let base = (h * 0.72).clamp(22.0, max_font);
    let font_size = adaptive_number_font(base, &summary.number);
    let num_color = if ctx.is_monochrome() {
        ctx.ink(0.98)
    } else if summary.is_today {
        ctx.accent_ok(1.0)
    } else if summary.is_past {
        ctx.muted()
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
        let count_w = ctx.canvas.label_width(&count_label, 10.0).unwrap_or(24.0);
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
            right: (rect.right - pad_x - head_right_reserve)
                .max(rect.left + pad_x + icon_sz + 24.0),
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

        let (dot_color, badge, badge_color, title_color) =
            match days_until(item.target_date.trim()) {
                Some(0) => (
                    if ctx.is_monochrome() {
                        ctx.ink(0.55)
                    } else {
                        ctx.accent_ok(0.92)
                    },
                    "今天".to_string(),
                    if ctx.is_monochrome() {
                        ctx.ink(0.86)
                    } else {
                        ctx.accent_ok(0.95)
                    },
                    ctx.ink(0.90),
                ),
                Some(d) if d > 0 => (
                    if ctx.is_monochrome() {
                        ctx.ink(0.55)
                    } else {
                        ctx.accent_primary(0.85)
                    },
                    format!("{d}天"),
                    if ctx.is_monochrome() {
                        ctx.ink(0.86)
                    } else {
                        ctx.accent_primary(0.95)
                    },
                    ctx.ink(0.90),
                ),
                Some(d) => (
                    if ctx.is_monochrome() {
                        ctx.ink(0.55)
                    } else {
                        ctx.ink(0.40)
                    },
                    format!("已过{}天", d.unsigned_abs()),
                    ctx.muted(),
                    ctx.ink(0.65),
                ),
                None => (
                    if ctx.is_monochrome() {
                        ctx.ink(0.55)
                    } else {
                        ctx.ink(0.40)
                    },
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
    use super::{adaptive_number_font, build_summary, resolve_countdown_style, sort_countdown_items};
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
    fn countdown_style_resolution_falls_back_to_milestone() {
        assert_eq!(resolve_countdown_style("milestone"), "milestone");
        assert_eq!(resolve_countdown_style("days_badge"), "days_badge");
        assert_eq!(resolve_countdown_style("ticket_stamp"), "ticket_stamp");
        assert_eq!(resolve_countdown_style("unknown"), "milestone");
        assert_eq!(resolve_countdown_style(""), "milestone");
    }

    #[test]
    fn summary_handles_today_past_and_four_digit_days() {
        let today = build_summary(&fmt(0));
        assert!(today.is_today);
        assert_eq!(today.number, "0");
        assert_eq!(today.prefix, "今天");

        let past = build_summary(&fmt(-18));
        assert!(past.is_past);
        assert_eq!(past.number, "18");
        assert_eq!(past.prefix, "已过");

        let far = build_summary(&fmt(1284));
        assert!(!far.is_past && !far.is_today);
        assert_eq!(far.number, "1284");
        assert!(adaptive_number_font(50.0, &far.number) < adaptive_number_font(50.0, "42"));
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
