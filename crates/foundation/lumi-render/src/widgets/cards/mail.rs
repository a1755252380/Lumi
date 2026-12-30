//! 17 号组件：邮件摘要（`default` 样式；`small` / `medium`）。
//!
//! 仅读取宿主快照 `data.mail`，严禁展示邮件正文；
//! 未授权时隐藏未读数与主题预览。

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{MAIL_WIDGET_INDEX, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data, MailWidgetSnapshot, VectorIcon, draw_vector_icon,
    primitives::{WidgetDrawCtx, draw_smart_text},
    rgba,
};

/// 格式化未读邮件数量（超过 99 时固定封顶显示 `"99+"`）。
pub(crate) fn format_unread_count(unread_count: u32) -> String {
    if unread_count > 99 {
        "99+".to_string()
    } else {
        unread_count.to_string()
    }
}

/// 将主题文本压缩为单行，防止携带换行符模拟正文预览。
pub(crate) fn single_line_subject(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 返回可安全展示的账户标签。
pub(crate) fn safe_account_label(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "收件箱"
    } else {
        trimmed
    }
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let _style = resolve_known_style_variant(MAIL_WIDGET_INDEX, ctx.style_variant);
    let Some(mail) = data.mail else {
        return draw_empty(ctx, "未连接邮箱", "连接账户后查看未读摘要");
    };
    if !mail.authorized {
        return draw_unauthorized(ctx, safe_account_label(&mail.account_label));
    }
    if mail.unread_count == 0 && mail.latest_subject.trim().is_empty() {
        return draw_empty(ctx, "收件箱已清空", "当前没有未读邮件");
    }

    ctx.push_action("mail.open", ctx.layout.content);
    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, mail),
        _ => draw_medium(ctx, mail),
    }
}

fn draw_empty(ctx: &WidgetDrawCtx, title: &str, subtitle: &str) -> Result<()> {
    let c = ctx.layout.content;
    let mid_y = (c.top + c.bottom) * 0.5;
    ctx.canvas.label(
        title,
        D2D_RECT_F {
            left: c.left,
            top: mid_y - 18.0,
            right: c.right,
            bottom: mid_y,
        },
        13.0,
        ctx.ink(0.88),
    )?;
    ctx.canvas.label_regular(
        subtitle,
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

fn draw_unauthorized(ctx: &WidgetDrawCtx, account_label: &str) -> Result<()> {
    let c = ctx.layout.content;
    let mid_y = (c.top + c.bottom) * 0.5;
    let icon_rect = D2D_RECT_F {
        left: (c.left + c.right) * 0.5 - 10.0,
        top: mid_y - 34.0,
        right: (c.left + c.right) * 0.5 + 10.0,
        bottom: mid_y - 14.0,
    };
    draw_vector_icon(ctx.canvas, VectorIcon::Lock, icon_rect, ctx.muted(), None, 1.6)?;
    ctx.canvas.label(
        "已开启隐私保护",
        D2D_RECT_F {
            left: c.left,
            top: mid_y - 8.0,
            right: c.right,
            bottom: mid_y + 12.0,
        },
        12.5,
        ctx.ink(0.88),
    )?;
    draw_smart_text(
        ctx,
        &format!("{account_label} · 需授权查看摘要"),
        D2D_RECT_F {
            left: c.left,
            top: mid_y + 14.0,
            right: c.right,
            bottom: mid_y + 34.0,
        },
        11.0,
        false,
        1,
        ctx.muted(),
    )
}

fn draw_small(ctx: &WidgetDrawCtx, mail: &MailWidgetSnapshot) -> Result<()> {
    let h = ctx.layout.header;
    let f = ctx.layout.footer;
    let c = ctx.layout.content;
    let account = "邮件摘要";
    let count_str = format_unread_count(mail.unread_count);
    let subject = single_line_subject(&mail.latest_subject);

    draw_smart_text(
        ctx,
        account,
        D2D_RECT_F {
            left: h.left,
            top: h.top,
            right: h.right - 36.0,
            bottom: h.bottom,
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.label_right("未读", h, 11.0, ctx.muted())?;

    let num_rect = D2D_RECT_F {
        left: c.left,
        top: h.bottom + 8.0,
        right: c.right - 44.0,
        bottom: f.top - 8.0,
    };
    let unit_x = ctx.canvas.with_font_family(Some("display_num"), || {
        let w = ctx.canvas.label_width(&count_str, 46.0)?.max(1.0);
        let scale = ((num_rect.right - num_rect.left) / w).min(1.0);
        ctx.canvas.label_left_regular(&count_str, num_rect, 46.0 * scale, ctx.ink(1.0))?;
        Ok(num_rect.left + w * scale + 4.0)
    })?;
    ctx.canvas.label_left_regular(
        "封未读",
        D2D_RECT_F {
            left: unit_x,
            top: num_rect.top + 11.0,
            right: c.right,
            bottom: num_rect.bottom + 11.0,
        },
        13.0,
        ctx.muted(),
    )?;

    let foot_text = if subject.is_empty() {
        "仅显示未读数与主题".to_string()
    } else {
        subject
    };
    draw_smart_text(ctx, &foot_text, f, 11.0, false, 1, ctx.ink(0.76))
}

fn draw_medium(ctx: &WidgetDrawCtx, mail: &MailWidgetSnapshot) -> Result<()> {
    let h = ctx.layout.header;
    let f = ctx.layout.footer;
    let c = ctx.layout.content;
    let account = safe_account_label(&mail.account_label);
    let count_str = format_unread_count(mail.unread_count);
    let subject = single_line_subject(&mail.latest_subject);
    let dot_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else {
        ctx.theme.accent.primary
    };

    draw_smart_text(
        ctx,
        &format!("邮件摘要 · {account}"),
        D2D_RECT_F {
            left: h.left,
            top: h.top,
            right: h.right - 84.0,
            bottom: h.bottom,
        },
        13.0,
        true,
        1,
        ctx.ink(0.92),
    )?;
    ctx.canvas.label_right(
        &format!("{count_str} 封未读"),
        D2D_RECT_F {
            left: h.right - 84.0,
            top: h.top,
            right: h.right,
            bottom: h.bottom,
        },
        11.5,
        rgba(dot_rgb, 0.96),
    )?;

    let mid_y = (h.bottom + f.top) * 0.5;
    let dot_center = D2D_POINT_2F {
        x: c.left + 4.0,
        y: mid_y,
    };
    ctx.canvas.fill_circle(dot_center, 3.0, rgba(dot_rgb, 0.96))?;

    let preview = if subject.is_empty() {
        "暂无最新邮件主题".to_string()
    } else {
        subject
    };
    draw_smart_text(
        ctx,
        &preview,
        D2D_RECT_F {
            left: c.left + 16.0,
            top: mid_y - 16.0,
            right: c.right,
            bottom: mid_y + 16.0,
        },
        13.0,
        false,
        1,
        ctx.ink(0.90),
    )?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{cards::mail, layout::compute_card_layout},
    };

    #[test]
    fn mail_caps_unread_at_99_plus_and_flattens_subject() {
        assert_eq!(format_unread_count(0), "0");
        assert_eq!(format_unread_count(3), "3");
        assert_eq!(format_unread_count(99), "99");
        assert_eq!(format_unread_count(100), "99+");
        assert_eq!(format_unread_count(999), "99+");
        assert_eq!(
            single_line_subject("标题\n正文不应出现\r\n第二行"),
            "标题 正文不应出现 第二行"
        );
        assert_eq!(safe_account_label("  "), "收件箱");
        assert_eq!(safe_account_label("工作邮箱"), "工作邮箱");
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn mail_renders_authorized_and_unauthorized_states() {
        let cfg = DesktopWidgets::default();
        let snap = MailWidgetSnapshot {
            account_label: "工作邮箱".into(),
            unread_count: 128,
            latest_subject: "关于 P5B 桌面组件规范终稿评审意见汇总".into(),
            authorized: true,
        };
        let unauth = MailWidgetSnapshot {
            account_label: "私人邮箱".into(),
            unread_count: 12,
            latest_subject: "机密主题不应渲染".into(),
            authorized: false,
        };
        for (size_class, [w, h]) in [
            (WidgetSizeClass::Small, [168.0, 168.0]),
            (WidgetSizeClass::Medium, [352.0, 168.0]),
        ] {
            let surface = OffscreenSurface::new(w as u32, h as u32).unwrap();
            let mut pixels = vec![0u8; (w * h * 4.0) as usize];
            let theme = resolve_surface_theme(
                "liquid_glass",
                ThemePolarity::Dark,
                LocalWallpaperSample::fallback(false),
                65,
                None,
            );
            let layout = compute_card_layout(size_class, w, h);
            for (s, expect_hit) in [(&snap, true), (&unauth, false)] {
                let data = Data {
                    mail: Some(s),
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
                            false,
                            0.0,
                            None,
                        );
                        mail::draw(&ctx, &cfg, &data)?;
                        assert_eq!(!ctx.take_actions().is_empty(), expect_hit);
                        Ok(())
                    })
                    .unwrap();
                assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
            }
        }
    }
}
