//! 桌面小组件与 Dock 共用的 1:1 原型材质表面着色器。
//!
//! 严格复原 HTML 原型五套核心材质：
//! 1. `glass` (`liquid`): 流体毛玻璃 — `blur(18px) saturate(165%/175%)` + `145deg` 线性渐变 + 左上折射内高光 + 3.5%/2.5% 微砂噪点
//! 2. `mica`: 哑光云母 — `blur(42px) saturate(125%/120%)` + 高浓柔雾填充 + 仅顶边漫反射高光 + 2.0%/1.5% 微砂噪点
//! 3. `metal`: 阳极氧化金属 — `155deg` 三段阳极光泽 + 90° 精密拉丝纹 + `0 2px 0` 硬质金属底座 + 顶边倒角高光 & 底边内凹暗角 + 4%/3% 微砂噪点
//! 4. `paper`: 墨水屏/暖纸 — 纯哑光暖纸底色 `#1e1e1c` / `#f4f2ec` + 5%/4.5% 纸浆纤维纹理 + 双层暖棕纸阴影（零镜面高光）
//! 5. `borderless`: 无界悬浮 — 透明无底无框，悬停时平滑浮现 `rgba(148,163,184,0.25)` 微轮廓框（文字双层柔光投影由外层作用域注入）

use super::*;
use crate::wallpaper::{WallpaperViewport, fill_refracted_wallpaper};
use windows::Win32::Graphics::Direct2D::{
    Common::D2D1_GRADIENT_STOP, D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
};

/// 公共表面绘制入口（Dock 与常规圆角容器调用）。
pub fn draw_surface(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
) -> windows::core::Result<()> {
    draw_surface_ex(c, b, r, light, key, alpha, border, 0.0, None)
}

/// 带壁纸光学折射视口的公共表面绘制入口（供 Dock 五套新材质使用，零直角溢出）。
#[allow(clippy::too_many_arguments)]
pub fn draw_surface_with_wallpaper(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
    wallpaper: Option<WallpaperViewport>,
) -> windows::core::Result<()> {
    draw_surface_ex(c, b, r, light, key, alpha, border, 0.0, wallpaper)
}

/// 带悬停进度与壁纸光学折射视口的完整材质表面绘制入口。
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_surface_ex(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    light: bool,
    key: &str,
    alpha: f32,
    border: f32,
    hover: f32,
    wallpaper: Option<WallpaperViewport>,
) -> windows::core::Result<()> {
    let alpha = alpha.clamp(0.0, 1.0);
    if key == "clear" || alpha <= 0.001 {
        return Ok(());
    }
    let rr = D2D1_ROUNDED_RECT {
        rect: b,
        radiusX: r,
        radiusY: r,
    };

    // 5. 无界悬浮：平时完全透明，悬停时浮现柔和轮廓线 rgba(148, 163, 184, 0.25)。
    if key == "borderless" {
        let h = hover.clamp(0.0, 1.0);
        if border > 0.0 && h > 0.01 {
            let rim = inset_round_rect(b, r, 0.5);
            c.stroke_round_rect(rim, rgba([148, 163, 184], 0.25 * h * alpha), border)?;
        }
        return Ok(());
    }

    if key == "solid" {
        return c.solid_round_rect(
            rr,
            rgba(if light { [248, 248, 251] } else { [32, 33, 40] }, alpha),
        );
    }

    let white = [255, 255, 255];
    let navy = [15, 23, 42];
    let warm_shadow = [30, 26, 20];

    // 1. 外投影（严格排除卡片圆角矩形内部，彻底消除阴影透过半透明玻璃把卡片染灰的问题）。
    draw_outer_shadow_and_lip(c, b, rr, light, key, alpha, navy, warm_shadow)?;

    // 2. 壁纸 W3C 标准光学折射底图（glass: 18px blur + 165%/175% sat；mica: 42px blur + 125%/120% sat）。
    let is_mica = key == "mica";
    let is_glass = matches!(key, "glass" | "liquid");
    if (is_glass || is_mica)
        && let Some(vp) = wallpaper
    {
        // 壁纸折射层承载模糊背景，随卡片设定不透明度同步渐隐。
        let _ = fill_refracted_wallpaper(c, rr, vp, light, is_mica, alpha);
    }

    // 3. 主体材质着色层。
    let stop = |position: f32, rgb: [u8; 3], a: f32| D2D1_GRADIENT_STOP {
        position,
        color: rgba(rgb, (a * alpha).clamp(0.0, 1.0)),
    };

    match (key, light) {
        // 2. 哑光云母 Matte Mica
        ("mica", false) => {
            c.solid_round_rect(rr, rgba([24, 28, 38], 0.80 * alpha))?;
            c.grain(rr, 0.020 * alpha, false)?;
        }
        ("mica", true) => {
            c.solid_round_rect(rr, rgba([246, 248, 251], 0.84 * alpha))?;
            c.grain(rr, 0.015 * alpha, false)?;
        }
        // 3. 阳极氧化金属 Anodized Metal
        ("metal", false) => {
            let axis = css_gradient_axis(b, 155.0);
            c.linear_round_rect(
                rr,
                axis,
                &[
                    stop(0.0, [50, 55, 65], 1.0),
                    stop(0.52, [32, 36, 44], 1.0),
                    stop(1.0, [23, 26, 33], 1.0),
                ],
            )?;
            draw_metal_brushing(c, b, r, white, 0.018 * alpha)?;
            draw_metal_bottom_bevel(c, b, r, [0, 0, 0], 0.50 * alpha)?;
            c.grain(rr, 0.040 * alpha, false)?;
        }
        ("metal", true) => {
            let axis = css_gradient_axis(b, 155.0);
            c.linear_round_rect(
                rr,
                axis,
                &[
                    stop(0.0, [229, 232, 237], 1.0),
                    stop(0.55, [205, 210, 218], 1.0),
                    stop(1.0, [190, 196, 206], 1.0),
                ],
            )?;
            draw_metal_brushing(c, b, r, navy, 0.018 * alpha)?;
            draw_metal_bottom_bevel(c, b, r, navy, 0.12 * alpha)?;
            c.grain(rr, 0.030 * alpha, false)?;
        }
        // 4. 墨水屏 / 暖纸 Warm Paper
        ("paper", false) => {
            c.solid_round_rect(rr, rgba([30, 30, 28], alpha))?;
            c.grain(rr, 0.050 * alpha, true)?;
        }
        ("paper", true) => {
            c.solid_round_rect(rr, rgba([244, 242, 236], alpha))?;
            c.grain(rr, 0.045 * alpha, true)?;
        }
        // 1. 流体毛玻璃 Liquid Glass（默认）
        (_, false) => {
            let axis = css_gradient_axis(b, 145.0);
            c.linear_round_rect(
                rr,
                axis,
                &[stop(0.0, white, 0.16), stop(1.0, navy, 0.34)],
            )?;
            c.grain(rr, 0.035 * alpha, false)?;
        }
        (_, true) => {
            let axis = css_gradient_axis(b, 145.0);
            c.linear_round_rect(
                rr,
                axis,
                &[stop(0.0, white, 0.58), stop(1.0, [241, 245, 249], 0.36)],
            )?;
            c.grain(rr, 0.025 * alpha, false)?;
        }
    }

    // 4. 内高光（inset box-shadow）与 1px 外描边。
    if border > 0.0 {
        let outer_rim = inset_round_rect(b, r, 0.5 * border);
        let inner_rim = inset_round_rect(b, r, 1.35 * border);
        let vertical_axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: (b.left + b.right) * 0.5,
                y: b.top,
            },
            endPoint: D2D_POINT_2F {
                x: (b.left + b.right) * 0.5,
                y: b.bottom,
            },
        };
        let diag_axis = css_gradient_axis(b, 135.0);

        match (key, light) {
            ("paper", false) => {
                c.stroke_round_rect(outer_rim, rgba([244, 242, 236], 0.10 * alpha), border)?;
            }
            ("paper", true) => {
                c.stroke_round_rect(outer_rim, rgba([30, 30, 28], 0.09 * alpha), border)?;
            }
            ("mica", false) => {
                // inset 0 1px 0 rgba(255,255,255,0.12)
                c.stroke_linear_round_rect(
                    inner_rim,
                    vertical_axis,
                    &[
                        stop(0.0, white, 0.13),
                        stop(0.16, white, 0.0),
                        stop(1.0, white, 0.0),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba(white, 0.11 * alpha), border)?;
            }
            ("mica", true) => {
                // inset 0 1px 0 rgba(255,255,255,0.95)
                c.stroke_linear_round_rect(
                    inner_rim,
                    vertical_axis,
                    &[
                        stop(0.0, white, 0.95),
                        stop(0.20, white, 0.0),
                        stop(1.0, white, 0.0),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba(navy, 0.09 * alpha), border)?;
            }
            ("metal", false) => {
                // inset 0 1px 0 rgba(255,255,255,0.22)
                c.stroke_linear_round_rect(
                    inner_rim,
                    vertical_axis,
                    &[
                        stop(0.0, white, 0.24),
                        stop(0.18, white, 0.0),
                        stop(1.0, [0, 0, 0], 0.28),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba([69, 76, 89], alpha), border)?;
            }
            ("metal", true) => {
                // inset 0 1px 0 rgba(255,255,255,0.95)
                c.stroke_linear_round_rect(
                    inner_rim,
                    vertical_axis,
                    &[
                        stop(0.0, white, 0.95),
                        stop(0.22, white, 0.0),
                        stop(1.0, navy, 0.10),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba(white, 0.85 * alpha), border)?;
            }
            // 流体毛玻璃：inset 1px 1px 0 + inset -1px -1px 0
            (_, false) => {
                c.stroke_linear_round_rect(
                    inner_rim,
                    diag_axis,
                    &[
                        stop(0.0, white, 0.42),
                        stop(0.45, white, 0.03),
                        stop(1.0, white, 0.06),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba(white, 0.18 * alpha), border)?;
            }
            (_, true) => {
                c.stroke_linear_round_rect(
                    inner_rim,
                    diag_axis,
                    &[
                        stop(0.0, white, 0.92),
                        stop(0.48, white, 0.08),
                        stop(1.0, navy, 0.05),
                    ],
                    border,
                )?;
                c.stroke_round_rect(outer_rim, rgba(white, 0.72 * alpha), border)?;
            }
        }
    }

    Ok(())
}

/// W3C CSS `linear-gradient(<angle>deg, ...)` 标准渐变轴起止点。
pub(crate) fn css_gradient_axis(
    b: D2D_RECT_F,
    angle_deg: f32,
) -> D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let cx = (b.left + b.right) * 0.5;
    let cy = (b.top + b.bottom) * 0.5;
    let hw = (b.right - b.left).max(1.0) * 0.5;
    let hh = (b.bottom - b.top).max(1.0) * 0.5;
    let half_len = hw * dx.abs() + hh * dy.abs();
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: cx - dx * half_len,
            y: cy - dy * half_len,
        },
        endPoint: D2D_POINT_2F {
            x: cx + dx * half_len,
            y: cy + dy * half_len,
        },
    }
}

fn inset_round_rect(b: D2D_RECT_F, r: f32, delta: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: D2D_RECT_F {
            left: b.left + delta,
            top: b.top + delta,
            right: (b.right - delta).max(b.left + delta),
            bottom: (b.bottom - delta).max(b.top + delta),
        },
        radiusX: (r - delta).max(0.5),
        radiusY: (r - delta).max(0.5),
    }
}

/// 90° 垂直 1px/3px 周期金属拉丝细纹（按圆角边界精确内缩）。
fn draw_metal_brushing(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    rgb: [u8; 3],
    alpha: f32,
) -> windows::core::Result<()> {
    let start_x = b.left.ceil() as i32;
    let end_x = b.right.floor() as i32;
    if end_x <= start_x {
        return Ok(());
    }
    let stripes = (start_x..end_x).step_by(3).filter_map(|ix| {
        let x = ix as f32;
        if x + 1.0 > b.right {
            return None;
        }
        let cx = x + 0.5;
        let d = (r - (cx - b.left).min(b.right - cx)).clamp(0.0, r);
        let inset = r - (r * r - d * d).max(0.0).sqrt();
        let top = b.top + inset;
        let bottom = b.bottom - inset;
        (bottom > top + 0.5).then_some(D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: x,
                right: x + 1.0,
                top,
                bottom,
            },
            radiusX: 0.0,
            radiusY: 0.0,
        })
    });
    c.solid_round_rects(stripes, rgba(rgb, alpha))
}

/// 阳极氧化金属底部内凹暗角 `inset 0 -2px 4px`。
fn draw_metal_bottom_bevel(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    rgb: [u8; 3],
    peak_alpha: f32,
) -> windows::core::Result<()> {
    let h = (b.bottom - b.top).max(12.0);
    let band = (6.0 / h).clamp(0.02, 0.25);
    let axis = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: (b.left + b.right) * 0.5,
            y: b.top,
        },
        endPoint: D2D_POINT_2F {
            x: (b.left + b.right) * 0.5,
            y: b.bottom,
        },
    };
    c.linear_round_rect(
        D2D1_ROUNDED_RECT {
            rect: b,
            radiusX: r,
            radiusY: r,
        },
        axis,
        &[
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba(rgb, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0 - band,
                color: rgba(rgb, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba(rgb, peak_alpha),
            },
        ],
    )
}

/// 在排除卡片内部的外部遮罩中绘制各材质专属柔和投影及阳极金属 `0 2px 0` 硬质底座。
#[allow(clippy::too_many_arguments)]
fn draw_outer_shadow_and_lip(
    c: &Canvas,
    b: D2D_RECT_F,
    rr: D2D1_ROUNDED_RECT,
    light: bool,
    key: &str,
    alpha: f32,
    navy: [u8; 3],
    warm_shadow: [u8; 3],
) -> windows::core::Result<()> {
    let (shadow_rgb, total_alpha, max_dy, max_spread) = match (key, light) {
        ("mica", false) => ([0, 0, 0], 0.30, 14.0, 14.0),
        ("mica", true) => (navy, 0.08, 12.0, 13.0),
        ("metal", false) => ([0, 0, 0], 0.46, 18.0, 18.0),
        ("metal", true) => (navy, 0.16, 16.0, 15.0),
        ("paper", false) => ([0, 0, 0], 0.36, 12.0, 12.0),
        ("paper", true) => (warm_shadow, 0.12, 11.0, 12.0),
        (_, false) => ([0, 0, 0], 0.28, 18.0, 18.0),
        (_, true) => (navy, 0.10, 16.0, 16.0),
    };

    let outer = D2D_RECT_F {
        left: b.left - max_spread - 4.0,
        top: b.top - max_spread * 0.6 - 2.0,
        right: b.right + max_spread + 4.0,
        bottom: b.bottom + max_dy + max_spread + 4.0,
    };

    c.with_excluded_round_rect(outer, rr, || {
        // 24 层 0.7px 级高斯衰减软投影（每层色阶变化 <= 1/255，彻底消除大步进阶梯条纹）。
        const LAYERS: usize = 24;
        let mut weights = [0.0f32; LAYERS];
        let mut sum = 0.0f32;
        for (k, slot) in weights.iter_mut().enumerate() {
            let t = (k as f32 + 0.5) / LAYERS as f32;
            let w = (-3.6 * t * t).exp();
            *slot = w;
            sum += w;
        }
        for (k, &w) in weights.iter().enumerate() {
            let t = (k as f32 + 1.0) / LAYERS as f32;
            let dy = max_dy * t * 0.92;
            let sp = max_spread * t;
            let layer_rect = D2D_RECT_F {
                left: b.left - sp,
                top: b.top + dy - sp * 0.35,
                right: b.right + sp,
                bottom: b.bottom + dy + sp * 0.65,
            };
            let layer_rr = D2D1_ROUNDED_RECT {
                rect: layer_rect,
                radiusX: rr.radiusX + sp * 0.62,
                radiusY: rr.radiusY + sp * 0.62,
            };
            let layer_alpha = (total_alpha * (w / sum) * 1.45 * alpha).clamp(0.0, 1.0);
            if layer_alpha > 0.0005 {
                c.solid_round_rect(layer_rr, rgba(shadow_rgb, layer_alpha))?;
            }
        }

        // 阳极氧化金属专属立体硬质底座：`0 2px 0 #101217` (dark) / `0 2px 0 #949ba8` (light)
        if key == "metal" {
            let lip_rgb = if light { [148, 155, 168] } else { [16, 18, 23] };
            let lip = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: b.left,
                    top: b.top + 2.0,
                    right: b.right,
                    bottom: b.bottom + 2.0,
                },
                radiusX: rr.radiusX,
                radiusY: rr.radiusY,
            };
            c.solid_round_rect(lip, rgba(lip_rgb, alpha))?;
        }
        Ok(())
    })
}
