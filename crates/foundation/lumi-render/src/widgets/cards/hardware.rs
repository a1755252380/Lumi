//! 2 号组件：硬件监控（支持 `sparkline` 微趋势曲线与 `precision_gauge` 精密仪表，严格仅渲染真实有效传感器）。

use std::f32::consts::TAU;

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data, hardware_footer_meta,
    icons::{VectorIcon, draw_vector_icon},
    layout::split_horizontal,
    primitives::{
        WidgetDrawCtx, draw_arc_gauge, draw_linear_meter, draw_smart_text, draw_sparkline,
        draw_sub_card,
    },
    rgba, short_cpu_label,
};

struct Metric<'a> {
    name: &'static str,
    pct: f32,
    text: String,
    peak: Option<f32>,
    history: &'a [f32],
    color: [u8; 3],
}

fn format_metric_pct(pct: f32) -> String {
    let clamped = if pct.is_finite() {
        pct.clamp(0.0, 100.0)
    } else {
        0.0
    };
    format!("{:.0}%", clamped)
}

fn peak_percent(history: &[f32], current: f32) -> Option<f32> {
    let mut peak = None::<f32>;
    for &v in history {
        if v.is_finite() {
            let c = v.clamp(0.0, 100.0);
            peak = Some(peak.map_or(c, |p| p.max(c)));
        }
    }
    if current.is_finite() && peak.is_some() {
        let c = current.clamp(0.0, 100.0);
        peak = peak.map(|p| p.max(c));
    }
    peak
}

fn metric_color(ctx: &WidgetDrawCtx, pct: f32, base: [u8; 3]) -> [u8; 3] {
    if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if pct >= 90.0 {
        ctx.theme.accent.warn
    } else {
        base
    }
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let cpu = data.cpu.is_finite().then(|| data.cpu.clamp(0.0, 100.0));
    let mem = data.mem.is_finite().then(|| data.mem.clamp(0.0, 100.0));
    let gpu = data.gpu.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));

    let mut metrics = Vec::with_capacity(3);
    if let Some(c) = cpu {
        metrics.push(Metric {
            name: "CPU",
            pct: c,
            text: format_metric_pct(c),
            peak: peak_percent(data.cpu_history, c),
            history: data.cpu_history,
            color: metric_color(ctx, c, ctx.theme.accent.primary),
        });
    }
    if let Some(m) = mem {
        metrics.push(Metric {
            name: "内存",
            pct: m,
            text: format_metric_pct(m),
            peak: peak_percent(data.mem_history, m),
            history: data.mem_history,
            color: metric_color(ctx, m, ctx.theme.accent.ok),
        });
    }
    if let Some(g) = gpu {
        metrics.push(Metric {
            name: "GPU",
            pct: g,
            text: format_metric_pct(g),
            peak: None,
            history: &[],
            color: metric_color(ctx, g, ctx.theme.accent.secondary),
        });
    }

    if metrics.is_empty() {
        return draw_empty_state(ctx);
    }

    let is_gauge = resolve_known_style_variant(2, ctx.style_variant) == "precision_gauge";

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, &metrics, is_gauge),
        WidgetSizeClass::Banner => draw_banner(ctx, &metrics, is_gauge),
        _ => draw_grid(ctx, &metrics, data, is_gauge),
    }
}

fn draw_empty_state(ctx: &WidgetDrawCtx) -> Result<()> {
    let content = ctx.layout.content;
    let mid_y = (content.top + content.bottom) * 0.5;
    draw_smart_text(
        ctx,
        "未检测到硬件传感器",
        D2D_RECT_F {
            left: content.left,
            top: mid_y - 16.0,
            right: content.right,
            bottom: mid_y + 2.0,
        },
        13.0,
        true,
        1,
        ctx.ink(0.86),
    )?;
    draw_smart_text(
        ctx,
        "请确认系统遥测服务已启用",
        D2D_RECT_F {
            left: content.left,
            top: mid_y + 3.0,
            right: content.right,
            bottom: mid_y + 21.0,
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )
}

fn draw_gauge_ticks(ctx: &WidgetDrawCtx, center: D2D_POINT_2F, radius: f32) -> Result<()> {
    let outer = radius + 4.0;
    for i in 0..12 {
        let a = (i as f32 / 12.0) * TAU - TAU * 0.25;
        let is_major = i % 3 == 0;
        let inner = if is_major { radius - 2.2 } else { radius + 1.0 };
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: center.x + a.cos() * inner,
                y: center.y + a.sin() * inner,
            },
            D2D_POINT_2F {
                x: center.x + a.cos() * outer,
                y: center.y + a.sin() * outer,
            },
            if is_major { 1.1 } else { 0.7 },
            if is_major { ctx.ink(0.32) } else { ctx.ink(0.16) },
        )?;
    }
    Ok(())
}

fn draw_sparkline_with_grid(ctx: &WidgetDrawCtx, rect: D2D_RECT_F, m: &Metric<'_>) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w > 8.0 && h > 16.0 {
        for frac in [0.25_f32, 0.5, 0.75] {
            let y = rect.top + h * frac;
            ctx.canvas.stroke_line(
                D2D_POINT_2F { x: rect.left + 2.0, y },
                D2D_POINT_2F { x: rect.right - 2.0, y },
                0.6,
                ctx.ink(if (frac - 0.5).abs() < 0.01 { 0.14 } else { 0.07 }),
            )?;
        }
    }
    draw_sparkline(ctx, rect, m.history, m.color, true)?;
    if let Some(peak) = m.peak {
        let pts: Vec<f32> = m.history.iter().copied().filter(|v| v.is_finite()).collect();
        if pts.len() >= 2 && w > 12.0 && h > 12.0 {
            let raw_min = pts.iter().copied().fold(f32::INFINITY, f32::min);
            let raw_max = pts.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if raw_max - raw_min > 0.5
                && let Some((peak_i, _)) = pts
                    .iter()
                    .enumerate()
                    .max_by(|a, b| a.1.total_cmp(b.1))
            {
                let min_v = (raw_min * 0.85).min(raw_min - 2.0);
                let max_v = raw_max.max(min_v + 10.0);
                let span = (max_v - min_v).max(1.0);
                let pad_x = 3.5_f32.min(w * 0.1);
                let pad_top = 4.0_f32.min(h * 0.2);
                let pad_bot = 3.0_f32.min(h * 0.15);
                let x = rect.left + pad_x + (peak_i as f32 / (pts.len() - 1) as f32) * (w - pad_x * 2.0).max(1.0);
                let norm = ((peak - min_v) / span).clamp(0.0, 1.0);
                let y = rect.bottom - pad_bot - norm * (h - pad_top - pad_bot).max(1.0);
                ctx.canvas.stroke_circle(
                    D2D_POINT_2F { x, y },
                    3.2,
                    1.0,
                    rgba(m.color, 0.72),
                )?;
            }
        }
    }
    Ok(())
}

fn draw_small(ctx: &WidgetDrawCtx, metrics: &[Metric<'_>], is_gauge: bool) -> Result<()> {
    let content = ctx.layout.content;
    let primary = &metrics[0];
    let secondary = metrics.get(1);

    if is_gauge {
        let ch = (content.bottom - content.top).max(1.0);
        let radius = (ch * 0.28).clamp(24.0, 36.0);
        let center = D2D_POINT_2F {
            x: (content.left + content.right) * 0.5,
            y: content.top + radius + 8.0,
        };
        draw_gauge_ticks(ctx, center, radius)?;
        draw_arc_gauge(ctx, center, radius, 5.5, primary.pct / 100.0, primary.color)?;
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(
                &primary.text,
                D2D_RECT_F {
                    left: center.x - radius,
                    top: center.y - 11.0,
                    right: center.x + radius,
                    bottom: center.y + 11.0,
                },
                15.0,
                ctx.ink(0.98),
            )
        })?;
        ctx.canvas.label_regular(
            primary.name,
            D2D_RECT_F {
                left: center.x - radius,
                top: center.y + radius * 0.32,
                right: center.x + radius,
                bottom: center.y + radius * 0.32 + 14.0,
            },
            10.0,
            ctx.muted(),
        )?;

        let footer = match (secondary, metrics.get(2)) {
            (Some(s), Some(t)) => format!("{} {} · {} {}", s.name, s.text, t.name, t.text),
            (Some(s), None) => format!("{} {}", s.name, s.text),
            _ => "单传感器模式".to_string(),
        };
        ctx.canvas.label_regular(
            &footer,
            D2D_RECT_F {
                left: content.left,
                top: content.bottom - 18.0,
                right: content.right,
                bottom: content.bottom,
            },
            11.0,
            ctx.muted(),
        )?;
        return Ok(());
    }

    // Small sparkline：主指标 + 峰值 + 曲线 + 底部次指标行
    let head = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.right,
        bottom: content.top + 18.0,
    };
    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Cpu,
        D2D_RECT_F {
            left: head.left,
            top: head.top + 1.5,
            right: head.left + 14.0,
            bottom: head.top + 15.5,
        },
        ctx.muted(),
        None,
        1.4,
    )?;
    draw_smart_text(
        ctx,
        primary.name,
        D2D_RECT_F {
            left: head.left + 19.0,
            right: head.right - 56.0,
            ..head
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;
    if let Some(peak) = primary.peak {
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label_right(
                &format!("峰值 {}", format_metric_pct(peak)),
                D2D_RECT_F {
                    left: head.right - 64.0,
                    ..head
                },
                10.5,
                ctx.muted(),
            )
        })?;
    }
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &primary.text,
            D2D_RECT_F {
                left: content.left,
                top: content.top + 20.0,
                right: content.right,
                bottom: content.top + 52.0,
            },
            27.0,
            ctx.ink(1.0),
        )
    })?;
    let spark_r = D2D_RECT_F {
        left: content.left,
        top: content.top + 56.0,
        right: content.right,
        bottom: content.bottom - 24.0,
    };
    draw_sparkline_with_grid(ctx, spark_r, primary)?;

    let footer = match (secondary, metrics.get(2)) {
        (Some(s), Some(t)) => format!("{} {} · {} {}", s.name, s.text, t.name, t.text),
        (Some(s), None) => format!("{} {}", s.name, s.text),
        _ => "单传感器模式".to_string(),
    };
    draw_smart_text(
        ctx,
        &footer,
        D2D_RECT_F {
            left: content.left,
            top: content.bottom - 18.0,
            right: content.right,
            bottom: content.bottom,
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )?;
    Ok(())
}

fn draw_banner(ctx: &WidgetDrawCtx, metrics: &[Metric<'_>], is_gauge: bool) -> Result<()> {
    let content = ctx.layout.content;
    let weights = vec![1.0; metrics.len()];
    let cols = split_horizontal(content, &weights, ctx.layout.gap.clamp(6.0, 10.0));

    for (tile, m) in cols.into_iter().zip(metrics.iter()) {
        if ctx.theme.material != "borderless" {
            let r = ctx.concentric_radius_for(tile).clamp(8.0, 14.0);
            draw_sub_card(ctx, tile, r)?;
        }
        if is_gauge {
            let cy = (tile.top + tile.bottom) * 0.5;
            let radius = ((tile.bottom - tile.top) * 0.34).clamp(15.0, 22.0);
            let center = D2D_POINT_2F {
                x: tile.left + radius + 10.0,
                y: cy,
            };
            draw_arc_gauge(ctx, center, radius, 4.0, m.pct / 100.0, m.color)?;
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(
                    &m.text,
                    D2D_RECT_F {
                        left: center.x - radius,
                        top: center.y - 8.0,
                        right: center.x + radius,
                        bottom: center.y + 8.0,
                    },
                    10.5,
                    ctx.ink(0.96),
                )
            })?;
            draw_smart_text(
                ctx,
                m.name,
                D2D_RECT_F {
                    left: center.x + radius + 8.0,
                    top: cy - 9.0,
                    right: tile.right - 6.0,
                    bottom: cy + 9.0,
                },
                11.5,
                true,
                1,
                ctx.ink(0.88),
            )?;
        } else {
            draw_smart_text(
                ctx,
                m.name,
                D2D_RECT_F {
                    left: tile.left + 10.0,
                    top: tile.top + 8.0,
                    right: tile.right - 46.0,
                    bottom: tile.top + 24.0,
                },
                11.0,
                false,
                1,
                ctx.muted(),
            )?;
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_right(
                    &m.text,
                    D2D_RECT_F {
                        left: tile.right - 48.0,
                        top: tile.top + 6.0,
                        right: tile.right - 10.0,
                        bottom: tile.top + 25.0,
                    },
                    13.5,
                    ctx.ink(0.98),
                )
            })?;
            let meter_r = D2D_RECT_F {
                left: tile.left + 10.0,
                top: tile.bottom - 14.0,
                right: tile.right - 10.0,
                bottom: tile.bottom - 9.0,
            };
            draw_linear_meter(ctx, meter_r, m.pct / 100.0, m.color)?;
        }
    }
    Ok(())
}

fn draw_grid(
    ctx: &WidgetDrawCtx,
    metrics: &[Metric<'_>],
    data: &Data,
    is_gauge: bool,
) -> Result<()> {
    let content = ctx.layout.content;
    let footer_h = 20.0;
    let tiles_area = D2D_RECT_F {
        left: content.left,
        top: content.top,
        right: content.right,
        bottom: (content.bottom - footer_h - 6.0).max(content.top + 64.0),
    };

    let weights = vec![1.0; metrics.len()];
    let cols = split_horizontal(tiles_area, &weights, ctx.layout.gap);

    for (tile, m) in cols.into_iter().zip(metrics.iter()) {
        if ctx.theme.material != "borderless" {
            let r = ctx.concentric_radius_for(tile).clamp(8.0, 16.0);
            draw_sub_card(ctx, tile, r)?;
        }
        let tw = tile.right - tile.left;
        let th = tile.bottom - tile.top;

        if is_gauge {
            // 精密仪表变体：垂直居中圆环 + 百分比 + 指标名
            let radius = (tw.min(th) * 0.30).clamp(20.0, 38.0);
            let center = D2D_POINT_2F {
                x: (tile.left + tile.right) * 0.5,
                y: tile.top + th * 0.44,
            };
            draw_gauge_ticks(ctx, center, radius)?;
            draw_arc_gauge(ctx, center, radius, 5.2, m.pct / 100.0, m.color)?;
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label(
                    &m.text,
                    D2D_RECT_F {
                        left: center.x - radius,
                        top: center.y - 10.0,
                        right: center.x + radius,
                        bottom: center.y + 10.0,
                    },
                    (radius * 0.48).clamp(11.5, 16.0),
                    ctx.ink(0.98),
                )
            })?;
            ctx.canvas.label(
                m.name,
                D2D_RECT_F {
                    left: tile.left + 6.0,
                    top: (center.y + radius + 4.0).min(tile.bottom - 20.0),
                    right: tile.right - 6.0,
                    bottom: tile.bottom - 4.0,
                },
                12.0,
                ctx.muted(),
            )?;
        } else {
            // 微趋势曲线变体
            draw_smart_text(
                ctx,
                m.name,
                D2D_RECT_F {
                    left: tile.left + 10.0,
                    top: tile.top + 8.0,
                    right: tile.right - 52.0,
                    bottom: tile.top + 26.0,
                },
                11.5,
                true,
                1,
                ctx.muted(),
            )?;
            ctx.canvas.with_font_family(Some("mono_num"), || {
                ctx.canvas.label_right(
                    &m.text,
                    D2D_RECT_F {
                        left: tile.right - 56.0,
                        top: tile.top + 6.0,
                        right: tile.right - 10.0,
                        bottom: tile.top + 28.0,
                    },
                    16.0,
                    ctx.ink(1.0),
                )
            })?;

            if m.history.len() >= 2 {
                let spark_r = D2D_RECT_F {
                    left: tile.left + 8.0,
                    top: tile.top + 32.0,
                    right: tile.right - 8.0,
                    bottom: tile.bottom - 10.0,
                };
                draw_sparkline_with_grid(ctx, spark_r, m)?;
            } else {
                // 无历史曲线（如 GPU 瞬时读数）：使用干净的线性计量条
                let meter_y = tile.top + th * 0.62;
                draw_linear_meter(
                    ctx,
                    D2D_RECT_F {
                        left: tile.left + 10.0,
                        top: meter_y,
                        right: tile.right - 10.0,
                        bottom: meter_y + 6.0,
                    },
                    m.pct / 100.0,
                    m.color,
                )?;
            }
        }
    }

    // 底部精简硬件元信息（CPU 简称 + 状态摘要）
    let footer_r = D2D_RECT_F {
        left: content.left,
        top: content.bottom - footer_h,
        right: content.right,
        bottom: content.bottom,
    };
    let cpu_name = short_cpu_label();
    let (_, meta) = hardware_footer_meta(data.cpu, data.mem);
    let mid_x = content.left + (content.right - content.left) * 0.56;
    draw_smart_text(
        ctx,
        cpu_name,
        D2D_RECT_F {
            right: mid_x,
            ..footer_r
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.label_right(
        &meta,
        D2D_RECT_F {
            left: mid_x + 4.0,
            ..footer_r
        },
        11.0,
        ctx.muted(),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hardware_style_variant_resolution_and_fallback() {
        assert_eq!(resolve_known_style_variant(2, "sparkline"), "sparkline");
        assert_eq!(resolve_known_style_variant(2, "precision_gauge"), "precision_gauge");
        assert_eq!(resolve_known_style_variant(2, "precision_gauges"), "precision_gauge");
        assert_eq!(resolve_known_style_variant(2, "gauge"), "precision_gauge");
        assert_eq!(resolve_known_style_variant(2, "unknown"), "sparkline");
    }

    #[test]
    fn hardware_formatting_and_peak_calculation() {
        assert_eq!(format_metric_pct(0.0), "0%");
        assert_eq!(format_metric_pct(34.4), "34%");
        assert_eq!(format_metric_pct(100.0), "100%");
        assert_eq!(format_metric_pct(145.0), "100%");
        assert_eq!(format_metric_pct(-3.0), "0%");
        assert_eq!(format_metric_pct(f32::NAN), "0%");
        assert_eq!(peak_percent(&[], 34.0), None);
        assert_eq!(peak_percent(&[22.0, f32::NAN, 41.0, 35.0], 34.0), Some(41.0));
        assert_eq!(peak_percent(&[22.0, 35.0], 98.0), Some(98.0));
        assert_eq!(peak_percent(&[0.0, 0.0], 0.0), Some(0.0));
    }
}
