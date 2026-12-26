//! 8 号组件：陪伴微光（标志性三点机器人头像 + 人格状态胶囊 + DirectWrite 智能换行寄语 + `companion.open_chat` 直操入口）。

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
    layout::split_horizontal,
    primitives::{WidgetDrawCtx, draw_smart_text, draw_sub_card, draw_sub_card_alpha},
};

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let persona = data
        .companion
        .map(|c| c.persona.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("微光");
    let status = data
        .companion
        .map(|c| c.status.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("随时在呢");
    let message = data
        .companion
        .map(|c| c.message.as_str())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("随时都在，想聊什么都可以找我。");
    let hint = data
        .companion
        .map(|c| c.hint.as_str())
        .filter(|s| !s.trim().is_empty());

    match ctx.size_class {
        WidgetSizeClass::Banner => draw_banner(ctx, persona, status, message),
        WidgetSizeClass::Small => draw_small(ctx, persona, status, message),
        WidgetSizeClass::Wide => draw_wide(ctx, persona, status, message, hint),
        WidgetSizeClass::Medium => draw_vertical(ctx, persona, status, message, None, 3),
        WidgetSizeClass::Square => draw_vertical(ctx, persona, status, message, hint, 6),
    }
}

/// 语义强调色（单色暖纸模式下退化为高反差墨色）。
fn accent_color(ctx: &WidgetDrawCtx, alpha: f32) -> D2D1_COLOR_F {
    if ctx.is_monochrome() {
        ctx.ink(alpha)
    } else {
        ctx.accent_primary(alpha)
    }
}

/// 绘制 Lumi 标志性三点机器人头像（圆角底座 + 两眼圆点 + 强调色圆角微笑条，悬停时微亮）。
fn draw_lumi_avatar(ctx: &WidgetDrawCtx, rect: D2D_RECT_F) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    let s = w.min(h);
    let cx = (rect.left + rect.right) * 0.5;
    let cy = (rect.top + rect.bottom) * 0.5;
    let glow = ctx.hover.clamp(0.0, 1.0);

    draw_sub_card_alpha(ctx, rect, s * 0.34, 0.78 + 0.22 * glow)?;

    let eye_r = (s * 0.088).clamp(1.7, 2.8);
    let eye_dx = s * 0.18;
    let eye_y = cy - s * 0.08;
    let eye_color = ctx.ink(0.90 + 0.10 * glow);

    ctx.canvas.fill_circle(
        D2D_POINT_2F {
            x: cx - eye_dx,
            y: eye_y,
        },
        eye_r,
        eye_color,
    )?;
    ctx.canvas.fill_circle(
        D2D_POINT_2F {
            x: cx + eye_dx,
            y: eye_y,
        },
        eye_r,
        eye_color,
    )?;

    let smile_w = s * 0.30;
    let smile_h = (s * 0.095).clamp(2.0, 3.0);
    let smile_y = cy + s * 0.14;
    ctx.canvas.solid_round_rect(
        D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: cx - smile_w * 0.5,
                top: smile_y - smile_h * 0.5,
                right: cx + smile_w * 0.5,
                bottom: smile_y + smile_h * 0.5,
            },
            radiusX: smile_h * 0.5,
            radiusY: smile_h * 0.5,
        },
        accent_color(ctx, 0.88 + 0.12 * glow),
    )?;
    Ok(())
}

/// 状态小胶囊（使用 `draw_sub_card`）。
fn draw_status_pill(ctx: &WidgetDrawCtx, rect: D2D_RECT_F, status: &str) -> Result<()> {
    let h = rect.bottom - rect.top;
    draw_sub_card(ctx, rect, h * 0.5)?;
    ctx.canvas
        .label_regular(status, rect, 10.0, accent_color(ctx, 0.96))
}

/// 可点击的“继续对话”矢量入口按钮，带悬停反馈并注册 `companion.open_chat`。
fn draw_chat_cta(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    label: &str,
    compact: bool,
) -> Result<()> {
    let hovered = ctx.is_hovered_rect(rect);
    let radius = ctx.concentric_radius_for(rect).min(11.0);
    draw_sub_card_alpha(ctx, rect, radius, if hovered { 1.0 } else { 0.78 })?;

    let h = rect.bottom - rect.top;
    let icon_s = if compact { 12.5 } else { 14.0 };
    let icon_l = rect.left + if compact { 8.0 } else { 11.0 };
    let icon_t = rect.top + (h - icon_s) * 0.5;

    draw_vector_icon(
        ctx.canvas,
        VectorIcon::Chat,
        D2D_RECT_F {
            left: icon_l,
            top: icon_t,
            right: icon_l + icon_s,
            bottom: icon_t + icon_s,
        },
        accent_color(ctx, if hovered { 1.0 } else { 0.90 }),
        None,
        1.5,
    )?;

    draw_smart_text(
        ctx,
        label,
        D2D_RECT_F {
            left: icon_l + icon_s + if compact { 5.0 } else { 7.0 },
            top: rect.top,
            right: rect.right - 8.0,
            bottom: rect.bottom,
        },
        if compact { 11.0 } else { 11.5 },
        true,
        1,
        ctx.ink(if hovered { 0.98 } else { 0.92 }),
    )?;

    ctx.push_action("companion.open_chat", rect);
    Ok(())
}

/// `Banner (312×104)`：左侧头像+人格+状态+寄语，右侧紧凑“对话”入口按钮。
fn draw_banner(
    ctx: &WidgetDrawCtx,
    persona: &str,
    status: &str,
    message: &str,
) -> Result<()> {
    let c = ctx.layout.content;
    let cta_w = 72.0;
    let left_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: (c.right - cta_w - 10.0).max(c.left + 120.0),
        bottom: c.bottom,
    };

    let avatar_s = 22.0;
    draw_lumi_avatar(
        ctx,
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top,
            right: left_r.left + avatar_s,
            bottom: left_r.top + avatar_s,
        },
    )?;

    let pill_w = 54.0;
    let pill_r = D2D_RECT_F {
        left: (left_r.right - pill_w).max(left_r.left + avatar_s + 42.0),
        top: left_r.top + 2.0,
        right: left_r.right,
        bottom: left_r.top + 20.0,
    };
    draw_status_pill(ctx, pill_r, status)?;

    draw_smart_text(
        ctx,
        persona,
        D2D_RECT_F {
            left: left_r.left + avatar_s + 7.0,
            top: left_r.top + 1.0,
            right: pill_r.left - 6.0,
            bottom: left_r.top + 21.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.96),
    )?;

    draw_smart_text(
        ctx,
        message,
        D2D_RECT_F {
            left: left_r.left,
            top: left_r.top + avatar_s + 5.0,
            right: left_r.right,
            bottom: left_r.bottom,
        },
        11.5,
        false,
        2,
        ctx.ink(0.88),
    )?;

    let cta_h = 30.0;
    let cta_r = D2D_RECT_F {
        left: left_r.right + 10.0,
        top: (c.top + c.bottom - cta_h) * 0.5,
        right: c.right,
        bottom: (c.top + c.bottom + cta_h) * 0.5,
    };
    draw_chat_cta(ctx, cta_r, "对话", true)
}

/// `Small (168×168)`：紧凑三段式（头像+人格+状态 / 2-3 行寄语 / 底部继续对话按钮）。
fn draw_small(
    ctx: &WidgetDrawCtx,
    persona: &str,
    status: &str,
    message: &str,
) -> Result<()> {
    let c = ctx.layout.content;
    let avatar_s = 24.0;
    draw_lumi_avatar(
        ctx,
        D2D_RECT_F {
            left: c.left,
            top: c.top,
            right: c.left + avatar_s,
            bottom: c.top + avatar_s,
        },
    )?;

    let pill_w = 50.0;
    let pill_r = D2D_RECT_F {
        left: c.right - pill_w,
        top: c.top + 3.0,
        right: c.right,
        bottom: c.top + 21.0,
    };
    draw_status_pill(ctx, pill_r, status)?;

    draw_smart_text(
        ctx,
        persona,
        D2D_RECT_F {
            left: c.left + avatar_s + 6.0,
            top: c.top + 2.0,
            right: pill_r.left - 4.0,
            bottom: c.top + 22.0,
        },
        12.5,
        true,
        1,
        ctx.ink(0.96),
    )?;

    let cta_h = 26.0;
    let msg_r = D2D_RECT_F {
        left: c.left,
        top: c.top + avatar_s + 8.0,
        right: c.right,
        bottom: c.bottom - cta_h - 8.0,
    };
    draw_smart_text(ctx, message, msg_r, 11.5, false, 3, ctx.ink(0.90))?;

    let cta_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - cta_h,
        right: c.right,
        bottom: c.bottom,
    };
    draw_chat_cta(ctx, cta_r, "继续对话", true)
}

/// `Medium (352×168)` / `Square (352×352)`：纵向主卡片排版。
fn draw_vertical(
    ctx: &WidgetDrawCtx,
    persona: &str,
    status: &str,
    message: &str,
    hint: Option<&str>,
    max_lines: usize,
) -> Result<()> {
    let c = ctx.layout.content;
    let is_square = ctx.size_class == WidgetSizeClass::Square;
    let avatar_s = if is_square { 30.0 } else { 26.0 };

    draw_lumi_avatar(
        ctx,
        D2D_RECT_F {
            left: c.left,
            top: c.top,
            right: c.left + avatar_s,
            bottom: c.top + avatar_s,
        },
    )?;

    let pill_w = 64.0;
    let pill_r = D2D_RECT_F {
        left: c.right - pill_w,
        top: c.top + (avatar_s - 20.0) * 0.5,
        right: c.right,
        bottom: c.top + (avatar_s + 20.0) * 0.5,
    };
    draw_status_pill(ctx, pill_r, status)?;

    draw_smart_text(
        ctx,
        persona,
        D2D_RECT_F {
            left: c.left + avatar_s + 9.0,
            top: c.top + (avatar_s - 20.0) * 0.5,
            right: pill_r.left - 8.0,
            bottom: c.top + (avatar_s + 20.0) * 0.5,
        },
        if is_square { 14.5 } else { 13.5 },
        true,
        1,
        ctx.ink(0.98),
    )?;

    let cta_h = if is_square { 32.0 } else { 28.0 };
    let msg_outer = D2D_RECT_F {
        left: c.left,
        top: c.top + avatar_s + 10.0,
        right: c.right,
        bottom: c.bottom - cta_h - 10.0,
    };

    if is_square {
        draw_sub_card_alpha(
            ctx,
            msg_outer,
            ctx.concentric_radius_for(msg_outer).min(14.0),
            0.55,
        )?;
        let hint_h = if hint.is_some() { 20.0 } else { 0.0 };
        draw_smart_text(
            ctx,
            message,
            D2D_RECT_F {
                left: msg_outer.left + 12.0,
                top: msg_outer.top + 12.0,
                right: msg_outer.right - 12.0,
                bottom: msg_outer.bottom - 10.0 - hint_h,
            },
            13.0,
            false,
            max_lines,
            ctx.ink(0.92),
        )?;
        if let Some(h_text) = hint {
            draw_smart_text(
                ctx,
                h_text,
                D2D_RECT_F {
                    left: msg_outer.left + 12.0,
                    top: msg_outer.bottom - 26.0,
                    right: msg_outer.right - 12.0,
                    bottom: msg_outer.bottom - 8.0,
                },
                10.5,
                false,
                1,
                ctx.muted(),
            )?;
        }
    } else {
        draw_smart_text(ctx, message, msg_outer, 12.0, false, max_lines, ctx.ink(0.90))?;
    }

    let cta_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - cta_h,
        right: c.right,
        bottom: c.bottom,
    };
    draw_chat_cta(ctx, cta_r, "继续对话", false)
}

/// `Wide (520×216)`：左侧身份区与“继续对话”按钮，右侧独立寄语卡片。
fn draw_wide(
    ctx: &WidgetDrawCtx,
    persona: &str,
    status: &str,
    message: &str,
    hint: Option<&str>,
) -> Result<()> {
    let c = ctx.layout.content;
    let cols = split_horizontal(c, &[0.36, 0.64], 14.0);
    let left_col = cols[0];
    let right_col = cols[1];

    let avatar_s = 34.0;
    draw_lumi_avatar(
        ctx,
        D2D_RECT_F {
            left: left_col.left,
            top: left_col.top,
            right: left_col.left + avatar_s,
            bottom: left_col.top + avatar_s,
        },
    )?;

    draw_smart_text(
        ctx,
        persona,
        D2D_RECT_F {
            left: left_col.left + avatar_s + 10.0,
            top: left_col.top + 6.0,
            right: left_col.right,
            bottom: left_col.top + 28.0,
        },
        14.5,
        true,
        1,
        ctx.ink(0.98),
    )?;

    let pill_r = D2D_RECT_F {
        left: left_col.left,
        top: left_col.top + avatar_s + 10.0,
        right: (left_col.left + 72.0).min(left_col.right),
        bottom: left_col.top + avatar_s + 30.0,
    };
    draw_status_pill(ctx, pill_r, status)?;

    let cta_h = 32.0;
    let cta_r = D2D_RECT_F {
        left: left_col.left,
        top: left_col.bottom - cta_h,
        right: left_col.right,
        bottom: left_col.bottom,
    };
    draw_chat_cta(ctx, cta_r, "继续对话", false)?;

    // 右侧寄语卡片
    draw_sub_card_alpha(
        ctx,
        right_col,
        ctx.concentric_radius_for(right_col).min(14.0),
        0.58,
    )?;
    let hint_h = if hint.is_some() { 20.0 } else { 0.0 };
    draw_smart_text(
        ctx,
        message,
        D2D_RECT_F {
            left: right_col.left + 14.0,
            top: right_col.top + 12.0,
            right: right_col.right - 14.0,
            bottom: right_col.bottom - 10.0 - hint_h,
        },
        12.5,
        false,
        5,
        ctx.ink(0.92),
    )?;
    if let Some(h_text) = hint {
        draw_smart_text(
            ctx,
            h_text,
            D2D_RECT_F {
                left: right_col.left + 14.0,
                top: right_col.bottom - 26.0,
                right: right_col.right - 14.0,
                bottom: right_col.bottom - 8.0,
            },
            10.5,
            false,
            1,
            ctx.muted(),
        )?;
    }
    Ok(())
}
