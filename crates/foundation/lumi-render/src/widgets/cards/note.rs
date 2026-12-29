//! 11 号组件：桌面便签（`paper` 暖纸横线 / `minimal` 无框排版；支持 `small` / `medium` / `square`）。

use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
use windows::{
    Win32::Graphics::Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F},
    core::Result,
};

use crate::widgets::{
    Data,
    primitives::{WidgetDrawCtx, draw_smart_text},
    rgba,
};

/// 拆分后的便签展示内容（实例级文本已由 `cfg.projected()` 隔离）。
#[derive(Clone, Debug, PartialEq, Eq)]
struct NoteContent<'a> {
    title: &'a str,
    body: String,
    char_count: usize,
    empty: bool,
}

impl<'a> NoteContent<'a> {
    fn from_text(raw: &'a str) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Self {
                title: "空白便签",
                body: String::new(),
                char_count: 0,
                empty: true,
            };
        }
        let char_count = trimmed.chars().count();
        let mut lines = trimmed.lines();
        let first = lines.next().unwrap_or("").trim();
        let rest: Vec<&str> = lines.map(str::trim).filter(|l| !l.is_empty()).collect();
        if rest.is_empty() {
            Self {
                title: "便签",
                body: first.to_string(),
                char_count,
                empty: false,
            }
        } else {
            Self {
                title: first,
                body: rest.join("\n"),
                char_count,
                empty: false,
            }
        }
    }
}

pub fn draw(ctx: &WidgetDrawCtx, cfg: &DesktopWidgets, _data: &Data) -> Result<()> {
    let note = NoteContent::from_text(&cfg.note_text);
    let c = ctx.layout.content;

    if note.empty {
        return draw_empty(ctx, c);
    }

    let is_paper = ctx.style_variant != "minimal";
    let res = match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, c, &note, is_paper),
        WidgetSizeClass::Square => draw_square(ctx, c, &note, is_paper),
        _ => draw_medium(ctx, c, &note, is_paper),
    };
    ctx.push_action("note.edit", c);
    res
}

fn draw_empty(ctx: &WidgetDrawCtx, c: D2D_RECT_F) -> Result<()> {
    let cy = (c.top + c.bottom) * 0.5;
    ctx.canvas.label(
        "空白便签",
        D2D_RECT_F {
            left: c.left,
            top: cy - 20.0,
            right: c.right,
            bottom: cy - 1.0,
        },
        13.0,
        ctx.ink(0.90),
    )?;
    ctx.canvas.label_regular(
        "点击记录此刻的灵感与备忘",
        D2D_RECT_F {
            left: c.left,
            top: cy + 3.0,
            right: c.right,
            bottom: cy + 22.0,
        },
        11.5,
        ctx.muted(),
    )?;
    ctx.push_action("note.edit", c);
    Ok(())
}

/// `paper` 构型专属：柔和左侧书签条与淡雅水平信纸横线。
fn draw_paper_ornaments(ctx: &WidgetDrawCtx, area: D2D_RECT_F, line_step: f32) -> Result<()> {
    let bar_color = if ctx.is_monochrome() {
        ctx.ink(0.68)
    } else {
        rgba(ctx.theme.accent.warn, 0.78)
    };
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: area.left,
            y: area.top + 2.0,
        },
        D2D_POINT_2F {
            x: area.left,
            y: area.bottom - 2.0,
        },
        2.4,
        bar_color,
    )?;

    let rule_color = ctx.ink(if ctx.light { 0.08 } else { 0.10 });
    let mut y = area.top + line_step;
    while y < area.bottom - 4.0 {
        ctx.canvas.stroke_line(
            D2D_POINT_2F {
                x: area.left + 8.0,
                y,
            },
            D2D_POINT_2F {
                x: area.right,
                y,
            },
            0.7,
            rule_color,
        )?;
        y += line_step;
    }
    Ok(())
}

fn draw_small(
    ctx: &WidgetDrawCtx,
    c: D2D_RECT_F,
    note: &NoteContent<'_>,
    is_paper: bool,
) -> Result<()> {
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 18.0,
    };
    draw_smart_text(
        ctx,
        "便签",
        D2D_RECT_F {
            right: head_r.right - 46.0,
            ..head_r
        },
        11.5,
        true,
        1,
        ctx.muted(),
    )?;
    ctx.canvas.label_right(
        &format!("{} 字", note.char_count),
        head_r,
        11.0,
        ctx.muted(),
    )?;

    let foot_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 18.0,
        right: c.right,
        bottom: c.bottom,
    };
    draw_smart_text(ctx, note.title, foot_r, 11.0, false, 1, ctx.muted())?;

    let body_area = D2D_RECT_F {
        left: c.left,
        top: head_r.bottom + 8.0,
        right: c.right,
        bottom: foot_r.top - 8.0,
    };
    let text_l = if is_paper {
        draw_paper_ornaments(ctx, body_area, 20.0)?;
        body_area.left + 10.0
    } else {
        body_area.left
    };
    draw_smart_text(
        ctx,
        &note.body,
        D2D_RECT_F {
            left: text_l,
            ..body_area
        },
        12.5,
        false,
        4,
        ctx.ink(0.92),
    )
}

fn draw_medium(
    ctx: &WidgetDrawCtx,
    c: D2D_RECT_F,
    note: &NoteContent<'_>,
    is_paper: bool,
) -> Result<()> {
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 22.0,
    };
    draw_smart_text(
        ctx,
        note.title,
        D2D_RECT_F {
            right: head_r.right - 64.0,
            ..head_r
        },
        14.0,
        true,
        1,
        ctx.ink(0.96),
    )?;
    ctx.canvas.label_right(
        &format!("{} 字", note.char_count),
        head_r,
        11.5,
        ctx.muted(),
    )?;

    let body_area = D2D_RECT_F {
        left: c.left,
        top: head_r.bottom + 10.0,
        right: c.right,
        bottom: c.bottom - 2.0,
    };
    let text_l = if is_paper {
        draw_paper_ornaments(ctx, body_area, 22.0)?;
        body_area.left + 12.0
    } else {
        body_area.left
    };
    draw_smart_text(
        ctx,
        &note.body,
        D2D_RECT_F {
            left: text_l,
            ..body_area
        },
        13.0,
        false,
        4,
        ctx.ink(0.88),
    )
}

fn draw_square(
    ctx: &WidgetDrawCtx,
    c: D2D_RECT_F,
    note: &NoteContent<'_>,
    is_paper: bool,
) -> Result<()> {
    let head_r = D2D_RECT_F {
        left: c.left,
        top: c.top,
        right: c.right,
        bottom: c.top + 28.0,
    };
    draw_smart_text(
        ctx,
        note.title,
        D2D_RECT_F {
            right: head_r.right - 72.0,
            ..head_r
        },
        16.0,
        true,
        1,
        ctx.ink(0.96),
    )?;
    ctx.canvas.label_right(
        if is_paper { "暖纸便签" } else { "极简" },
        head_r,
        11.5,
        ctx.muted(),
    )?;

    let div_y = head_r.bottom + 8.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: div_y,
        },
        0.8,
        ctx.hairline(),
    )?;

    let foot_r = D2D_RECT_F {
        left: c.left,
        top: c.bottom - 22.0,
        right: c.right,
        bottom: c.bottom,
    };
    let bot_div_y = foot_r.top - 6.0;
    ctx.canvas.stroke_line(
        D2D_POINT_2F {
            x: c.left,
            y: bot_div_y,
        },
        D2D_POINT_2F {
            x: c.right,
            y: bot_div_y,
        },
        0.8,
        ctx.hairline(),
    )?;
    ctx.canvas
        .label_left_regular("本地自动保存", foot_r, 11.5, ctx.muted())?;
    ctx.canvas.label_right(
        &format!("{} 字", note.char_count),
        foot_r,
        11.5,
        ctx.muted(),
    )?;

    let body_area = D2D_RECT_F {
        left: c.left,
        top: div_y + 12.0,
        right: c.right,
        bottom: bot_div_y - 10.0,
    };
    let text_l = if is_paper {
        draw_paper_ornaments(ctx, body_area, 24.0)?;
        body_area.left + 12.0
    } else {
        body_area.left
    };
    draw_smart_text(
        ctx,
        &note.body,
        D2D_RECT_F {
            left: text_l,
            ..body_area
        },
        13.5,
        false,
        10,
        ctx.ink(0.90),
    )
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
    fn note_content_parses_empty_single_and_multi_paragraph() {
        let empty = NoteContent::from_text("   \n ");
        assert!(empty.empty);
        assert_eq!(empty.char_count, 0);

        let single = NoteContent::from_text("今天完成 P5B 本地组件绘制");
        assert!(!single.empty);
        assert_eq!(single.title, "便签");
        assert_eq!(single.body, "今天完成 P5B 本地组件绘制");

        let multi = NoteContent::from_text("设计灵感备忘\n\n第一段内容\n第二段内容");
        assert!(!multi.empty);
        assert_eq!(multi.title, "设计灵感备忘");
        assert_eq!(multi.body, "第一段内容\n第二段内容");
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn note_renders_paper_and_minimal_distinctly() {
        let surface = OffscreenSurface::new(360, 180).unwrap();
        let mut paper_px = vec![0u8; 360 * 180 * 4];
        let mut min_px = vec![0u8; 360 * 180 * 4];
        let cfg = DesktopWidgets {
            note_text: "P4 材质走查\n无边界模式下依靠柔和光影与字重建立层次。".into(),
            ..Default::default()
        };
        let theme = resolve_surface_theme(
            "paper",
            ThemePolarity::Light,
            LocalWallpaperSample::fallback(true),
            65,
            None,
        );
        let layout = compute_card_layout(WidgetSizeClass::Medium, 352.0, 168.0);
        for (style, buf) in [("paper", &mut paper_px), ("minimal", &mut min_px)] {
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
                        true,
                        0.0,
                        None,
                    );
                    draw(&ctx, &cfg, &Data::default())?;
                    assert!(ctx.take_actions().iter().any(|h| h.action_id == "note.edit"));
                    Ok(())
                })
                .unwrap();
        }
        assert_ne!(paper_px, min_px);
    }
}
