//! 2 号组件：硬件监控（支持 `sparkline` 微趋势曲线与 `precision_gauge` 精密仪表，严格仅渲染真实有效传感器）。

use super::rect;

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
    primitives::{WidgetDrawCtx, draw_linear_meter, draw_smart_text},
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
        ctx.danger_rgb()
    } else if pct >= 75. {
        ctx.theme.accent.warn
    } else {
        base
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let cpu = data.cpu.is_finite().then(|| data.cpu.clamp(0.0, 100.0));
    let mem = data.mem.is_finite().then(|| data.mem.clamp(0.0, 100.0));
    let gpu = data
        .gpu
        .filter(|v| v.is_finite())
        .map(|v| v.clamp(0.0, 100.0));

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
            color: metric_color(ctx, m, ctx.theme.accent.primary),
        });
    }
    if let Some(g) = gpu {
        metrics.push(Metric {
            name: "GPU",
            pct: g,
            text: format_metric_pct(g),
            peak: None,
            history: &[],
            color: metric_color(ctx, g, ctx.theme.accent.primary),
        });
    }

    if metrics.is_empty() {
        return draw_empty_state(ctx);
    }

    let is_gauge = resolve_known_style_variant(2, ctx.style_variant) == "precision_gauge";

    let quiet = cfg.effective_ambient(2) && ctx.hover < 0.35;
    if quiet {
        for metric in &mut metrics {
            metric.color = ctx.theme.ink_rgb;
        }
    }
    draw_metrics(ctx, &metrics, data, is_gauge, quiet)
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

fn trend(ctx: &WidgetDrawCtx, m: &Metric, r: D2D_RECT_F) -> Result<()> {
    let c = ctx.canvas;
    let points: Vec<_> = m
        .history
        .iter()
        .enumerate()
        .filter(|(_, v)| v.is_finite())
        .map(|(i, v)| {
            (
                r.left
                    + i as f32 * (r.right - r.left)
                        / m.history.len().saturating_sub(1).max(1) as f32,
                r.bottom - 2. - v.clamp(0., 100.) * (r.bottom - r.top - 4.) / 100.,
            )
        })
        .collect();
    if points.len() < 2 {
        return draw_linear_meter(
            ctx,
            rect(r.left, (r.top + r.bottom) * 0.5, r.right - r.left, 4.),
            m.pct / 100.,
            m.color,
        );
    }
    c.fill_linear_polygon(&points, r.bottom, rgba(m.color, 0.18), rgba(m.color, 0.))?;
    let ink = rgba(m.color, 1.);
    c.stroke_polyline(&points, 2., ink)?;
    let (x, y) = points[points.len() - 1];
    c.fill_circle(D2D_POINT_2F { x, y }, 2.6, ink)
}

fn dial(ctx: &WidgetDrawCtx, m: &Metric, x: f32, y: f32, size: f32) -> Result<()> {
    let c = ctx.canvas;
    let s = size / 68.;
    let pt = D2D_POINT_2F { x, y };
    let ink = rgba(m.color, 1.);
    c.stroke_arc(pt, 25. * s, 137., 266.4, 4.5 * s, ctx.track())?;
    if m.pct > 0. {
        c.stroke_arc(pt, 25. * s, 137., 2.664 * m.pct, 4.5 * s, ink)?;
    }
    if m.name == "CPU" {
        draw_vector_icon(
            c,
            VectorIcon::Cpu,
            rect(x - 10., y - 10., 20., 20.),
            ctx.ink(0.88),
            None,
            1.6,
        )?;
    } else {
        let fg = ctx.ink(0.88);
        c.stroke_round_rect(
            windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                rect: rect(x - 10., y - 6., 20., 12.),
                radiusX: 2.,
                radiusY: 2.,
            },
            fg,
            1.5,
        )?;
        if m.name == "GPU" {
            c.stroke_circle(pt, 3., 1.5, fg)?;
        } else {
            for dx in [-6., 0., 6.] {
                c.stroke_polyline(&[(x + dx, y - 2.), (x + dx, y + 2.)], 2., fg)?;
                c.stroke_polyline(&[(x + dx, y + 6.), (x + dx, y + 8.)], 1.5, fg)?;
            }
        }
    }
    c.with_font_family(Some("mono_num"), || {
        c.label(
            &m.text,
            rect(x - size / 2., y + 22. * s - 9., size, 18.),
            13. * s,
            ctx.ink(1.),
        )
    })
}

fn draw_metrics(
    ctx: &WidgetDrawCtx,
    metrics: &[Metric],
    data: &Data,
    gauge: bool,
    quiet: bool,
) -> Result<()> {
    let c = ctx.canvas;
    let small = ctx.size_class == WidgetSizeClass::Small;
    let wide = ctx.size_class == WidgetSizeClass::Wide;
    let (memory, cores) = if small || quiet {
        Default::default()
    } else {
        hardware_footer_meta(data.cpu, data.mem)
    };
    let count = if small { 1 } else { metrics.len() };
    let (pad, gap) = if wide {
        (24., 24.)
    } else if small {
        (16., 0.)
    } else {
        (20., 16.)
    };
    let width = (ctx.width - 2. * pad - gap * (count - 1) as f32) / count as f32;
    if wide {
        c.label_left("系统硬件遥测", rect(pad, 16., 180., 24.), 15., ctx.ink(1.))?;
        if count < 3 {
            c.label_right(
                &format!("仅显示 {count} 项有效传感器"),
                rect(220., 16., ctx.width - 244., 24.),
                12.,
                ctx.muted(),
            )?;
        }
    }
    for (i, m) in metrics.iter().take(count).enumerate() {
        let x = pad + i as f32 * (width + gap);
        let mid = x + width / 2.;
        let sub = match m.name {
            "CPU" if small => short_cpu_label(),
            "CPU" => cores.split(" ·").next().unwrap_or(&cores),
            "内存" => memory.strip_prefix("内存 ").unwrap_or("内存占用"),
            _ => "图形负载",
        };
        if small {
            c.label_left(m.name, rect(x, 12., 62., 22.), 13., ctx.ink(1.))?;
            if !quiet {
                if let Some(peak) = m.peak {
                    c.label_right(
                        &format!("峰值 {peak:.0}%"),
                        rect(70., 12., 82., 22.),
                        12.,
                        ctx.muted(),
                    )?;
                }
            }
            if gauge {
                dial(ctx, m, mid, 80., 84.)?;
            } else {
                let n = m.text.trim_end_matches('%');
                c.with_font_family(Some("mono_num"), || {
                    c.label_left(n, rect(x, 35., 90., 48.), 38., ctx.ink(1.))
                })?;
                c.label_left(
                    "%",
                    rect(x + n.len() as f32 * 23. + 2., 52., 32., 26.),
                    18.,
                    ctx.muted(),
                )?;
                trend(ctx, m, rect(x, 89., width, 36.))?;
            }
            if !quiet {
                draw_smart_text(
                    ctx,
                    sub,
                    rect(x, 131., width, 24.),
                    12.,
                    false,
                    1,
                    ctx.muted(),
                )?;
            }
        } else if gauge && wide {
            dial(ctx, m, x + 36., 120., 72.)?;
            c.label_left(
                m.name,
                rect(x + 78., 90., width - 78., 24.),
                14.,
                ctx.ink(1.),
            )?;
            if !quiet {
                draw_smart_text(
                    ctx,
                    sub,
                    rect(x + 78., 115., width - 78., 42.),
                    12.,
                    false,
                    2,
                    ctx.muted(),
                )?;
            }
        } else if gauge {
            dial(ctx, m, mid, 55., 76.)?;
            c.label(m.name, rect(x, 99., width, 22.), 13., ctx.ink(1.))?;
            if !quiet {
                c.label_regular(sub, rect(x, 123., width, 22.), 12., ctx.muted())?;
            }
        } else {
            let top = if wide { 57. } else { 24. };
            c.label_left(m.name, rect(x, top, 40., 32.), 13., ctx.muted())?;
            c.label_right(
                &m.text,
                rect(x + 33., top, width - 33., 32.),
                if wide { 24. } else { 18. },
                ctx.ink(1.),
            )?;
            let w = width.min(if wide { 136. } else { 88. });
            trend(
                ctx,
                m,
                rect(
                    mid - w / 2.,
                    if wide { 105. } else { 68. },
                    w,
                    if wide { 38. } else { 28. },
                ),
            )?;
            if !quiet {
                c.label_regular(
                    sub,
                    rect(x, if wide { 160. } else { 116. }, width, 22.),
                    12.,
                    ctx.muted(),
                )?;
            }
        }
    }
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
