//! 6 号组件：外设电量（纯矢量外设轮廓图标 + 弧形仪表/精密线性电量条，全 5 档尺寸自适应）。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::WidgetSizeClass,
    event::WirelessDevice,
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal},
    primitives::{
        WidgetDrawCtx, draw_arc_gauge, draw_linear_meter, draw_smart_text, draw_sub_card_alpha,
    },
};

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let online: Vec<&WirelessDevice> = data.devices.iter().filter(|d| d.online).collect();
    if online.is_empty() {
        return draw_empty_state(ctx);
    }

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, &online),
        WidgetSizeClass::Banner => draw_banner(ctx, &online),
        WidgetSizeClass::Medium => draw_list(ctx, &online, 3),
        WidgetSizeClass::Square => draw_list(ctx, &online, 5),
        WidgetSizeClass::Wide => draw_wide(ctx, &online),
    }
}

/// 电量语义色：低电量（≤25% 且未充电）使用温和警示色，单色暖纸模式下退化为高反差墨色。
fn battery_meter_rgb(ctx: &WidgetDrawCtx, pct: u8, charging: bool) -> [u8; 3] {
    if ctx.is_monochrome() {
        return ctx.theme.ink_rgb;
    }
    if pct <= 25 && !charging {
        ctx.theme.accent.warn
    } else if pct <= 60 {
        ctx.theme.accent.secondary
    } else {
        ctx.theme.accent.ok
    }
}

/// 电量数字与低电提示色。
fn battery_value_color(ctx: &WidgetDrawCtx, pct: Option<u8>, charging: bool) -> D2D1_COLOR_F {
    let Some(p) = pct else {
        return ctx.muted();
    };
    if p <= 25 && !charging {
        if ctx.is_monochrome() {
            ctx.ink(0.96)
        } else {
            ctx.accent_warn(1.0)
        }
    } else {
        ctx.ink(0.94)
    }
}

/// 充电闪电图标颜色（单色模式使用墨色）。
fn charging_bolt_color(ctx: &WidgetDrawCtx) -> D2D1_COLOR_F {
    if ctx.is_monochrome() {
        ctx.ink(0.90)
    } else {
        ctx.accent_warn(1.0)
    }
}

/// 未知电量时的中性轨道（绝不显示为 0% 耗尽）。
fn draw_unknown_meter(ctx: &WidgetDrawCtx, rect: D2D_RECT_F) -> Result<()> {
    let h = (rect.bottom - rect.top).max(2.0);
    let r = h * 0.5;
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: r,
            radiusY: r,
        },
        ctx.hairline(),
    )
}

/// 无在线外设时的克制空态。
fn draw_empty_state(ctx: &WidgetDrawCtx) -> Result<()> {
    let c = ctx.layout.content;
    let w = c.right - c.left;
    let h = c.bottom - c.top;

    if ctx.size_class == WidgetSizeClass::Banner {
        let icon_s = 22.0;
        let icon_r = D2D_RECT_F {
            left: c.left + 8.0,
            top: (c.top + c.bottom - icon_s) * 0.5,
            right: c.left + 8.0 + icon_s,
            bottom: (c.top + c.bottom + icon_s) * 0.5,
        };
        draw_vector_icon(ctx.canvas, VectorIcon::Battery, icon_r, ctx.muted(), None, 1.6)?;
        draw_smart_text(
            ctx,
            "暂无在线外设",
            D2D_RECT_F {
                left: icon_r.right + 12.0,
                top: c.top + (h - 20.0).max(0.0) * 0.5,
                right: c.right - 8.0,
                bottom: c.bottom,
            },
            12.5,
            true,
            1,
            ctx.ink(0.82),
        )?;
        return Ok(());
    }

    let badge_s = if ctx.size_class == WidgetSizeClass::Small {
        36.0
    } else {
        42.0
    };
    let cx = (c.left + c.right) * 0.5;
    let cy = c.top + h * 0.36;
    let badge_r = D2D_RECT_F {
        left: cx - badge_s * 0.5,
        top: cy - badge_s * 0.5,
        right: cx + badge_s * 0.5,
        bottom: cy + badge_s * 0.5,
    };
    draw_sub_card_alpha(ctx, badge_r, badge_s * 0.32, 0.72)?;
    let icon_pad = badge_s * 0.24;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Battery,
        D2D_RECT_F {
            left: badge_r.left + icon_pad,
            top: badge_r.top + icon_pad,
            right: badge_r.right - icon_pad,
            bottom: badge_r.bottom - icon_pad,
        },
        ctx.muted(),
        None,
        1.6,
    )?;

    let title_top = badge_r.bottom + 10.0;
    ctx.canvas.label_regular(
        "暂无在线外设",
        D2D_RECT_F {
            left: c.left + 4.0,
            top: title_top,
            right: c.right - 4.0,
            bottom: (title_top + 20.0).min(c.bottom),
        },
        12.5,
        ctx.ink(0.84),
    )?;

    if w >= 220.0 && c.bottom - (title_top + 22.0) >= 16.0 {
        ctx.canvas.label_regular(
            "连接蓝牙或无线外设后自动显示",
            D2D_RECT_F {
                left: c.left + 8.0,
                top: title_top + 22.0,
                right: c.right - 8.0,
                bottom: (title_top + 40.0).min(c.bottom),
            },
            10.5,
            ctx.muted(),
        )?;
    }
    Ok(())
}

/// `Small (168×168)`：紧凑弧形圆环展示主设备（1 台）或双设备（最多 2 台）。
fn draw_small(ctx: &WidgetDrawCtx, online: &[&WirelessDevice]) -> Result<()> {
    let c = ctx.layout.content;
    let w = c.right - c.left;
    let h = c.bottom - c.top;

    if online.len() == 1 {
        let dev = online[0];
        let pct = dev.lowest_battery().map(|r| r.percent.min(100));
        let charging = dev.is_charging();

        let radius = (w.min(h) * 0.31).clamp(24.0, 42.0);
        let thickness = (radius * 0.16).clamp(4.0, 6.0);
        let center = D2D_POINT_2F {
            x: (c.left + c.right) * 0.5,
            y: c.top + radius + 12.0,
        };

        if let Some(p) = pct {
            draw_arc_gauge(
                ctx,
                center,
                radius,
                thickness,
                f32::from(p) / 100.0,
                battery_meter_rgb(ctx, p, charging),
            )?;
        } else {
            ctx.canvas
                .stroke_circle(center, radius, thickness, ctx.hairline())?;
        }

        // 圆环中心：外设矢量图标 + 百分比（或未知 `--`）
        let icon_s = (radius * 0.44).clamp(13.0, 18.0);
        draw_vector_icon(
            ctx.canvas,
            VectorIcon::from_device_kind(dev.kind),
            D2D_RECT_F {
                left: center.x - icon_s * 0.5,
                top: center.y - icon_s - 2.0,
                right: center.x + icon_s * 0.5,
                bottom: center.y - 2.0,
            },
            ctx.muted(),
            None,
            1.45,
        )?;

        let val_text = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
        let val_r = D2D_RECT_F {
            left: center.x - radius + 4.0,
            top: center.y + 1.0,
            right: center.x + radius - 4.0,
            bottom: center.y + 21.0,
        };
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_regular(
                &val_text,
                val_r,
                14.5,
                battery_value_color(ctx, pct, charging),
            )
        })?;

        if charging {
            draw_vector_icon(
                ctx.canvas,
                VectorIcon::Bolt,
                D2D_RECT_F {
                    left: center.x + radius * 0.52,
                    top: center.y - radius * 0.78,
                    right: center.x + radius * 0.52 + 12.0,
                    bottom: center.y - radius * 0.78 + 12.0,
                },
                charging_bolt_color(ctx),
                None,
                1.3,
            )?;
        }

        // 底部设备名称
        let name_top = (center.y + radius + 8.0).min(c.bottom - 18.0);
        ctx.canvas.label_regular(
            &dev.name,
            D2D_RECT_F {
                left: c.left + 2.0,
                top: name_top,
                right: c.right - 2.0,
                bottom: c.bottom,
            },
            11.5,
            ctx.ink(0.90),
        )?;
        return Ok(());
    }

    // 2 台及以上：左右双弧形圆环紧凑并排
    let cols = split_horizontal(c, &[1.0, 1.0], 8.0);
    for (dev, col) in online.iter().take(2).zip(cols) {
        let cw = col.right - col.left;
        let ch = col.bottom - col.top;
        let pct = dev.lowest_battery().map(|r| r.percent.min(100));
        let charging = dev.is_charging();

        let radius = (cw * 0.39).min(ch * 0.25).clamp(18.0, 28.0);
        let thickness = (radius * 0.18).clamp(3.2, 4.8);
        let center = D2D_POINT_2F {
            x: (col.left + col.right) * 0.5,
            y: col.top + radius + 24.0,
        };

        // 顶部设备图标 + 充电闪电
        let icon_s = 14.0;
        let icon_x = if charging {
            center.x - icon_s * 0.5 - 5.0
        } else {
            center.x - icon_s * 0.5
        };
        draw_vector_icon(
            ctx.canvas,
            VectorIcon::from_device_kind(dev.kind),
            D2D_RECT_F {
                left: icon_x,
                top: col.top + 2.0,
                right: icon_x + icon_s,
                bottom: col.top + 2.0 + icon_s,
            },
            ctx.muted(),
            None,
            1.35,
        )?;
        if charging {
            draw_vector_icon(
                ctx.canvas,
                VectorIcon::Bolt,
                D2D_RECT_F {
                    left: icon_x + icon_s + 2.0,
                    top: col.top + 3.0,
                    right: icon_x + icon_s + 12.0,
                    bottom: col.top + 13.0,
                },
                charging_bolt_color(ctx),
                None,
                1.2,
            )?;
        }

        if let Some(p) = pct {
            draw_arc_gauge(
                ctx,
                center,
                radius,
                thickness,
                f32::from(p) / 100.0,
                battery_meter_rgb(ctx, p, charging),
            )?;
        } else {
            ctx.canvas
                .stroke_circle(center, radius, thickness, ctx.hairline())?;
        }

        let val_text = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_regular(
                &val_text,
                D2D_RECT_F {
                    left: center.x - radius + 2.0,
                    top: center.y - 9.0,
                    right: center.x + radius - 2.0,
                    bottom: center.y + 9.0,
                },
                11.0,
                battery_value_color(ctx, pct, charging),
            )
        })?;

        let name_top = (center.y + radius + 8.0).min(col.bottom - 16.0);
        draw_smart_text(
            ctx,
            &dev.name,
            D2D_RECT_F {
                left: col.left,
                top: name_top,
                right: col.right,
                bottom: col.bottom,
            },
            10.5,
            false,
            1,
            ctx.ink(0.86),
        )?;
    }
    Ok(())
}

/// `Banner (312×104)`：横向双列紧凑电量条（1 台设备时铺满整行）。
fn draw_banner(ctx: &WidgetDrawCtx, online: &[&WirelessDevice]) -> Result<()> {
    let c = ctx.layout.content;
    if online.len() == 1 {
        return draw_device_tile(ctx, online[0], c, true);
    }
    let cols = split_horizontal(c, &[1.0, 1.0], 8.0);
    for (dev, rect) in online.iter().take(2).zip(cols) {
        draw_device_tile(ctx, dev, rect, true)?;
    }
    Ok(())
}

/// `Medium (352×168)` / `Square (352×352)`：纵向精致设备列表。
fn draw_list(ctx: &WidgetDrawCtx, online: &[&WirelessDevice], max_rows: usize) -> Result<()> {
    let c = ctx.layout.content;
    let count = online.len().min(max_rows);
    let gap = if count >= 4 { 7.0 } else { 8.0 };
    let total_h = (c.bottom - c.top).max(1.0);
    let row_h = ((total_h - gap * (count.saturating_sub(1) as f32)) / count as f32).clamp(32.0, 62.0);
    let used_h = row_h * count as f32 + gap * (count.saturating_sub(1) as f32);
    let start_y = c.top + ((total_h - used_h) * 0.5).max(0.0);

    for (idx, dev) in online.iter().take(count).enumerate() {
        let y = start_y + idx as f32 * (row_h + gap);
        let tile = D2D_RECT_F {
            left: c.left,
            top: y,
            right: c.right,
            bottom: (y + row_h).min(c.bottom),
        };
        draw_device_tile(ctx, dev, tile, false)?;
    }
    Ok(())
}

/// `Wide (520×216)`：宽幅双列网格（最多 4 台设备，1 台时居中宽卡）。
fn draw_wide(ctx: &WidgetDrawCtx, online: &[&WirelessDevice]) -> Result<()> {
    let c = ctx.layout.content;
    if online.len() == 1 {
        let h = ((c.bottom - c.top) * 0.52).clamp(56.0, 88.0);
        let top = c.top + ((c.bottom - c.top) - h) * 0.5;
        return draw_device_tile(
            ctx,
            online[0],
            D2D_RECT_F {
                left: c.left,
                top,
                right: c.right,
                bottom: top + h,
            },
            false,
        );
    }

    let rows = if online.len() <= 2 { 1 } else { 2 };
    let cells = grid_cells(c, 2, rows, 10.0, 10.0);
    for (dev, cell) in online.iter().take(4).zip(cells) {
        draw_device_tile(ctx, dev, cell, false)?;
    }
    Ok(())
}

/// 单台在线外设子卡片：外设矢量图标 + 名称 + 充电闪电 + 等宽百分比 + 精密线性电量条。
fn draw_device_tile(
    ctx: &WidgetDrawCtx,
    dev: &WirelessDevice,
    rect: D2D_RECT_F,
    compact: bool,
) -> Result<()> {
    let h = rect.bottom - rect.top;
    if h < 24.0 || rect.right - rect.left < 60.0 {
        return Ok(());
    }
    let radius = ctx.concentric_radius_for(rect).min(12.0);
    draw_sub_card_alpha(ctx, rect, radius, 0.78)?;

    let pad_x = if compact { 9.0 } else { 11.0 };
    let pad_y = if compact { 7.0 } else { 8.0 };
    let inner_l = rect.left + pad_x;
    let inner_r = rect.right - pad_x;
    let pct = dev.lowest_battery().map(|r| r.percent.min(100));
    let charging = dev.is_charging();

    let icon_s = if compact { 14.0 } else { 16.0 };
    let top_row_h = if compact { 18.0 } else { 20.0 };
    let top_y = rect.top + pad_y;

    // 外设轮廓图标
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::from_device_kind(dev.kind),
        D2D_RECT_F {
            left: inner_l,
            top: top_y + (top_row_h - icon_s) * 0.5,
            right: inner_l + icon_s,
            bottom: top_y + (top_row_h + icon_s) * 0.5,
        },
        ctx.muted(),
        None,
        1.4,
    )?;

    // 右侧百分比（未知显示 `--`）与充电闪电
    let val_w = 36.0;
    let bolt_w = if charging { 14.0 } else { 0.0 };
    let val_text = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));

    if charging {
        draw_vector_icon(
            ctx.canvas,
            VectorIcon::Bolt,
            D2D_RECT_F {
                left: inner_r - val_w - bolt_w,
                top: top_y + (top_row_h - 12.0) * 0.5,
                right: inner_r - val_w - 2.0,
                bottom: top_y + (top_row_h + 12.0) * 0.5,
            },
            charging_bolt_color(ctx),
            None,
            1.25,
        )?;
    }

    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_right(
            &val_text,
            D2D_RECT_F {
                left: inner_r - val_w,
                top: top_y,
                right: inner_r,
                bottom: top_y + top_row_h,
            },
            if compact { 11.5 } else { 12.5 },
            battery_value_color(ctx, pct, charging),
        )
    })?;

    // 设备名称
    draw_smart_text(
        ctx,
        &dev.name,
        D2D_RECT_F {
            left: inner_l + icon_s + 7.0,
            top: top_y,
            right: (inner_r - val_w - bolt_w - 4.0).max(inner_l + icon_s + 16.0),
            bottom: top_y + top_row_h,
        },
        if compact { 11.5 } else { 12.0 },
        true,
        1,
        ctx.ink(0.94),
    )?;

    // 底部精密线性电量条
    let bar_h = if compact { 4.5 } else { 5.5 };
    let bar_bottom = (rect.bottom - pad_y).max(top_y + top_row_h + bar_h + 2.0);
    let bar_r = D2D_RECT_F {
        left: inner_l,
        top: bar_bottom - bar_h,
        right: inner_r,
        bottom: bar_bottom,
    };

    if let Some(p) = pct {
        draw_linear_meter(
            ctx,
            bar_r,
            f32::from(p) / 100.0,
            battery_meter_rgb(ctx, p, charging),
        )?;
    } else {
        draw_unknown_meter(ctx, bar_r)?;
    }

    Ok(())
}
