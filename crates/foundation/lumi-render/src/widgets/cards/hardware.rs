//! 2 号组件：硬件监控（支持 `sparkline` 微趋势曲线与 `precision_gauge` 精密仪表，严格仅渲染真实有效传感器）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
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
    short_cpu_label,
};

struct Metric<'a> {
    name: &'static str,
    pct: f32,
    text: String,
    history: &'a [f32],
    color: [u8; 3],
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let cpu = if data.cpu.is_finite() {
        data.cpu.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let mem = if data.mem.is_finite() {
        data.mem.clamp(0.0, 100.0)
    } else {
        0.0
    };
    let gpu = data.gpu.filter(|v| v.is_finite()).map(|v| v.clamp(0.0, 100.0));

    let mut metrics = Vec::with_capacity(3);
    metrics.push(Metric {
        name: "CPU",
        pct: cpu,
        text: format!("{:.0}%", cpu),
        history: data.cpu_history,
        color: ctx.theme.accent.primary,
    });
    metrics.push(Metric {
        name: "内存",
        pct: mem,
        text: format!("{:.0}%", mem),
        history: data.mem_history,
        color: ctx.theme.accent.ok,
    });
    if let Some(g) = gpu {
        metrics.push(Metric {
            name: "GPU",
            pct: g,
            text: format!("{:.0}%", g),
            history: &[],
            color: ctx.theme.accent.secondary,
        });
    }

    let is_gauge = matches!(ctx.style_variant, "precision_gauge" | "precision_gauges");

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, &metrics, is_gauge),
        WidgetSizeClass::Banner => draw_banner(ctx, &metrics, is_gauge),
        _ => draw_grid(ctx, &metrics, data, is_gauge),
    }
}

fn draw_small(ctx: &WidgetDrawCtx, metrics: &[Metric<'_>], is_gauge: bool) -> Result<()> {
    let content = ctx.layout.content;
    let cpu = &metrics[0];
    let mem = &metrics[1];

    if is_gauge {
        let ch = (content.bottom - content.top).max(1.0);
        let radius = (ch * 0.28).clamp(24.0, 36.0);
        let center = D2D_POINT_2F {
            x: (content.left + content.right) * 0.5,
            y: content.top + radius + 8.0,
        };
        draw_arc_gauge(ctx, center, radius, 5.5, cpu.pct / 100.0, cpu.color)?;
        ctx.canvas.with_font_family(Some("mono_num"), || {
            ctx.canvas.label(
                &cpu.text,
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
            "CPU",
            D2D_RECT_F {
                left: center.x - radius,
                top: center.y + radius * 0.32,
                right: center.x + radius,
                bottom: center.y + radius * 0.32 + 14.0,
            },
            10.0,
            ctx.muted(),
        )?;

        let footer = if let Some(gpu) = metrics.get(2) {
            format!("内存 {} · GPU {}", mem.text, gpu.text)
        } else {
            format!("内存 {}", mem.text)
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

    // Small sparkline：CPU 主指标 + 曲线 + 底部内存/GPU 精简行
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
        "CPU",
        D2D_RECT_F {
            left: head.left + 19.0,
            ..head
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label_left(
            &cpu.text,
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
    draw_sparkline(ctx, spark_r, cpu.history, cpu.color, true)?;

    let footer = if let Some(gpu) = metrics.get(2) {
        format!("内存 {} · GPU {}", mem.text, gpu.text)
    } else {
        format!("内存 {}", mem.text)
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
                draw_sparkline(ctx, spark_r, m.history, m.color, true)?;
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
