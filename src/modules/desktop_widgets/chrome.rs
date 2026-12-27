//! 日常桌面小组件悬浮控件（图 1 风格）：右上角设置/锁定胶囊与右下角圆弧缩放手柄。
//! 纯 Direct2D 抗锯齿矢量绘制，不依赖外部图标资源或 WebView。

use lumi_core::desktop_layout::Area;
use lumi_render::{canvas::Canvas, widgets::rgba};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F},
            D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

fn rrect(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

pub const PILL_W: f32 = 104.0;
pub const PILL_H: f32 = 32.0;
pub const HANDLE_SIZE: f32 = 22.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChromeHit {
    Settings(usize),
    Lock(usize),
    Close(usize),
    Resize(usize),
    Card(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct ChromeLayout {
    pub pill: Area,
    pub settings_center: [f32; 2],
    pub lock_center: [f32; 2],
    pub close_center: [f32; 2],
    pub button_radius: f32,
    pub resize_handle: Area,
}

impl ChromeLayout {
    /// 计算组件卡片对应的悬浮胶囊与右下角缩放手柄位置（DIP）。
    pub fn for_card(card: Area, screen: [f32; 2]) -> Self {
        let pill_x = (card.x + card.w - PILL_W + 10.0)
            .clamp(4.0, (screen[0] - PILL_W - 4.0).max(4.0));
        let pill_y = (card.y - 12.0).clamp(4.0, (screen[1] - PILL_H - 4.0).max(4.0));
        let pill = Area {
            x: pill_x,
            y: pill_y,
            w: PILL_W,
            h: PILL_H,
        };
        let handle_x = (card.x + card.w - HANDLE_SIZE + 8.0)
            .clamp(4.0, (screen[0] - HANDLE_SIZE - 4.0).max(4.0));
        let handle_y = (card.y + card.h - HANDLE_SIZE + 8.0)
            .clamp(4.0, (screen[1] - HANDLE_SIZE - 4.0).max(4.0));
        let resize_handle = Area {
            x: handle_x,
            y: handle_y,
            w: HANDLE_SIZE,
            h: HANDLE_SIZE,
        };
        Self {
            pill,
            settings_center: [pill.x + 20.0, pill.y + PILL_H * 0.5],
            lock_center: [pill.x + 52.0, pill.y + PILL_H * 0.5],
            close_center: [pill.x + 84.0, pill.y + PILL_H * 0.5],
            button_radius: 13.0,
            resize_handle,
        }
    }

    // 仅保留顶部拖动带，让桌面图标能够接收卡片正文下方的点击。
    fn drag_strip(card: Area) -> Area {
        Area { h: card.h.min(PILL_H), ..card }
    }

    pub fn hit_test(
        &self,
        index: usize,
        card: Area,
        locked: bool,
        pill_visible: bool,
        x: f32,
        y: f32,
    ) -> Option<ChromeHit> {
        if pill_visible && point_in_area(self.pill, x, y) {
            let ds = dist_sq(x, y, self.settings_center[0], self.settings_center[1]);
            let dl = dist_sq(x, y, self.lock_center[0], self.lock_center[1]);
            let dc = dist_sq(x, y, self.close_center[0], self.close_center[1]);
            // 按最近按钮归属，避免胶囊内缝隙误点穿透
            return Some(if ds <= dl && ds <= dc {
                ChromeHit::Settings(index)
            } else if dl <= dc {
                ChromeHit::Lock(index)
            } else {
                ChromeHit::Close(index)
            });
        }
        if !locked && point_in_area(self.resize_handle, x, y) {
            return Some(ChromeHit::Resize(index));
        }
        if !locked && point_in_area(Self::drag_strip(card), x, y) {
            return Some(ChromeHit::Card(index));
        }
        None
    }

    /// 转换为屏幕物理像素命中区：
    /// - 未锁定：顶部拖动带 + （胶囊已显示时）胶囊 + 右下角缩放手柄；
    /// - 已锁定：仅在胶囊已显示时保留右上角胶囊热区，卡片本体完全穿透防误触。
    pub fn push_hit_rects(
        &self,
        card: Area,
        locked: bool,
        pill_visible: bool,
        work: RECT,
        dpi: u32,
        out: &mut Vec<RECT>,
    ) {
        let scale = dpi.max(96) as f32 / 96.0;
        let to_rect = |a: Area, pad: f32| RECT {
            left: work.left + ((a.x - pad) * scale).floor() as i32,
            top: work.top + ((a.y - pad) * scale).floor() as i32,
            right: work.left + ((a.x + a.w + pad) * scale).ceil() as i32,
            bottom: work.top + ((a.y + a.h + pad) * scale).ceil() as i32,
        };
        if pill_visible {
            out.push(to_rect(self.pill, 0.0));
        }
        if !locked {
            out.push(to_rect(Self::drag_strip(card), 0.0));
            out.push(to_rect(self.resize_handle, 0.0));
        }
    }
}

pub fn point_in_area(a: Area, x: f32, y: f32) -> bool {
    a.w > 0.0 && a.h > 0.0 && x >= a.x && y >= a.y && x <= a.x + a.w && y <= a.y + a.h
}

fn dist_sq(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let dx = ax - bx;
    let dy = ay - by;
    dx * dx + dy * dy
}

/// 绘制组件右上角“设置齿轮 + 锁定/解锁”悬浮胶囊与右下角圆弧缩放手柄。
#[allow(clippy::too_many_arguments)]
pub fn draw_chrome(
    canvas: &Canvas,
    layout: &ChromeLayout,
    card: Area,
    locked: bool,
    light: bool,
    alpha: f32,
    hovered_hit: Option<ChromeHit>,
    index: usize,
    dragging: bool,
) -> Result<()> {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.01 {
        return Ok(());
    }

    let clip = D2D_RECT_F {
        left: card.x.min(layout.pill.x) - 20.0,
        top: card.y.min(layout.pill.y) - 20.0,
        right: (card.x + card.w)
            .max(layout.pill.x + layout.pill.w)
            .max(layout.resize_handle.x + layout.resize_handle.w)
            + 20.0,
        bottom: (card.y + card.h)
            .max(layout.pill.y + layout.pill.h)
            .max(layout.resize_handle.y + layout.resize_handle.h)
            + 20.0,
    };

    canvas.with_opacity(clip, alpha, || {
        // 拖拽或悬停时的极淡定位描边
        if dragging || !locked {
            let border = if dragging {
                rgba([124, 92, 255], 0.55)
            } else if light {
                rgba([124, 92, 255], 0.24)
            } else {
                rgba([196, 181, 253], 0.28)
            };
            canvas.stroke_round_rect(
                rrect(
                    D2D_RECT_F {
                        left: card.x,
                        top: card.y,
                        right: card.x + card.w,
                        bottom: card.y + card.h,
                    },
                    20.0,
                ),
                border,
                if dragging { 1.5 } else { 1.0 },
            )?;
        }

        // 右上角胶囊阴影与本体
        let pill_rect = D2D_RECT_F {
            left: layout.pill.x,
            top: layout.pill.y,
            right: layout.pill.x + layout.pill.w,
            bottom: layout.pill.y + layout.pill.h,
        };
        let shadow_rect = D2D_RECT_F {
            left: pill_rect.left,
            top: pill_rect.top + 3.0,
            right: pill_rect.right,
            bottom: pill_rect.bottom + 3.0,
        };
        canvas.solid_round_rect(
            rrect(shadow_rect, PILL_H * 0.5),
            rgba([15, 23, 42], if light { 0.14 } else { 0.36 }),
        )?;
        let pill_bg = if light {
            rgba([255, 255, 255], 0.94)
        } else {
            rgba([30, 34, 46], 0.94)
        };
        let pill_border = if light {
            rgba([15, 23, 42], 0.08)
        } else {
            rgba([255, 255, 255], 0.14)
        };
        canvas.solid_round_rect(rrect(pill_rect, PILL_H * 0.5), pill_bg)?;
        canvas.stroke_round_rect(rrect(pill_rect, PILL_H * 0.5), pill_border, 1.0)?;

        // 按钮悬停高亮底圆
        let hover_bg = if light {
            rgba([15, 23, 42], 0.07)
        } else {
            rgba([255, 255, 255], 0.12)
        };
        if hovered_hit == Some(ChromeHit::Settings(index)) {
            canvas.fill_circle(
                D2D_POINT_2F {
                    x: layout.settings_center[0],
                    y: layout.settings_center[1],
                },
                layout.button_radius,
                hover_bg,
            )?;
        }
        if hovered_hit == Some(ChromeHit::Lock(index)) {
            canvas.fill_circle(
                D2D_POINT_2F {
                    x: layout.lock_center[0],
                    y: layout.lock_center[1],
                },
                layout.button_radius,
                hover_bg,
            )?;
        }
        if hovered_hit == Some(ChromeHit::Close(index)) {
            let close_hover_bg = if light {
                rgba([239, 68, 68], 0.16)
            } else {
                rgba([239, 68, 68], 0.24)
            };
            canvas.fill_circle(
                D2D_POINT_2F {
                    x: layout.close_center[0],
                    y: layout.close_center[1],
                },
                layout.button_radius,
                close_hover_bg,
            )?;
        }

        // 左侧：设置齿轮图标（柔和薰衣草紫/灰紫，贴合图 1）
        let gear_color = if hovered_hit == Some(ChromeHit::Settings(index)) {
            if light {
                rgba([109, 74, 240], 0.95)
            } else {
                rgba([196, 181, 253], 0.98)
            }
        } else if light {
            rgba([139, 130, 173], 0.92)
        } else {
            rgba([203, 213, 225], 0.90)
        };
        draw_gear_icon(
            canvas,
            layout.settings_center[0],
            layout.settings_center[1],
            gear_color,
        )?;

        // 中间：锁定 / 解锁图标（未锁为图 1 暖橙色开锁，已锁为紫蓝闭锁）
        draw_lock_icon(
            canvas,
            layout.lock_center[0],
            layout.lock_center[1],
            locked,
            light,
            hovered_hit == Some(ChromeHit::Lock(index)),
        )?;

        // 右侧：快速关闭图标（悬停呈红色警示提示）
        let close_color = if hovered_hit == Some(ChromeHit::Close(index)) {
            if light {
                rgba([220, 38, 38], 0.98)
            } else {
                rgba([248, 113, 113], 0.98)
            }
        } else if light {
            rgba([139, 130, 173], 0.92)
        } else {
            rgba([203, 213, 225], 0.90)
        };
        draw_close_icon(
            canvas,
            layout.close_center[0],
            layout.close_center[1],
            close_color,
        )?;

        // 右下角缩放圆弧角标（仅未锁定时绘制）
        if !locked {
            let active_resize = hovered_hit == Some(ChromeHit::Resize(index));
            let arc_color = if active_resize {
                rgba([124, 92, 255], 0.95)
            } else if light {
                rgba([71, 85, 105], 0.72)
            } else {
                rgba([226, 232, 240], 0.72)
            };
            draw_resize_corner_arc(canvas, layout.resize_handle, arc_color, active_resize)?;
        }
        Ok(())
    })
}

fn draw_gear_icon(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    // 外环与中心孔
    canvas.stroke_circle(D2D_POINT_2F { x: cx, y: cy }, 4.2, 2.0, color)?;
    canvas.fill_circle(D2D_POINT_2F { x: cx, y: cy }, 1.6, color)?;
    // 8 个均匀齿轮齿
    for step in 0..8 {
        let angle = step as f32 * std::f32::consts::FRAC_PI_4;
        let (s, c) = angle.sin_cos();
        canvas.stroke_line(
            D2D_POINT_2F {
                x: cx + c * 4.9,
                y: cy + s * 4.9,
            },
            D2D_POINT_2F {
                x: cx + c * 6.8,
                y: cy + s * 6.8,
            },
            1.9,
            color,
        )?;
    }
    Ok(())
}

fn draw_lock_icon(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    locked: bool,
    light: bool,
    hovered: bool,
) -> Result<()> {
    let body_color = if locked {
        if hovered {
            rgba([109, 74, 240], 1.0)
        } else {
            rgba([124, 92, 255], 0.95)
        }
    } else if hovered {
        rgba([234, 88, 12], 1.0)
    } else {
        rgba([245, 130, 32], 0.96)
    };
    let shackle_color = if locked {
        if light {
            rgba([109, 74, 240], 0.85)
        } else {
            rgba([196, 181, 253], 0.92)
        }
    } else if light {
        rgba([148, 163, 184], 0.90)
    } else {
        rgba([203, 213, 225], 0.88)
    };

    // 锁梁（闭锁在正上方，开锁向右上方抬起打开）
    if locked {
        let pts = [
            (cx - 3.2, cy - 0.5),
            (cx - 3.2, cy - 3.6),
            (cx - 1.8, cy - 5.4),
            (cx + 1.8, cy - 5.4),
            (cx + 3.2, cy - 3.6),
            (cx + 3.2, cy - 0.5),
        ];
        canvas.stroke_polyline(&pts, 1.7, shackle_color)?;
    } else {
        let pts = [
            (cx + 1.2, cy - 0.5),
            (cx + 1.2, cy - 4.0),
            (cx + 2.8, cy - 5.7),
            (cx + 5.4, cy - 5.4),
            (cx + 6.5, cy - 3.4),
        ];
        canvas.stroke_polyline(&pts, 1.6, shackle_color)?;
    }

    // 锁体圆角矩形
    canvas.solid_round_rect(
        rrect(
            D2D_RECT_F {
                left: cx - 5.2,
                top: cy - 1.0,
                right: cx + 5.2,
                bottom: cy + 6.4,
            },
            2.2,
        ),
        body_color,
    )?;
    // 中心锁孔
    let hole = if locked {
        rgba([255, 255, 255], 0.92)
    } else {
        rgba([92, 42, 8], 0.72)
    };
    canvas.fill_circle(D2D_POINT_2F { x: cx, y: cy + 2.5 }, 1.2, hole)?;
    canvas.stroke_line(
        D2D_POINT_2F { x: cx, y: cy + 2.6 },
        D2D_POINT_2F { x: cx, y: cy + 4.5 },
        1.2,
        hole,
    )?;
    Ok(())
}

fn draw_close_icon(
    canvas: &Canvas,
    cx: f32,
    cy: f32,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
) -> Result<()> {
    let r = 4.4;
    canvas.stroke_line(
        D2D_POINT_2F {
            x: cx - r,
            y: cy - r,
        },
        D2D_POINT_2F {
            x: cx + r,
            y: cy + r,
        },
        1.9,
        color,
    )?;
    canvas.stroke_line(
        D2D_POINT_2F {
            x: cx + r,
            y: cy - r,
        },
        D2D_POINT_2F {
            x: cx - r,
            y: cy + r,
        },
        1.9,
        color,
    )?;
    Ok(())
}

fn draw_resize_corner_arc(
    canvas: &Canvas,
    handle: Area,
    color: windows::Win32::Graphics::Direct2D::Common::D2D1_COLOR_F,
    active: bool,
) -> Result<()> {
    // 贴合图 1 右下角的小弧线角标
    let cx = handle.x + handle.w * 0.35;
    let cy = handle.y + handle.h * 0.35;
    let r = 8.0;
    let mut pts = [(0.0f32, 0.0f32); 7];
    for (idx, pt) in pts.iter_mut().enumerate() {
        let t = idx as f32 / 6.0;
        let angle = t * std::f32::consts::FRAC_PI_2;
        *pt = (cx + angle.cos() * r, cy + angle.sin() * r);
    }
    canvas.stroke_polyline(&pts, if active { 2.4 } else { 2.0 }, color)
}
