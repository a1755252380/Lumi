//! 13 号组件：音量混音台（`bars` 样式；`small` / `medium`）。
//!
//! 仅读取宿主快照 `data.mixer_sessions`，不直接调用音频 COM 或启动采集。
//! 交互热区：
//! - `mixer.mute:{id}`：切换指定通道静音状态
//! - `mixer.adjust:{id}`：点击音量条调节该通道音量

use lumi_core::{
    config::DesktopWidgets,
    desktop_layout::{MIXER_WIDGET_INDEX, WidgetSizeClass, resolve_known_style_variant},
};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F},
        D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::widgets::{
    Data, MixerSessionSnapshot,
    primitives::{WidgetDrawCtx, draw_linear_meter, draw_smart_text},
    rgba,
};

/// 归一化音量比例到 `0.0..=1.0`（静音或非有限值统一归零）。
pub(crate) fn effective_volume(session: &MixerSessionSnapshot) -> f32 {
    if session.muted || !session.volume.is_finite() {
        return 0.0;
    }
    session.volume.clamp(0.0, 1.0)
}

/// 格式化百分比文本（0%..=100%）。
pub(crate) fn format_volume_pct(ratio: f32) -> String {
    let pct = (ratio.clamp(0.0, 1.0) * 100.0).round() as u32;
    format!("{pct}%")
}

/// 归一化应用显示名（空白时回退为 `"未知应用"`）。
pub(crate) fn safe_app_name(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "未知应用"
    } else {
        trimmed
    }
}

/// 计算单通道的静音切换动作 ID。
pub(crate) fn mute_action_id(session: &MixerSessionSnapshot, idx: usize) -> String {
    let key = session.id.trim();
    if key.is_empty() {
        format!("mixer.mute:{idx}")
    } else {
        format!("mixer.mute:{key}")
    }
}

/// 计算单通道的音量调节动作 ID。
pub(crate) fn adjust_action_id(session: &MixerSessionSnapshot, idx: usize) -> String {
    let key = session.id.trim();
    if key.is_empty() {
        format!("mixer.adjust:{idx}")
    } else {
        format!("mixer.adjust:{key}")
    }
}

/// 当前尺寸档位最多展示的会话条数。
pub(crate) fn max_visible_sessions(size_class: WidgetSizeClass) -> usize {
    match size_class {
        WidgetSizeClass::Small => 2,
        _ => 3,
    }
}

pub fn draw(ctx: &WidgetDrawCtx, _cfg: &DesktopWidgets, data: &Data) -> Result<()> {
    let _style = resolve_known_style_variant(MIXER_WIDGET_INDEX, ctx.style_variant);
    let sessions = data.mixer_sessions;
    if sessions.is_empty() {
        return draw_empty(ctx);
    }

    match ctx.size_class {
        WidgetSizeClass::Small => draw_small(ctx, sessions),
        _ => draw_medium(ctx, sessions),
    }
}

fn draw_empty(ctx: &WidgetDrawCtx) -> Result<()> {
    let c = ctx.layout.content;
    let mid_y = (c.top + c.bottom) * 0.5;
    let title_rect = D2D_RECT_F {
        left: c.left,
        top: mid_y - 18.0,
        right: c.right,
        bottom: mid_y,
    };
    let sub_rect = D2D_RECT_F {
        left: c.left,
        top: mid_y + 2.0,
        right: c.right,
        bottom: mid_y + 22.0,
    };
    ctx.canvas.label("无活动音频会话", title_rect, 13.0, ctx.ink(0.88))?;
    ctx.canvas
        .label_regular("播放媒体或通话后自动显示通道", sub_rect, 11.0, ctx.muted())
}

fn draw_small(ctx: &WidgetDrawCtx, sessions: &[MixerSessionSnapshot]) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;
    let all_muted = sessions.iter().all(|s| effective_volume(s) <= 0.001);
    let right_hint = if all_muted {
        "已静音".to_string()
    } else {
        format_volume_pct(effective_volume(&sessions[0]))
    };

    ctx.canvas.label_left("音量混音", h, 11.5, ctx.muted())?;
    ctx.canvas
        .label_right(&right_hint, h, 11.5, ctx.muted())?;

    let shown = &sessions[..sessions.len().min(max_visible_sessions(WidgetSizeClass::Small))];
    let avail_top = h.bottom + 8.0;
    let avail_bottom = c.bottom - 2.0;
    let row_gap = 12.0;
    let row_h = ((avail_bottom - avail_top - row_gap * (shown.len().saturating_sub(1) as f32))
        / shown.len() as f32)
        .clamp(30.0, 46.0);
    let total_h = row_h * shown.len() as f32 + row_gap * (shown.len().saturating_sub(1) as f32);
    let start_y = avail_top + ((avail_bottom - avail_top - total_h) * 0.5).max(0.0);

    for (idx, session) in shown.iter().enumerate() {
        let top = start_y + idx as f32 * (row_h + row_gap);
        let bottom = top + row_h;
        let ratio = effective_volume(session);
        let is_muted = session.muted || ratio <= 0.001;

        let name_rect = D2D_RECT_F {
            left: c.left,
            top,
            right: c.right - 40.0,
            bottom: top + 18.0,
        };
        let pct_rect = D2D_RECT_F {
            left: c.right - 40.0,
            top,
            right: c.right,
            bottom: top + 18.0,
        };
        let bar_rect = D2D_RECT_F {
            left: c.left,
            top: bottom - 10.0,
            right: c.right,
            bottom: bottom - 2.0,
        };

        let name_col = if is_muted {
            ctx.ink(0.45)
        } else {
            ctx.ink(0.90)
        };
        draw_smart_text(
            ctx,
            safe_app_name(&session.app_name),
            name_rect,
            11.5,
            !is_muted,
            1,
            name_col,
        )?;
        ctx.canvas
            .label_right(&format_volume_pct(ratio), pct_rect, 11.0, ctx.muted())?;

        let bar_rgb = if is_muted {
            ctx.theme.ink_rgb
        } else {
            ctx.theme.accent.primary
        };
        draw_linear_meter(ctx, bar_rect, ratio, bar_rgb)?;

        // 整行可点击切换静音
        let hit_rect = D2D_RECT_F {
            left: c.left,
            top,
            right: c.right,
            bottom,
        };
        if ctx.is_hovered_rect(hit_rect) {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: hit_rect.left - 3.0,
                        top: hit_rect.top - 2.0,
                        right: hit_rect.right + 3.0,
                        bottom: hit_rect.bottom + 2.0,
                    },
                    radiusX: 6.0,
                    radiusY: 6.0,
                },
                ctx.ink(if ctx.light { 0.05 } else { 0.07 }),
            )?;
        }
        ctx.push_action(mute_action_id(session, idx), hit_rect);
    }
    Ok(())
}

fn draw_medium(ctx: &WidgetDrawCtx, sessions: &[MixerSessionSnapshot]) -> Result<()> {
    let c = ctx.layout.content;
    let h = ctx.layout.header;
    let all_muted = sessions.iter().all(|s| effective_volume(s) <= 0.001);
    let hint = if all_muted {
        "静默 · 全部静音"
    } else {
        "点击通道切换静音"
    };

    ctx.canvas.label_left("音频通道混音", h, 12.0, ctx.muted())?;
    ctx.canvas.label_right(hint, h, 11.0, ctx.muted())?;

    let shown = &sessions[..sessions.len().min(max_visible_sessions(WidgetSizeClass::Medium))];
    let avail_top = h.bottom + 10.0;
    let avail_bottom = c.bottom - 2.0;
    let row_gap = 10.0;
    let row_h = ((avail_bottom - avail_top - row_gap * (shown.len().saturating_sub(1) as f32))
        / shown.len() as f32)
        .clamp(22.0, 32.0);
    let total_h = row_h * shown.len() as f32 + row_gap * (shown.len().saturating_sub(1) as f32);
    let start_y = avail_top + ((avail_bottom - avail_top - total_h) * 0.5).max(0.0);

    let name_w = 96.0_f32.min((c.right - c.left) * 0.34);
    let pct_w = 40.0;
    let col_gap = 10.0;

    for (idx, session) in shown.iter().enumerate() {
        let top = start_y + idx as f32 * (row_h + row_gap);
        let bottom = top + row_h;
        let mid_y = (top + bottom) * 0.5;
        let ratio = effective_volume(session);
        let is_muted = session.muted || ratio <= 0.001;

        let name_rect = D2D_RECT_F {
            left: c.left,
            top,
            right: c.left + name_w,
            bottom,
        };
        let bar_left = name_rect.right + col_gap;
        let bar_right = (c.right - pct_w - col_gap).max(bar_left + 12.0);
        let bar_rect = D2D_RECT_F {
            left: bar_left,
            top: mid_y - 4.0,
            right: bar_right,
            bottom: mid_y + 4.0,
        };
        let bar_hit = D2D_RECT_F {
            left: bar_left,
            top,
            right: bar_right,
            bottom,
        };
        let pct_rect = D2D_RECT_F {
            left: c.right - pct_w,
            top,
            right: c.right,
            bottom,
        };

        if ctx.is_hovered_rect(name_rect) {
            ctx.canvas.solid_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: name_rect.left - 3.0,
                        top: name_rect.top + 1.0,
                        right: name_rect.right + 3.0,
                        bottom: name_rect.bottom - 1.0,
                    },
                    radiusX: 5.0,
                    radiusY: 5.0,
                },
                ctx.ink(if ctx.light { 0.05 } else { 0.08 }),
            )?;
        }

        let name_col = if is_muted {
            ctx.ink(0.45)
        } else {
            ctx.ink(0.92)
        };
        draw_smart_text(
            ctx,
            safe_app_name(&session.app_name),
            name_rect,
            12.0,
            !is_muted,
            1,
            name_col,
        )?;
        // 静音态在通道名上绘制细删除线作为直观指示（无彩色依赖，宽度严格贴合文字）。
        if is_muted {
            let text_w = ctx
                .canvas
                .label_width(safe_app_name(&session.app_name), 12.0)
                .unwrap_or((name_rect.right - name_rect.left - 6.0).max(0.0))
                .min((name_rect.right - name_rect.left).max(0.0));
            ctx.canvas.stroke_line(
                D2D_POINT_2F {
                    x: name_rect.left,
                    y: mid_y,
                },
                D2D_POINT_2F {
                    x: name_rect.left + text_w,
                    y: mid_y,
                },
                1.0,
                rgba(ctx.theme.ink_rgb, 0.35),
            )?;
        }

        let bar_rgb = if is_muted {
            ctx.theme.ink_rgb
        } else {
            ctx.theme.accent.primary
        };
        draw_linear_meter(ctx, bar_rect, ratio, bar_rgb)?;
        ctx.canvas
            .label_right(&format_volume_pct(ratio), pct_rect, 11.5, ctx.muted())?;

        ctx.push_action(mute_action_id(session, idx), name_rect);
        ctx.push_action(adjust_action_id(session, idx), bar_hit);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        offscreen::OffscreenSurface,
        surface::{LocalWallpaperSample, ThemePolarity, resolve_surface_theme},
        widgets::{cards::mixer, layout::compute_card_layout},
    };

    #[test]
    fn volume_helpers_clamp_and_handle_mute_and_nan() {
        let s_full = MixerSessionSnapshot {
            id: "sys".into(),
            app_name: "系统主音量".into(),
            volume: 1.4,
            muted: false,
        };
        assert_eq!(effective_volume(&s_full), 1.0);
        assert_eq!(format_volume_pct(effective_volume(&s_full)), "100%");

        let s_muted = MixerSessionSnapshot {
            id: "sp".into(),
            app_name: "Spotify".into(),
            volume: 0.72,
            muted: true,
        };
        assert_eq!(effective_volume(&s_muted), 0.0);
        assert_eq!(format_volume_pct(effective_volume(&s_muted)), "0%");

        let s_nan = MixerSessionSnapshot {
            id: "".into(),
            app_name: "   ".into(),
            volume: f32::NAN,
            muted: false,
        };
        assert_eq!(effective_volume(&s_nan), 0.0);
        assert_eq!(safe_app_name(&s_nan.app_name), "未知应用");
        assert_eq!(mute_action_id(&s_nan, 2), "mixer.mute:2");
        assert_eq!(adjust_action_id(&s_full, 0), "mixer.adjust:sys");
    }

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn mixer_renders_empty_and_sessions_with_actions() {
        let cfg = DesktopWidgets::default();
        let sessions = [
            MixerSessionSnapshot {
                id: "master".into(),
                app_name: "系统主输出 · Studio Display".into(),
                volume: 1.0,
                muted: false,
            },
            MixerSessionSnapshot {
                id: "music".into(),
                app_name: "Apple Music Lossless".into(),
                volume: 0.65,
                muted: true,
            },
            MixerSessionSnapshot {
                id: "edge".into(),
                app_name: "Microsoft Edge 会议音频".into(),
                volume: 0.42,
                muted: false,
            },
        ];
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
            let data = Data {
                mixer_sessions: &sessions,
                ..Data::default()
            };
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
                    let ctx = WidgetDrawCtx::new(
                        canvas,
                        theme,
                        size_class,
                        "bars",
                        w,
                        h,
                        layout.outer_radius,
                        layout,
                        false,
                        0.0,
                        None,
                    );
                    mixer::draw(&ctx, &cfg, &data)?;
                    let hits = ctx.take_actions();
                    assert!(!hits.is_empty());
                    Ok(())
                })
                .unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0));
        }
    }
}
