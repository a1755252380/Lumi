//! 6 号组件：外设电量（纯矢量外设轮廓图标 + 弧形仪表/精密线性电量条，全 5 档尺寸自适应）。
//!
//! P5A 样式变体（通过 `resolve_known_style_variant(6, ctx.style_variant)` 安全回退）：
//! - `device_rack`（默认）：外设列表 / 弧形双环
//! - `lowest_bar`：最低电量设备置顶大条优先预警，其余设备紧凑排列
//! - `power_rings`：同心多环电量可视化 + 清晰图例（支持 L/R 分耳读数与未知 `--`）

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
    event::WirelessDevice,
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use super::rect;
use crate::widgets::{
    Data,
    icons::{VectorIcon, draw_vector_icon},
    layout::{grid_cells, split_horizontal},
    primitives::{
        WidgetDrawCtx, draw_arc_gauge, draw_linear_meter, draw_smart_text, draw_sub_card_alpha,
    },
};

/// 规范化外设电量样式变体 ID（未知值安全回退到 `device_rack`）。
pub fn resolve_battery_style(raw: &str) -> &'static str {
    resolve_known_style_variant(6, raw)
}

/// 判断设备是否处于“低电量（≤25%）且未充电”的需要预警状态。
pub fn is_low_battery_unplugged(pct: Option<u8>, charging: bool) -> bool {
    matches!(pct, Some(p) if p <= 25 && !charging)
}

/// 将在线设备按最低电量升序排列（未知电量排在已知之后）。
pub fn sort_lowest_first<'a>(online: &[&'a WirelessDevice]) -> Vec<&'a WirelessDevice> {
    let mut list = online.to_vec();
    list.sort_by_key(|d| match d.lowest_battery() {
        Some(r) => (0u8, r.percent.min(100)),
        None => (1u8, u8::MAX),
    });
    list
}

/// 格式化分体耳机左右耳/充电盒详情（如 `L85% R80%`）。
pub fn format_earbuds_detail(dev: &WirelessDevice) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(l) = dev.left {
        parts.push(format!("L{}%", l.percent.min(100)));
    }
    if let Some(r) = dev.right {
        parts.push(format!("R{}%", r.percent.min(100)));
    }
    if parts.is_empty() {
        None
    } else {
        if let Some(c) = dev.case {
            parts.push(format!("盒{}%", c.percent.min(100)));
        }
        Some(parts.join(" "))
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let online: Vec<&WirelessDevice> = data.devices.iter().filter(|d| d.online).collect();
    if online.is_empty() {
        return draw_empty_state(ctx);
    }

    let style = resolve_battery_style(ctx.style_variant);
    match style {
        "lowest_bar" => draw_lowest_bar(ctx, &online),
        "power_rings" => draw_power_rings(ctx, &online),
        _ => match ctx.size_class {
            WidgetSizeClass::Small | WidgetSizeClass::Medium => {
                draw_rack(ctx, &online, cfg.effective_ambient(6) && ctx.hover < 0.35)
            }
            WidgetSizeClass::Banner => draw_banner(ctx, &online),
            WidgetSizeClass::Square => draw_list(ctx, &online, 5),
            WidgetSizeClass::Wide => draw_wide(ctx, &online),
        },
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
    if is_low_battery_unplugged(pct, charging) {
        if ctx.is_monochrome() {
            ctx.ink(0.96)
        } else {
            ctx.accent_warn(1.0)
        }
    } else if pct.is_none() {
        ctx.muted()
    } else {
        ctx.ink(0.94)
    }
}

/// 充电闪电图标颜色（单色模式使用墨色）。
fn charging_bolt_color(ctx: &WidgetDrawCtx) -> D2D1_COLOR_F {
    if ctx.is_monochrome() {
        ctx.ink(0.90)
    } else {
        ctx.accent_ok(1.0)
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

// ============================================================================
// Style: lowest_bar — 最低电量设备优先大条预警
// ============================================================================

fn draw_lowest_bar(ctx: &WidgetDrawCtx, online: &[&WirelessDevice]) -> Result<()> {
    let c = ctx.layout.content;
    let sorted = sort_lowest_first(online);
    let primary = sorted[0];
    let rest = &sorted[1..];
    let pct = primary.lowest_battery().map(|r| r.percent.min(100));
    let charging = primary.is_charging();
    let earbuds = format_earbuds_detail(primary);

    let head_h = 20.0;
    let status_label = if is_low_battery_unplugged(pct, charging) {
        "需充电"
    } else if charging {
        "充电中"
    } else if pct.is_none() {
        "电量未知"
    } else {
        "最低电量"
    };
    draw_smart_text(
        ctx,
        status_label,
        D2D_RECT_F {
            left: c.left,
            top: c.top,
            right: (c.right - 52.0).max(c.left + 48.0),
            bottom: c.top + head_h,
        },
        11.0,
        true,
        1,
        if is_low_battery_unplugged(pct, charging) && !ctx.is_monochrome() {
            ctx.accent_warn(1.0)
        } else {
            ctx.muted()
        },
    )?;
    ctx.canvas.label_right(
        &format!("{} 台", sorted.len()),
        D2D_RECT_F {
            left: (c.right - 54.0).max(c.left),
            top: c.top,
            right: c.right,
            bottom: c.top + head_h,
        },
        10.5,
        ctx.muted(),
    )?;

    let rest_reserve = match (ctx.size_class, rest.is_empty()) {
        (_, true) => 0.0,
        (WidgetSizeClass::Banner, false) => 0.0,
        (WidgetSizeClass::Small, false) => 28.0,
        (WidgetSizeClass::Square, false) => 120.0,
        _ => 42.0,
    };

    let hero_r = D2D_RECT_F {
        left: c.left,
        top: c.top + head_h + 4.0,
        right: c.right,
        bottom: (c.bottom - rest_reserve).max(c.top + head_h + 54.0),
    };
    if rest_reserve > 0.0 {
        ctx.canvas.stroke_polyline(&[(c.left, hero_r.bottom), (c.right, hero_r.bottom)], 1.0, ctx.hairline())?;
    }

    let pad = 10.0;
    let icon_s = 18.0;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::from_device_kind(primary.kind),
        D2D_RECT_F {
            left: hero_r.left + pad,
            top: hero_r.top + pad,
            right: hero_r.left + pad + icon_s,
            bottom: hero_r.top + pad + icon_s,
        },
        ctx.muted(),
        None,
        1.45,
    )?;

    let val_text = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
    let bolt_w = if charging { 14.0 } else { 0.0 };
    if charging {
        draw_vector_icon(
            ctx.canvas,
            VectorIcon::Bolt,
            D2D_RECT_F {
                left: hero_r.right - pad - 54.0 - bolt_w,
                top: hero_r.top + pad + 2.0,
                right: hero_r.right - pad - 54.0 - 2.0,
                bottom: hero_r.top + pad + 16.0,
            },
            charging_bolt_color(ctx),
            None,
            1.3,
        )?;
    }
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_right(
            &val_text,
            D2D_RECT_F {
                left: hero_r.right - pad - 56.0,
                top: hero_r.top + pad - 2.0,
                right: hero_r.right - pad,
                bottom: hero_r.top + pad + 22.0,
            },
            18.0,
            battery_value_color(ctx, pct, charging),
        )
    })?;

    draw_smart_text(
        ctx,
        &primary.name,
        D2D_RECT_F {
            left: hero_r.left + pad + icon_s + 7.0,
            top: hero_r.top + pad - 1.0,
            right: (hero_r.right - pad - 58.0 - bolt_w).max(hero_r.left + pad + icon_s + 20.0),
            bottom: hero_r.top + pad + 20.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.96),
    )?;

    if let Some(lr) = earbuds {
        draw_smart_text(
            ctx,
            &lr,
            D2D_RECT_F {
                left: hero_r.left + pad,
                top: hero_r.top + pad + 22.0,
                right: hero_r.right - pad,
                bottom: hero_r.bottom - 18.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }

    let bar_h = 8.0;
    let bar_r = D2D_RECT_F {
        left: hero_r.left + pad,
        top: hero_r.bottom - pad - bar_h,
        right: hero_r.right - pad,
        bottom: hero_r.bottom - pad,
    };
    if let Some(p) = pct {
        draw_linear_meter(ctx, bar_r, f32::from(p) / 100.0, battery_meter_rgb(ctx, p, charging))?;
    } else {
        draw_unknown_meter(ctx, bar_r)?;
    }

    if rest_reserve <= 0.0 || rest.is_empty() {
        return Ok(());
    }

    let list_top = hero_r.bottom + 8.0;
    let max_rest = match ctx.size_class {
        WidgetSizeClass::Small => 1,
        WidgetSizeClass::Square => 3,
        _ => 2,
    };
    let shown = rest.len().min(max_rest);
    if ctx.size_class == WidgetSizeClass::Medium || ctx.size_class == WidgetSizeClass::Wide {
        let cols = split_horizontal(
            D2D_RECT_F {
                left: c.left,
                top: list_top,
                right: c.right,
                bottom: c.bottom,
            },
            &vec![1.0; shown],
            8.0,
        );
        for (dev, rect) in rest.iter().take(shown).zip(cols) {
            draw_compact_row(ctx, dev, rect)?;
        }
    } else {
        let gap = 6.0;
        let row_h = ((c.bottom - list_top - gap * (shown.saturating_sub(1) as f32)) / shown as f32)
            .clamp(22.0, 36.0);
        for (i, dev) in rest.iter().take(shown).enumerate() {
            let y = list_top + i as f32 * (row_h + gap);
            draw_compact_row(
                ctx,
                dev,
                D2D_RECT_F {
                    left: c.left,
                    top: y,
                    right: c.right,
                    bottom: (y + row_h).min(c.bottom),
                },
            )?;
        }
    }
    Ok(())
}

fn draw_compact_row(ctx: &WidgetDrawCtx, dev: &WirelessDevice, rect: D2D_RECT_F) -> Result<()> {

    let pct = dev.lowest_battery().map(|r| r.percent.min(100));
    let charging = dev.is_charging();
    let val = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
    let cy = (rect.top + rect.bottom) * 0.5;
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::from_device_kind(dev.kind),
        D2D_RECT_F {
            left: rect.left + 7.0,
            top: cy - 6.0,
            right: rect.left + 19.0,
            bottom: cy + 6.0,
        },
        ctx.muted(),
        None,
        1.3,
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_right(
            &val,
            D2D_RECT_F {
                left: rect.right - 40.0,
                top: rect.top,
                right: rect.right - 7.0,
                bottom: rect.bottom,
            },
            11.0,
            battery_value_color(ctx, pct, charging),
        )
    })?;
    draw_smart_text(
        ctx,
        &dev.name,
        D2D_RECT_F {
            left: rect.left + 23.0,
            top: rect.top,
            right: (rect.right - 42.0).max(rect.left + 32.0),
            bottom: rect.bottom,
        },
        10.5,
        false,
        1,
        ctx.ink(0.88),
    )
}

// ============================================================================
// Style: power_rings — 同心多环电量可视化
// ============================================================================

fn draw_power_rings(ctx: &WidgetDrawCtx, online: &[&WirelessDevice]) -> Result<()> {
    let c = ctx.layout.content;
    let shown: Vec<&WirelessDevice> = online.iter().take(3).copied().collect();
    let cw = c.right - c.left;
    let ch = c.bottom - c.top;

    let ring_box_w = match ctx.size_class {
        WidgetSizeClass::Small => cw,
        WidgetSizeClass::Banner => (cw * 0.36).min(ch + 12.0),
        _ => (cw * 0.42).min(ch),
    };
    let max_r = match ctx.size_class {
        WidgetSizeClass::Small => (cw.min(ch) * 0.30).clamp(24.0, 42.0),
        WidgetSizeClass::Banner => (ch * 0.42).clamp(20.0, 34.0),
        _ => (ring_box_w.min(ch) * 0.43).clamp(28.0, 58.0),
    };
    let center = match ctx.size_class {
        WidgetSizeClass::Small => D2D_POINT_2F {
            x: (c.left + c.right) * 0.5,
            y: c.top + max_r + 10.0,
        },
        _ => D2D_POINT_2F {
            x: c.left + max_r + 8.0,
            y: (c.top + c.bottom) * 0.5,
        },
    };

    let thickness = (max_r * 0.14).clamp(4.0, 7.0);
    let step = thickness + 4.0;
    for (i, dev) in shown.iter().enumerate() {
        let r = (max_r - i as f32 * step).max(10.0);
        let pct = dev.lowest_battery().map(|x| x.percent.min(100));
        let charging = dev.is_charging();
        if let Some(p) = pct {
            draw_arc_gauge(
                ctx,
                center,
                r,
                thickness,
                f32::from(p) / 100.0,
                battery_meter_rgb(ctx, p, charging),
            )?;
        } else {
            ctx.canvas.stroke_circle(center, r, thickness, ctx.hairline())?;
        }
    }

    // 中心图标（仅显示主设备类型）
    let icon_s = (max_r * 0.30).clamp(12.0, 18.0);
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::from_device_kind(shown[0].kind),
        D2D_RECT_F {
            left: center.x - icon_s * 0.5,
            top: center.y - icon_s * 0.5,
            right: center.x + icon_s * 0.5,
            bottom: center.y + icon_s * 0.5,
        },
        ctx.muted(),
        None,
        1.4,
    )?;

    // 图例区域
    let legend_r = match ctx.size_class {
        WidgetSizeClass::Small => D2D_RECT_F {
            left: c.left,
            top: (center.y + max_r + 8.0).min(c.bottom - 20.0),
            right: c.right,
            bottom: c.bottom,
        },
        _ => D2D_RECT_F {
            left: center.x + max_r + 18.0,
            top: c.top + 4.0,
            right: c.right,
            bottom: c.bottom - 4.0,
        },
    };

    if ctx.size_class == WidgetSizeClass::Small {
        let count = shown.len().min(2);
        let cols = split_horizontal(legend_r, &vec![1.0; count], 6.0);
        for (dev, col) in shown.iter().take(count).zip(cols) {
            let pct = dev.lowest_battery().map(|r| r.percent.min(100));
            let val = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
            draw_smart_text(
                ctx,
                &format!("{} {val}", dev.name),
                col,
                10.5,
                false,
                1,
                battery_value_color(ctx, pct, dev.is_charging()),
            )?;
        }
        return Ok(());
    }

    let row_h = ((legend_r.bottom - legend_r.top) / shown.len().max(1) as f32).clamp(22.0, 42.0);
    let total_h = row_h * shown.len() as f32;
    let start_y = legend_r.top + ((legend_r.bottom - legend_r.top) - total_h).max(0.0) * 0.5;
    for (i, dev) in shown.iter().enumerate() {
        let y = start_y + i as f32 * row_h;
        let pct = dev.lowest_battery().map(|r| r.percent.min(100));
        let charging = dev.is_charging();
        let dot_rgb = pct.map_or(ctx.theme.ink_rgb, |p| battery_meter_rgb(ctx, p, charging));
        let dot_col = windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F {
            r: f32::from(dot_rgb[0]) / 255.0,
            g: f32::from(dot_rgb[1]) / 255.0,
            b: f32::from(dot_rgb[2]) / 255.0,
            a: if pct.is_some() { 1.0 } else { 0.35 },
        };
        let cy = y + row_h * 0.5;
        ctx.canvas.fill_circle(
            D2D_POINT_2F {
                x: legend_r.left + 4.0,
                y: cy,
            },
            3.5,
            dot_col,
        )?;
        let val = pct.map_or_else(|| "--".to_string(), |p| format!("{p}%"));
        let suffix = format_earbuds_detail(dev).unwrap_or_default();
        // 优先给设备名与最低电量留足空间，明细只在能完整显示时附加。
        let detail = format!("{suffix} · {val}");
        let detail_w = ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_width_semibold(&detail, 11.5)
        })?;
        let name_w = ctx.canvas.label_width_semibold(&dev.name, 12.0)?;
        let right_txt = if !suffix.is_empty() && name_w + detail_w + 24.0 <= legend_r.right - legend_r.left {
            detail
        } else {
            val
        };
        let val_w = ctx
            .canvas
            .with_font_family(Some("mono_num"), || ctx.canvas.label_width_semibold(&right_txt, 11.5))
            .unwrap_or(40.0);
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_right(
                &right_txt,
                D2D_RECT_F {
                    left: (legend_r.right - val_w - 4.0).max(legend_r.left + 18.0),
                    top: y,
                    right: legend_r.right,
                    bottom: y + row_h,
                },
                11.5,
                battery_value_color(ctx, pct, charging),
            )
        })?;
        draw_smart_text(
            ctx,
            &dev.name,
            D2D_RECT_F {
                left: legend_r.left + 14.0,
                top: y,
                right: (legend_r.right - val_w - 8.0).max(legend_r.left + 28.0),
                bottom: y + row_h,
            },
            12.0,
            true,
            1,
            ctx.ink(0.94),
        )?;
    }
    Ok(())
}

// ============================================================================
// Style: device_rack（默认）— 外设列表 / 弧形双环
// ============================================================================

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

// 小卡最多两行，中卡按实际在线数量等宽分栏。缺失读数保持空轨道。
fn draw_rack(ctx: &WidgetDrawCtx, devices: &[&WirelessDevice], quiet: bool) -> Result<()> {
    let c = ctx.canvas;
    let small = ctx.size_class == WidgetSizeClass::Small;
    let count = devices.len().min(if small { 2 } else { 3 });
    let shown = &devices[..count];
    let pct = |d: &WirelessDevice| {
        d.battery
            .or_else(|| d.lowest_battery())
            .map(|v| v.percent.min(100))
    };
    let low = shown.iter().any(|d| pct(d).is_some_and(|v| v <= 15));
    let title = if small {
        "外设电量".into()
    } else {
        format!("已连接外设 ({count})")
    };
    let status = match (small, quiet, low) {
        (true, true, _) => "静默".to_owned(),
        (true, false, _) => format!("{count} 台"),
        (_, true, _) => "静默 · 已连接".into(),
        (_, _, true) => "部分设备低电量".into(),
        _ if shown.iter().any(|d| pct(d).is_none()) => "部分电量未知".into(),
        _ => "状态良好".into(),
    };
    let pad = if small { 16. } else { 20. };
    let header = rect(pad, 16., ctx.width - 2. * pad, 18.);
    c.label_left(&title, header, 12., ctx.muted())?;
    c.label_right(&status, header, 12., ctx.muted())?;
    let width = (312. - 16. * (count - 1) as f32) / count as f32;
    for (i, d) in shown.iter().enumerate() {
        let val = pct(d);
        let charging = d.is_charging() && !quiet;
        let danger = val.is_some_and(|v| v <= 15) && !quiet;
        let color = if quiet || val.is_none() {
            ctx.muted()
        } else if danger {
            crate::widgets::rgba(ctx.danger_rgb(), 1.)
        } else if charging {
            ctx.accent_ok(1.)
        } else {
            ctx.accent_primary(1.)
        };
        let icon = VectorIcon::from_device_kind(d.kind);
        let value = val.map_or_else(|| "--%".into(), |v| format!("{v}%"));
        let value_color = if danger { color } else { ctx.muted() };
        if small {
            let y = if count == 1 {
                78.
            } else {
                58. + i as f32 * 42.
            };
            draw_vector_icon(c, icon, rect(16., y + 2., 14., 14.), ctx.muted(), None, 1.5)?;
            let digits = c.with_font_family(Some("mono_num"), || {
                c.label_right(&value, rect(106., y, 46., 18.), 12., value_color)?;
                c.label_width(&value, 12.)
            })?;
            let end = 152. - digits - if charging { 14. } else { 0. };
            if charging {
                draw_vector_icon(
                    c,
                    VectorIcon::Bolt,
                    rect(end, y + 3., 11., 11.),
                    ctx.accent_ok(1.),
                    None,
                    1.5,
                )?;
            }
            c.label_left_regular(&d.name, rect(36., y, end - 40., 18.), 12., ctx.ink(1.))?;
            let bar = |w| D2D1_ROUNDED_RECT {
                rect: rect(16., y + 24., w, 6.),
                radiusX: 3.,
                radiusY: 3.,
            };
            c.solid_round_rect(bar(136.), ctx.track())?;
            if let Some(v @ 1..) = val {
                c.solid_round_rect(bar(1.36 * v as f32), color)?;
            }
        } else {
            let x = 20. + i as f32 * (width + 16.);
            let center = D2D_POINT_2F {
                x: x + width / 2.,
                y: 70.,
            };
            c.stroke_circle(center, 20., 4., ctx.track())?;
            if let Some(v) = val {
                c.stroke_arc(center, 20., -90., 3.6 * v as f32, 4., color)?;
            }
            draw_vector_icon(
                c,
                if charging { VectorIcon::Bolt } else { icon },
                rect(center.x - 8., 62., 16., 16.),
                if charging {
                    ctx.accent_ok(1.)
                } else {
                    ctx.muted()
                },
                None,
                1.6,
            )?;
            c.label_regular(&d.name, rect(x, 100., width, 19.), 12., ctx.ink(1.))?;
            let detail = match (d.left, d.right) {
                (Some(l), Some(r)) => format!("L{}% R{}%", l.percent.min(100), r.percent.min(100)),
                _ => value,
            };
            c.with_font_family(Some("mono_num"), || {
                c.label(&detail, rect(x, 124., width, 19.), 12., value_color)
            })?;
        }
    }
    Ok(())
}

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

/// 单台在线外设子卡片：外设矢量图标 + 名称 + L/R 分耳读数 + 充电闪电 + 等宽百分比 + 精密线性电量条。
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

    let display_title = match format_earbuds_detail(dev) {
        Some(lr) if !compact => format!("{} · {lr}", dev.name),
        _ => dev.name.clone(),
    };
    draw_smart_text(
        ctx,
        &display_title,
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

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::event::{BatteryReading, DeviceKind, DeviceTransport};

    fn dev(
        name: &str,
        battery: Option<(u8, bool)>,
        left: Option<(u8, bool)>,
        right: Option<(u8, bool)>,
    ) -> WirelessDevice {
        WirelessDevice {
            id: name.into(),
            name: name.into(),
            kind: DeviceKind::Headset,
            transport: DeviceTransport::Bluetooth,
            online: true,
            battery: battery.map(|(percent, charging)| BatteryReading {
                percent,
                charging: Some(charging),
            }),
            left: left.map(|(percent, charging)| BatteryReading {
                percent,
                charging: Some(charging),
            }),
            right: right.map(|(percent, charging)| BatteryReading {
                percent,
                charging: Some(charging),
            }),
            case: None,
        }
    }

    #[test]
    fn battery_style_resolution_falls_back_to_device_rack() {
        assert_eq!(resolve_battery_style("device_rack"), "device_rack");
        assert_eq!(resolve_battery_style("lowest_bar"), "lowest_bar");
        assert_eq!(resolve_battery_style("power_rings"), "power_rings");
        assert_eq!(resolve_battery_style("unknown"), "device_rack");
    }

    #[test]
    fn lowest_first_sorting_puts_unknown_last() {
        let a = dev("Unknown", None, None, None);
        let b = dev("Mouse", Some((58, false)), None, None);
        let c = dev("Keyboard", Some((9, true)), None, None);
        let d = dev("Earbuds", None, Some((12, false)), Some((80, false)));
        let list = [&a, &b, &c, &d];
        let sorted = sort_lowest_first(&list);
        let names: Vec<&str> = sorted.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, vec!["Keyboard", "Earbuds", "Mouse", "Unknown"]);
    }

    #[test]
    fn low_battery_warning_only_when_unplugged() {
        assert!(is_low_battery_unplugged(Some(12), false));
        assert!(!is_low_battery_unplugged(Some(9), true));
        assert!(!is_low_battery_unplugged(Some(80), false));
        assert!(!is_low_battery_unplugged(None, false));
    }

    #[test]
    fn earbuds_detail_formats_left_and_right() {
        let buds = dev("AirPods Pro", None, Some((85, false)), Some((80, false)));
        assert_eq!(format_earbuds_detail(&buds).as_deref(), Some("L85% R80%"));
        let mouse = dev("MX Master 3S", Some((45, false)), None, None);
        assert_eq!(format_earbuds_detail(&mouse), None);
    }
}
