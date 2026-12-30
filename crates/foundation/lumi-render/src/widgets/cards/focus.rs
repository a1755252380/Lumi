//! 10 号组件：专注计时器（`ring` 环形进度 / `flip` 翻页数字双构型；支持 `banner` / `small` / `medium`）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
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
    primitives::{
        WidgetDrawCtx, draw_arc_gauge, draw_linear_meter, draw_smart_text, draw_sub_card_alpha,
    },
    rgba,
};

/// 解析后的专注计时器渲染状态。
#[derive(Clone, Debug, PartialEq)]
struct FocusView {
    empty: bool,
    started: bool,
    running: bool,
    is_break: bool,
    task: String,
    total_seconds: u32,
    remaining_seconds: u32,
    preset_minutes: u32,
    progress: f32,
    mins: u32,
    secs: u32,
}

impl FocusView {
    fn from_inputs(cfg: &DesktopWidgets, data: &Data) -> Self {
        let preset_minutes = cfg.focus_minutes;
        if let Some(snap) = data.focus {
            let total = snap.total_seconds.max(1);
            let rem = snap.remaining_seconds.min(total);
            let elapsed = total.saturating_sub(rem);
            let progress = (elapsed as f32 / total as f32).clamp(0.0, 1.0);
            let task = first_non_empty(
                &[snap.task.as_str(), cfg.focus_task.as_str()],
                if snap.is_break {
                    "短暂休息"
                } else {
                    "深度专注"
                },
            );
            return Self {
                empty: false,
                started: snap.running || elapsed > 0,
                running: snap.running,
                is_break: snap.is_break,
                task,
                total_seconds: total,
                remaining_seconds: rem,
                preset_minutes: (total / 60).max(1),
                progress,
                mins: rem / 60,
                secs: rem % 60,
            };
        }

        // 无实时快照时回退到配置预设（focus_minutes / focus_task）。
        let cfg_task = cfg.focus_task.trim();
        if preset_minutes == 0 && cfg_task.is_empty() {
            return Self {
                empty: true,
                started: false,
                running: false,
                is_break: false,
                task: String::new(),
                total_seconds: 0,
                remaining_seconds: 0,
                preset_minutes: 25,
                progress: 0.0,
                mins: 0,
                secs: 0,
            };
        }

        let mins = preset_minutes.clamp(1, 240);
        let total = mins * 60;
        let task = if cfg_task.is_empty() {
            "准备开始专注".to_string()
        } else {
            cfg_task.to_string()
        };
        Self {
            empty: false,
            started: false,
            running: false,
            is_break: false,
            task,
            total_seconds: total,
            remaining_seconds: total,
            preset_minutes: mins,
            progress: 0.0,
            mins,
            secs: 0,
        }
    }

    fn time_mmss(&self) -> String {
        format!("{:02}:{:02}", self.mins, self.secs)
    }

    fn mins_str(&self) -> String {
        format!("{:02}", self.mins)
    }

    fn secs_str(&self) -> String {
        format!("{:02}", self.secs)
    }

    fn pct(&self) -> u32 {
        (self.progress * 100.0).round().clamp(0.0, 100.0) as u32
    }

    fn status_label(&self) -> &'static str {
        if !self.started {
            "未开始"
        } else if self.remaining_seconds == 0 {
            "已完成"
        } else if self.is_break {
            if self.running { "休息中" } else { "休息暂停" }
        } else if self.running {
            "进行中"
        } else {
            "已暂停"
        }
    }
}

fn first_non_empty(candidates: &[&str], fallback: &str) -> String {
    for &c in candidates {
        let trimmed = c.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    fallback.to_string()
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let view = FocusView::from_inputs(cfg, data);
    if view.empty {
        return draw_empty(ctx);
    }

    let accent_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else if view.is_break {
        ctx.theme.accent.ok
    } else if !view.started || !view.running {
        ctx.theme.accent.secondary
    } else {
        ctx.theme.accent.primary
    };

    if ctx.style_variant == "flip" {
        match ctx.size_class {
            WidgetSizeClass::Banner => draw_flip_banner(ctx, &view, accent_rgb),
            WidgetSizeClass::Small => draw_flip_small(ctx, &view, accent_rgb),
            _ => draw_flip_medium(ctx, &view, accent_rgb),
        }
    } else {
        match ctx.size_class {
            WidgetSizeClass::Banner => draw_ring_banner(ctx, &view, accent_rgb),
            WidgetSizeClass::Small => draw_ring_small(ctx, &view, accent_rgb),
            _ => draw_ring_medium(ctx, &view, accent_rgb),
        }
    }
}

fn draw_empty(ctx: &WidgetDrawCtx) -> Result<()> {
    let c = ctx.layout.content;
    let cy = (c.top + c.bottom) * 0.5;
    let title_r = D2D_RECT_F {
        left: c.left,
        top: cy - 22.0,
        right: c.right,
        bottom: cy - 2.0,
    };
    let sub_r = D2D_RECT_F {
        left: c.left,
        top: cy + 2.0,
        right: c.right,
        bottom: cy + 24.0,
    };
    ctx.canvas.label("未开启专注", title_r, 13.0, ctx.ink(0.92))?;
    ctx.canvas
        .label_regular("点击开始一段安静的深度工作", sub_r, 11.5, ctx.muted())?;
    ctx.push_action("focus.toggle", c);
    Ok(())
}

/// 圆形播放/暂停操作按钮（注册 `focus.toggle` 热区）。
fn draw_toggle_button(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    running: bool,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let r = (w.min(h) * 0.5).max(8.0);
    let hovered = ctx.is_hovered_rect(rect);

    let bg = if ctx.is_monochrome() {
        ctx.ink(if hovered { 0.96 } else { 0.86 })
    } else if running {
        rgba(accent_rgb, if hovered { 1.0 } else { 0.92 })
    } else {
        ctx.ink(if hovered { 0.22 } else { 0.14 })
    };
    let icon_color: D2D1_COLOR_F = if ctx.is_monochrome() {
        if ctx.light {
            rgba([248, 245, 238], 0.98)
        } else {
            rgba([24, 22, 20], 0.98)
        }
    } else if running {
        rgba([255, 255, 255], 0.98)
    } else {
        ctx.ink(0.95)
    };

    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect,
            radiusX: r,
            radiusY: r,
        },
        bg,
    )?;

    let pad = (w.min(h) * 0.28).max(5.0);
    let icon_r = D2D_RECT_F {
        left: rect.left + pad + if running { 0.0 } else { 0.8 },
        top: rect.top + pad,
        right: rect.right - pad + if running { 0.0 } else { 0.8 },
        bottom: rect.bottom - pad,
    };
    let icon = if running {
        VectorIcon::Pause
    } else {
        VectorIcon::Play
    };
    draw_vector_icon(ctx.canvas, icon, icon_r, icon_color, None, 1.8)?;
    ctx.push_action("focus.toggle", rect);
    Ok(())
}

/// 预设时长选择芯片组（15m / 25m / 45m）。
fn draw_preset_chips(
    ctx: &WidgetDrawCtx,
    area: D2D_RECT_F,
    active_mins: u32,
    accent_rgb: [u8; 3],
) -> Result<()> {
    let presets = [15_u32, 25, 45];
    let chip_w = 34.0;
    let gap = 6.0;
    let mut x = area.left;
    let h = (area.bottom - area.top).min(20.0);
    let y = area.top + ((area.bottom - area.top) - h) * 0.5;

    for m in presets {
        if x + chip_w > area.right + 1.0 {
            break;
        }
        let r = D2D_RECT_F {
            left: x,
            top: y,
            right: x + chip_w,
            bottom: y + h,
        };
        let active = active_mins == m;
        let hovered = ctx.is_hovered_rect(r);
        if active || hovered {
            draw_sub_card_alpha(ctx, r, 6.0, if hovered { 1.0 } else { 0.85 })?;
        }
        let col = if active {
            if ctx.is_monochrome() {
                ctx.ink(0.98)
            } else {
                rgba(accent_rgb, 1.0)
            }
        } else {
            ctx.muted()
        };
        ctx.canvas.label(&format!("{m}m"), r, 11.0, col)?;
        ctx.push_action(format!("focus.preset:{m}"), r);
        x += chip_w + gap;
    }
    Ok(())
}

// ============================================================================
// Ring 构型（环形进度仪表 + 剩余时间 + 任务 + 开始/暂停）
// ============================================================================

fn draw_ring_banner(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let h = c.bottom - c.top;
    let cy = (c.top + c.bottom) * 0.5;

    let radius = (h * 0.42).clamp(18.0, 26.0);
    let ring_center = D2D_POINT_2F {
        x: c.left + radius + 2.0,
        y: cy,
    };
    draw_arc_gauge(ctx, ring_center, radius, 3.6, view.progress, accent_rgb)?;

    let btn_s = 32.0;
    let btn_r = D2D_RECT_F {
        left: c.right - btn_s,
        top: cy - btn_s * 0.5,
        right: c.right,
        bottom: cy + btn_s * 0.5,
    };

    let text_l = ring_center.x + radius + 14.0;
    let text_r = btn_r.left - 12.0;
    let time_r = D2D_RECT_F {
        left: text_l,
        top: cy - 22.0,
        right: text_r,
        bottom: cy + 4.0,
    };
    let task_r = D2D_RECT_F {
        left: text_l,
        top: cy + 5.0,
        right: text_r,
        bottom: cy + 22.0,
    };
    ctx.canvas
        .label_left_bold(&view.time_mmss(), time_r, 24.0, ctx.ink(0.96))?;
    let sub = format!("{} · {}", view.status_label(), view.task);
    draw_smart_text(ctx, &sub, task_r, 11.5, false, 1, ctx.muted())?;
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)
}

fn draw_ring_small(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let top_h = 18.0;
    let bot_h = 28.0;

    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + top_h,
    };
    draw_smart_text(
        ctx,
        view.status_label(),
        D2D_RECT_F {
            right: head_r.right - 34.0,
            ..head_r
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.label_right(
        &format!("{}m", view.preset_minutes),
        head_r,
        11.5,
        ctx.muted(),
    )?;

    let btn_s = 28.0;
    let bot_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - bot_h,
        right: c.right,
        bottom: c.bottom,
    };
    let btn_r = D2D_RECT_F {
        left: bot_r.right - btn_s,
        top: bot_r.top + (bot_h - btn_s) * 0.5,
        right: bot_r.right,
        bottom: bot_r.top + (bot_h + btn_s) * 0.5,
    };
    draw_smart_text(
        ctx,
        &view.task,
        D2D_RECT_F {
            right: btn_r.left - 8.0,
            ..bot_r
        },
        11.5,
        false,
        1,
        ctx.ink(0.80),
    )?;
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)?;

    // 居中进度环
    let mid_t = head_r.bottom + 4.0;
    let mid_b = bot_r.top - 4.0;
    let mid_h = (mid_b - mid_t).max(30.0);
    let radius = (mid_h.min(c.right - c.left) * 0.44).clamp(24.0, 42.0);
    let center = D2D_POINT_2F {
        x: (c.left + c.right) * 0.5,
        y: (mid_t + mid_b) * 0.5,
    };
    draw_arc_gauge(ctx, center, radius, 4.2, view.progress, accent_rgb)?;
    let num_r = D2D_RECT_F {
        left: center.x - radius,
        top: center.y - 12.0,
        right: center.x + radius,
        bottom: center.y + 12.0,
    };
    ctx.canvas
        .label(&view.time_mmss(), num_r, 15.0, ctx.ink(0.96))
}

fn draw_ring_medium(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let h = c.bottom - c.top;
    let cy = (c.top + c.bottom) * 0.5;

    // 右侧圆环 + 开关按钮
    let right_col_w = 72.0;
    let right_l = c.right - right_col_w;
    let ring_r = 30.0_f32.min((h - 46.0) * 0.5).max(20.0);
    let ring_center = D2D_POINT_2F {
        x: right_l + right_col_w * 0.5,
        y: c.top + ring_r + 6.0,
    };
    draw_arc_gauge(ctx, ring_center, ring_r, 4.2, view.progress, accent_rgb)?;
    ctx.canvas.label(
        &format!("{}%", view.pct()),
        D2D_RECT_F {
            left: ring_center.x - ring_r,
            top: ring_center.y - 10.0,
            right: ring_center.x + ring_r,
            bottom: ring_center.y + 10.0,
        },
        12.5,
        ctx.ink(0.92),
    )?;

    let btn_s = 32.0;
    let btn_r = D2D_RECT_F {
        left: ring_center.x - btn_s * 0.5,
        top: c.bottom - btn_s - 2.0,
        right: ring_center.x + btn_s * 0.5,
        bottom: c.bottom - 2.0,
    };
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)?;

    // 左侧信息列
    let left_r = right_l - 14.0;
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: left_r,
        bottom: c.top + 20.0,
    };
    let status_w = 50.0;
    draw_smart_text(
        ctx,
        &view.task,
        D2D_RECT_F {
            right: head_r.right - status_w - 6.0,
            ..head_r
        },
        12.0,
        true,
        1,
        ctx.ink(0.84),
    )?;
    ctx.canvas
        .label_right(view.status_label(), head_r, 11.5, ctx.muted())?;

    let time_r = D2D_RECT_F {
        left: c.left,
        top: cy - 30.0,
        right: left_r,
        bottom: cy + 26.0,
    };
    ctx.canvas
        .label_left_bold(&view.time_mmss(), time_r, 46.0, ctx.ink(0.98))?;

    let preset_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 22.0,
        right: left_r,
        bottom: c.bottom,
    };
    draw_preset_chips(ctx, preset_r, view.preset_minutes, accent_rgb)
}

// ============================================================================
// Flip 构型（独立翻页数字钟面 + 线性进度条，与 Ring 明显区分）
// ============================================================================

/// 绘制单块分体式翻页数字卡片（含中央水平折痕与细微高光边）。
fn draw_flip_tile(ctx: &WidgetDrawCtx, rect: D2D_RECT_F, digits: &str, font_size: f32) -> Result<()> {
    let h = rect.bottom - rect.top;
    let r = (h * 0.2).clamp(7.0, 14.0);
    ctx.flip_panel(rect, r)?;

    // 数字主体
    ctx.canvas.with_font_family(Some("display_num"), || {
        ctx.canvas.label(digits, rect, font_size, ctx.ink(0.98))
    })?;

    // 翻页机械折痕：中央细横线 + 左右小铰链刻度
    let mid_y = (rect.top + rect.bottom) * 0.5;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: rect.left + 2.0,
            y: mid_y,
        },
        D2D_POINT_2F {
            x: rect.right - 2.0,
            y: mid_y,
        },
        1.0,
        ctx.ink(if ctx.light { 0.14 } else { 0.28 }),
    )?;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: rect.left + 2.0,
            y: mid_y + 1.0,
        },
        D2D_POINT_2F {
            x: rect.right - 2.0,
            y: mid_y + 1.0,
        },
        0.7,
        rgba([255, 255, 255], if ctx.light { 0.36 } else { 0.08 }),
    )?;
    Ok(())
}

/// 翻页卡片间的双点冒号分隔符。
fn draw_flip_colon(ctx: &WidgetDrawCtx, cx: f32, cy: f32, dot_r: f32, active: bool) -> Result<()> {
    let col = ctx.ink(if active { 0.72 } else { 0.32 });
    let gap = dot_r * 2.8;
    ctx.canvas
        .fill_circle(D2D_POINT_2F { x: cx, y: cy - gap }, dot_r, col)?;
    ctx.canvas
        .fill_circle(D2D_POINT_2F { x: cx, y: cy + gap }, dot_r, col)?;
    Ok(())
}

fn draw_flip_banner(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let h = c.bottom - c.top;
    let cy = (c.top + c.bottom) * 0.5;

    let tile_h = (h * 0.84).clamp(38.0, 52.0);
    let tile_w = (tile_h * 1.08).clamp(42.0, 58.0);
    let colon_w = 12.0;
    let mm_r = D2D_RECT_F {
        left: c.left,
        top: cy - tile_h * 0.5,
        right: c.left + tile_w,
        bottom: cy + tile_h * 0.5,
    };
    let ss_r = D2D_RECT_F {
        left: mm_r.right + colon_w,
        top: mm_r.top,
        right: mm_r.right + colon_w + tile_w,
        bottom: mm_r.bottom,
    };
    draw_flip_tile(ctx, mm_r, &view.mins_str(), 24.0)?;
    draw_flip_colon(ctx, mm_r.right + colon_w * 0.5, cy, 2.0, view.running)?;
    draw_flip_tile(ctx, ss_r, &view.secs_str(), 24.0)?;

    let btn_s = 32.0;
    let btn_r = D2D_RECT_F {
        left: c.right - btn_s,
        top: cy - btn_s * 0.5,
        right: c.right,
        bottom: cy + btn_s * 0.5,
    };

    let info_l = ss_r.right + 14.0;
    let info_r = btn_r.left - 12.0;
    draw_smart_text(
        ctx,
        &view.task,
        D2D_RECT_F {
            left: info_l,
            top: cy - 18.0,
            right: info_r,
            bottom: cy - 1.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.92),
    )?;
    ctx.canvas.label_left_regular(
        view.status_label(),
        D2D_RECT_F {
            left: info_l,
            top: cy + 1.0,
            right: info_r,
            bottom: cy + 15.0,
        },
        11.0,
        ctx.muted(),
    )?;
    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: info_l,
            top: cy + 19.0,
            right: info_r,
            bottom: cy + 23.0,
        },
        view.progress,
        accent_rgb,
    )?;
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)
}

fn draw_flip_small(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 18.0,
    };
    draw_smart_text(
        ctx,
        view.status_label(),
        D2D_RECT_F {
            right: head_r.right - 34.0,
            ..head_r
        },
        11.5,
        false,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.label_right(
        &format!("{}m", view.preset_minutes),
        head_r,
        11.5,
        ctx.muted(),
    )?;

    // 分体翻页双块居中
    let colon_w = 10.0;
    let tile_w = ((c.right - c.left - colon_w) * 0.5).max(40.0);
    let tile_h = 56.0_f32;
    let mid_y = (head_r.bottom + (c.bottom - 38.0)) * 0.5;
    let mm_r = D2D_RECT_F {
        left: c.left,
        top: mid_y - tile_h * 0.5,
        right: c.left + tile_w,
        bottom: mid_y + tile_h * 0.5,
    };
    let ss_r = D2D_RECT_F {
        left: mm_r.right + colon_w,
        top: mm_r.top,
        right: c.right,
        bottom: mm_r.bottom,
    };
    draw_flip_tile(ctx, mm_r, &view.mins_str(), 28.0)?;
    draw_flip_colon(ctx, mm_r.right + colon_w * 0.5, mid_y, 2.2, view.running)?;
    draw_flip_tile(ctx, ss_r, &view.secs_str(), 28.0)?;

    // 底部线性进度条
    let meter_y = c.bottom - 36.0;
    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: c.left,
            top: meter_y,
            right: c.right,
            bottom: meter_y + 4.0,
        },
        view.progress,
        accent_rgb,
    )?;

    let btn_s = 26.0;
    let bot_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - btn_s,
        right: c.right,
        bottom: c.bottom,
    };
    let btn_r = D2D_RECT_F {
        left: bot_r.right - btn_s,
        top: bot_r.top,
        right: bot_r.right,
        bottom: bot_r.bottom,
    };
    draw_smart_text(
        ctx,
        &view.task,
        D2D_RECT_F {
            right: btn_r.left - 8.0,
            ..bot_r
        },
        11.5,
        false,
        1,
        ctx.ink(0.82),
    )?;
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)
}

fn draw_flip_medium(ctx: &WidgetDrawCtx, view: &FocusView, accent_rgb: [u8; 3]) -> Result<()> {
    let c = ctx.layout.content;

    // 顶栏：任务名 + 状态
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 20.0,
    };
    draw_smart_text(
        ctx,
        &view.task,
        D2D_RECT_F {
            right: head_r.right - 64.0,
            ..head_r
        },
        12.5,
        true,
        1,
        ctx.ink(0.90),
    )?;
    ctx.canvas
        .label_right(view.status_label(), head_r, 11.5, ctx.muted())?;

    // 主体：大尺寸分体式翻页双块（占据主视觉）
    let btn_s = 32.0;
    let colon_w = 16.0;
    let tiles_t = head_r.bottom + 8.0;
    let tiles_b = c.bottom - 38.0;
    let tiles_w = (c.right - c.left - btn_s - 14.0 - colon_w).max(120.0);
    let tile_w = (tiles_w * 0.5).min(118.0);
    let mm_r = D2D_RECT_F {
        left: c.left,
        top: tiles_t,
        right: c.left + tile_w,
        bottom: tiles_b,
    };
    let ss_r = D2D_RECT_F {
        left: mm_r.right + colon_w,
        top: tiles_t,
        right: mm_r.right + colon_w + tile_w,
        bottom: tiles_b,
    };
    let mid_y = (tiles_t + tiles_b) * 0.5;
    draw_flip_tile(ctx, mm_r, &view.mins_str(), 44.0)?;
    draw_flip_colon(ctx, mm_r.right + colon_w * 0.5, mid_y, 3.0, view.running)?;
    draw_flip_tile(ctx, ss_r, &view.secs_str(), 44.0)?;

    let btn_r = D2D_RECT_F {
        left: c.right - btn_s,
        top: mid_y - btn_s * 0.5,
        right: c.right,
        bottom: mid_y + btn_s * 0.5,
    };
    draw_toggle_button(ctx, btn_r, view.running, accent_rgb)?;

    // 底栏：线性进度条 + 预设芯片
    let meter_y = c.bottom - 30.0;
    draw_linear_meter(
        ctx,
        D2D_RECT_F {
            left: c.left,
            top: meter_y,
            right: c.right,
            bottom: meter_y + 4.0,
        },
        view.progress,
        accent_rgb,
    )?;

    let preset_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 22.0,
        right: c.right - 56.0,
        bottom: c.bottom,
    };
    draw_preset_chips(ctx, preset_r, view.preset_minutes, accent_rgb)?;
    ctx.canvas.label_right(
        &format!("{}%", view.pct()),
        D2D_RECT_F {
            left: c.right - 52.0,
            top: c.bottom - 22.0,
            right: c.right,
            bottom: c.bottom,
        },
        11.5,
        ctx.muted(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{FocusWidgetSnapshot, layout::compute_card_layout},
    };

    #[test]
    fn focus_view_empty_and_fallback_states() {
        let cfg = DesktopWidgets {
            focus_minutes: 0,
            focus_task: String::new(),
            ..Default::default()
        };
        let empty = FocusView::from_inputs(&cfg, &Data::default());
        assert!(empty.empty);

        let preset_cfg = DesktopWidgets {
            focus_minutes: 45,
            focus_task: "撰写架构评审".into(),
            ..Default::default()
        };
        let preset = FocusView::from_inputs(&preset_cfg, &Data::default());
        assert!(!preset.empty);
        assert!(!preset.started);
        assert!(!preset.running);
        assert_eq!(preset.mins, 45);
        assert_eq!(preset.secs, 0);
        assert_eq!(preset.task, "撰写架构评审");
        assert_eq!(preset.status_label(), "未开始");
    }

    #[test]
    fn focus_view_snapshot_progress_and_paused() {
        let snap = FocusWidgetSnapshot {
            task: "重构多显示器高 DPI 缩放下毛玻璃边缘高光渲染管线".into(),
            total_seconds: 1500,
            remaining_seconds: 600,
            running: false,
            is_break: false,
        };
        let cfg = DesktopWidgets::default();
        let data = Data {
            focus: Some(&snap),
            ..Default::default()
        };
        let view = FocusView::from_inputs(&cfg, &data);
        assert!(view.started);
        assert!(!view.running);
        assert_eq!(view.status_label(), "已暂停");
        assert_eq!(view.time_mmss(), "10:00");
        assert_eq!(view.pct(), 60);
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn focus_renders_ring_and_flip_distinctly() {
        let surface = OffscreenSurface::new(360, 180).unwrap();
        let mut ring_px = vec![0u8; 360 * 180 * 4];
        let mut flip_px = vec![0u8; 360 * 180 * 4];
        let snap = FocusWidgetSnapshot {
            task: "深度设计走查".into(),
            total_seconds: 1500,
            remaining_seconds: 1020,
            running: true,
            is_break: false,
        };
        let cfg = DesktopWidgets::default();
        let data = Data {
            focus: Some(&snap),
            ..Default::default()
        };
        let theme = resolve_surface_theme(
            "liquid_glass",
            ThemePolarity::Dark,
            LocalWallpaperSample::fallback(false),
            65,
            None,
        );
        let layout = compute_card_layout(WidgetSizeClass::Medium, 352.0, 168.0);
        for (style, buf) in [("ring", &mut ring_px), ("flip", &mut flip_px)] {
            surface
                .draw_rgba(96, buf, |canvas| {
                    let ctx = WidgetDrawCtx::new(
                        canvas,
                        theme,
                        WidgetSizeClass::Medium,
                        style,
                        352.0,
                        168.0,
                        layout.outer_radius,
                        layout,
                        false,
                        0.0,
                        None,
                    );
                    draw(&ctx, &cfg, &data)?;
                    let hits = ctx.take_actions();
                    assert!(hits.iter().any(|h| h.action_id == "focus.toggle"));
                    Ok(())
                })
                .unwrap();
        }
        assert_ne!(ring_px, flip_px, "ring and flip layouts must differ");
    }
}
