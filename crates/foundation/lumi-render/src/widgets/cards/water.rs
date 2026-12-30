//! 16 号组件：饮水记录（`default` 构型；水位条 + 今日/目标 ml + 达标徽章 + `+250ml` 直操；支持 `small` / `medium`）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::D2D_RECT_F,
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data,
    primitives::{WidgetDrawCtx, draw_linear_meter},
    rgba,
};

/// 饮水记录展示状态。
#[derive(Clone, Debug, PartialEq)]
struct WaterView {
    ml: u32,
    goal_ml: u32,
    ratio: f32,
    pct: u32,
    cups_filled: usize,
    reached: bool,
    empty: bool,
}

impl WaterView {
    fn from_cfg(cfg: &DesktopWidgets) -> Self {
        let ml = cfg.water_ml;
        let goal_ml = if cfg.water_goal_ml == 0 {
            2000
        } else {
            cfg.water_goal_ml
        };
        let ratio = (ml as f32 / goal_ml as f32).clamp(0.0, 1.0);
        let pct = ((ml as f32 / goal_ml as f32) * 100.0).round() as u32;
        let cups_filled = ((ml as f32 / 250.0).floor() as usize).min(8);
        Self {
            ml,
            goal_ml,
            ratio,
            pct,
            cups_filled,
            reached: ml >= goal_ml,
            empty: ml == 0,
        }
    }

    fn status_hint(&self) -> String {
        if self.ml >= self.goal_ml {
            let extra = self.ml - self.goal_ml;
            if extra == 0 {
                "已达每日目标".to_string()
            } else {
                format!("超出目标 +{extra} ml")
            }
        } else {
            format!("还差 {} ml", self.goal_ml - self.ml)
        }
    }
}

fn volume(ml: u32) -> String {
    if ml < 1000 { ml.to_string() } else { format!("{},{:03}", ml / 1000, ml % 1000) }
}

fn draw_volume(ctx: &WidgetDrawCtx, ml: u32, rect: D2D_RECT_F, size: f32, unit: f32) -> Result<()> {
    let value = volume(ml);
    ctx.canvas.with_font_family(Some("display_num"), || {
        let width = ctx.canvas.label_width(&value, size)?.max(1.0);
        let scale = ((rect.right - rect.left - unit * 1.6) / width).clamp(0.1, 1.0);
        ctx.canvas.label_left_regular(&value, rect, size * scale, ctx.ink(1.0))?;
        let dy = (size * scale - unit) * 0.34;
        ctx.canvas.label_left_regular("ml", D2D_RECT_F {
            left: rect.left + width * scale + 4.0, top: rect.top + dy,
            bottom: rect.bottom + dy, ..rect
        }, unit, ctx.muted())
    })
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let mut view = WaterView::from_cfg(cfg);
    let now = data.now.unwrap_or_else(|| unsafe {
        windows::Win32::System::SystemInformation::GetLocalTime()
    });
    if cfg.water_date != format!("{:04}-{:02}-{:02}", now.wYear, now.wMonth, now.wDay) {
        view.empty = true;
    }
    let accent_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if view.reached {
        ctx.theme.accent.ok
    } else {
        ctx.theme.accent.primary
    };

    if view.empty {
        return draw_empty(ctx, accent_rgb);
    }

    match ctx.size_class {
        WidgetSizeClass::Small | WidgetSizeClass::Banner => draw_small(ctx, &view, accent_rgb),
        _ => draw_medium(ctx, &view, accent_rgb),
    }
}

fn draw_empty(ctx: &WidgetDrawCtx, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let cy = (c.top + c.bottom) * 0.5;
    ctx.canvas.label(
        "今日尚未记录饮水",
        D2D_RECT_F {
            left: c.left,
            top: cy - 8.0,
            right: c.right,
            bottom: cy + 7.0,
        },
        12.5,
        ctx.ink(0.92),
    )?;

    let btn_w = (c.right - c.left).min(136.0);
    let btn_r = D2D_RECT_F {
        left: (c.left + c.right - btn_w) * 0.5,
        top: cy + 16.0,
        right: (c.left + c.right + btn_w) * 0.5,
        bottom: cy + 40.0,
    };
    let hovered = ctx.is_hovered_rect(btn_r);
    let x = (btn_r.left + btn_r.right) * 0.5;
    ctx.canvas.stroke_polyline(&[(x - 47.0, cy + 37.0), (x + 47.0, cy + 37.0)],
        1.0, rgba(accent_rgb, if hovered { 1.0 } else { 0.55 }))?;
    ctx.canvas.label(
        "记录第一杯 (+250ml)",
        btn_r,
        11.0,
        if ctx.is_monochrome() {
            ctx.ink(0.95)
        } else {
            rgba(accent_rgb, 1.0)
        },
    )?;
    ctx.push_action("water.add_250", btn_r);
    Ok(())
}

fn draw_add_button(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    label: &str,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let hovered = ctx.is_hovered_rect(rect);
    let col = if ctx.is_monochrome() {
        ctx.ink(0.96)
    } else {
        rgba(accent_rgb, 1.0)
    };
    ctx.canvas.with_font_family(Some("mono_num"), || {
        ctx.canvas.label(label, rect, if hovered { 12.0 } else { 11.5 }, col)
    })?;
    ctx.push_action("water.add_250", rect);
    Ok(())
}

fn draw_small(ctx: &WidgetDrawCtx, view: &WaterView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 18.0,
    };
    ctx.canvas
        .label_left("饮水记录", head_r, 11.5, ctx.muted())?;
    let right_badge = if view.reached {
        "已达标".to_string()
    } else {
        format!("{}%", view.pct)
    };
    let badge_col = if view.reached && !ctx.is_monochrome() {
        rgba(accent_rgb, 0.96)
    } else {
        ctx.muted()
    };
    ctx.canvas.label_right(&right_badge, head_r, 11.5, badge_col)?;

    let cy = (c.top + c.bottom) * 0.5;
    let num_r = D2D_RECT_F {
        left: c.left,
        top: cy - 28.0,
        right: c.right,
        bottom: cy + 10.0,
    };
    draw_volume(ctx, view.ml, num_r, 36.0, 14.0)?;

    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: c.left,
            top: cy + 14.0,
            right: c.right,
            bottom: cy + 19.0,
        },
        view.ratio,
        accent_rgb,
    )?;

    let bot_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 22.0,
        right: c.right,
        bottom: c.bottom,
    };
    ctx.canvas.label_left_regular(
        &format!("目标 {}", volume(view.goal_ml)),
        bot_r,
        11.0,
        ctx.muted(),
    )?;
    let add_r = D2D_RECT_F {
        left: bot_r.right - 64.0,
        top: bot_r.top,
        right: bot_r.right,
        bottom: bot_r.bottom,
    };
    draw_add_button(ctx, add_r, "+250ml", accent_rgb)
}

fn draw_medium(ctx: &WidgetDrawCtx, view: &WaterView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;

    // 顶栏：标题 + 达标/目标徽章 + +250ml 按钮
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 24.0,
    };
    ctx.canvas
        .label_left("饮水记录", head_r, 13.5, ctx.ink(0.96))?;

    let add_r = D2D_RECT_F {
        left: head_r.right - 72.0,
        top: head_r.top,
        right: head_r.right,
        bottom: head_r.bottom,
    };
    draw_add_button(ctx, add_r, "+250 ml", accent_rgb)?;

    let goal_text = if view.reached {
        "已达每日目标".to_string()
    } else {
        format!("目标 {} ml", volume(view.goal_ml))
    };
    ctx.canvas.label_left_regular(
        &goal_text,
        D2D_RECT_F {
            left: head_r.left + 74.0,
            top: head_r.top,
            right: add_r.left - 10.0,
            bottom: head_r.bottom,
        },
        11.5,
        if view.reached && !ctx.is_monochrome() {
            rgba(accent_rgb, 0.96)
        } else {
            ctx.muted()
        },
    )?;

    // 左下：大读数 + 剩余/超出提示 + 线性水位条
    let cups_w = 112.0;
    let left_r = c.right - cups_w - 18.0;
    let num_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 76.0,
        right: left_r,
        bottom: c.bottom - 30.0,
    };
    draw_volume(ctx, view.ml, num_r, 46.0, 18.0)?;

    let hint_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 28.0,
        right: left_r,
        bottom: c.bottom - 10.0,
    };
    ctx.canvas
        .label_left_regular(&view.status_hint(), hint_r, 11.5, ctx.muted())?;

    // 右下：8 杯水位阶梯柱状刻度
    let bar_w = 10.0;
    let bar_gap = 5.0;
    let base_y = c.bottom - 4.0;
    let start_x = c.right - (8.0 * bar_w + 7.0 * bar_gap);
    let track_col = ctx.ink(if ctx.light { 0.11 } else { 0.14 });
    for i in 0..8 {
        let on = i < view.cups_filled;
        let bar_h = 18.0 + (i % 2) as f32 * 4.0 + if on { 10.0 } else { 0.0 };
        let x = start_x + i as f32 * (bar_w + bar_gap);
        let r = D2D_RECT_F {
            left: x,
            top: base_y - bar_h,
            right: x + bar_w,
            bottom: base_y,
        };
        let fill = if on {
            rgba(accent_rgb, if ctx.is_monochrome() { 0.88 } else { 0.94 })
        } else {
            track_col
        };
        ctx.canvas.solid_round_rect(
            D2D1_ROUNDED_RECT {
                rect: r,
                radiusX: 4.5,
                radiusY: 4.5,
            },
            fill,
        )?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::layout::compute_card_layout,
    };

    #[test]
    fn water_view_handles_empty_partial_and_exceeded() {
        let empty = WaterView::from_cfg(&DesktopWidgets {
            water_ml: 0,
            water_goal_ml: 2000,
            ..Default::default()
        });
        assert!(empty.empty);
        assert!(!empty.reached);
        assert_eq!(empty.cups_filled, 0);

        let partial = WaterView::from_cfg(&DesktopWidgets {
            water_ml: 750,
            water_goal_ml: 2000,
            ..Default::default()
        });
        assert!(!partial.empty);
        assert!(!partial.reached);
        assert_eq!(partial.cups_filled, 3);
        assert_eq!(partial.status_hint(), "还差 1250 ml");

        let exceeded = WaterView::from_cfg(&DesktopWidgets {
            water_ml: 2250,
            water_goal_ml: 2000,
            ..Default::default()
        });
        assert!(exceeded.reached);
        assert_eq!(exceeded.ratio, 1.0);
        assert_eq!(exceeded.cups_filled, 8);
        assert_eq!(exceeded.status_hint(), "超出目标 +250 ml");
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn water_renders_and_emits_add_action() {
        let surface = OffscreenSurface::new(360, 180).unwrap();
        let mut px = vec![0u8; 360 * 180 * 4];
        let theme = resolve_surface_theme(
            "liquid_glass",
            ThemePolarity::Dark,
            LocalWallpaperSample::fallback(false),
            65,
            None,
        );
        let layout = compute_card_layout(WidgetSizeClass::Medium, 352.0, 168.0);
        for ml in [0_u32, 1250, 2250] {
            let cfg = DesktopWidgets {
                water_ml: ml,
                water_goal_ml: 2000,
                ..Default::default()
            };
            surface
                .draw_rgba(96, &mut px, |canvas| {
                    let ctx = WidgetDrawCtx::new(
                        canvas,
                        theme,
                        WidgetSizeClass::Medium,
                        "default",
                        352.0,
                        168.0,
                        layout.outer_radius,
                        layout,
                        false,
                        0.0,
                        None,
                    );
                    draw(&ctx, &cfg, &Data::default())?;
                    assert!(
                        ctx.take_actions()
                            .iter()
                            .any(|h| h.action_id == "water.add_250")
                    );
                    Ok(())
                })
                .unwrap();
            assert!(px.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        }
    }
}
