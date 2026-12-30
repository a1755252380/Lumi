//! 桌面组件共用视觉原语库与绘制上下文（9 款组件统一复用的稳定契约）。
//!
//! 材质-内容契约说明：
//! - 当 `ctx.theme.chart_mode == ChartMode::MonochromeInk`（如墨水暖纸 `paper`）时，
//!   所有图表原语自动退化为纯单色墨线/刻度，禁用霓虹渐变与发光。
//! - 当 `ctx.theme.chart_mode == ChartMode::CncPrecision`（如阳极氧化金属 `metal`）时，
//!   环形仪表与线性进度条自动带内凹槽质感与底缘微反光。

use std::{cell::RefCell, sync::Arc};

use lumi_core::{desktop_layout::WidgetSizeClass, event::ArtworkBitmap};
use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
    },
    core::Result,
};

use crate::{
    canvas::Canvas,
    surface::{ChartMode, SurfaceTheme, draw_sub_surface_with_radius, rgba},
    widgets::layout::CardLayoutMetrics,
};

/// 卡片内可直接点击的桌面动作热区（卡片局部 DIP 坐标，范围 `0..width × 0..height`）。
#[derive(Clone, Debug, PartialEq)]
pub struct ActionHit {
    pub action_id: String,
    pub rect: D2D_RECT_F,
}

/// 传给每款组件 `draw(ctx, cfg, data)` 的统一只读上下文与动作收集器。
pub struct WidgetDrawCtx<'a, 'b> {
    pub canvas: &'a Canvas<'b>,
    pub theme: SurfaceTheme,
    pub size_class: WidgetSizeClass,
    pub style_variant: &'a str,
    pub width: f32,
    pub height: f32,
    pub outer_radius: f32,
    pub layout: CardLayoutMetrics,
    pub light: bool,
    pub hover: f32,
    pub pointer_local: Option<[f32; 2]>,
    /// 当前帧是否允许运行持续动效（由 `motion::MotionPolicy` 计算，默认 `false`）。
    pub motion_allowed: bool,
    pub actions: RefCell<Vec<ActionHit>>,
}

impl<'a, 'b> WidgetDrawCtx<'a, 'b> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        canvas: &'a Canvas<'b>,
        theme: SurfaceTheme,
        size_class: WidgetSizeClass,
        style_variant: &'a str,
        width: f32,
        height: f32,
        outer_radius: f32,
        layout: CardLayoutMetrics,
        light: bool,
        hover: f32,
        pointer_local: Option<[f32; 2]>,
    ) -> Self {
        Self {
            canvas,
            theme,
            size_class,
            style_variant,
            width,
            height,
            outer_radius,
            layout,
            light,
            hover,
            pointer_local,
            motion_allowed: false,
            actions: RefCell::new(Vec::new()),
        }
    }

    pub fn with_motion_allowed(mut self, motion_allowed: bool) -> Self {
        self.motion_allowed = motion_allowed;
        self
    }

    /// 登记一个卡片内部可直操热区（已锁定卡片上仍可点击）。
    pub fn push_action(&self, action_id: impl Into<String>, rect: D2D_RECT_F) {
        if rect.right > rect.left && rect.bottom > rect.top {
            self.actions.borrow_mut().push(ActionHit {
                action_id: action_id.into(),
                rect,
            });
        }
    }

    /// 取出本次绘制收集的全部 `ActionHit`。
    pub fn take_actions(&self) -> Vec<ActionHit> {
        self.actions.take()
    }

    /// 卡片外框本地矩形 `0..width × 0..height`。
    #[inline]
    pub fn bounds(&self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: self.width,
            bottom: self.height,
        }
    }

    /// 主文字墨色（带透明度）。
    #[inline]
    pub fn ink(&self, alpha: f32) -> D2D1_COLOR_F {
        rgba(self.theme.ink_rgb, alpha)
    }

    /// 次级说明文字墨色（按当前材质契约 `muted_alpha` 自动适配）。
    #[inline]
    pub fn muted(&self) -> D2D1_COLOR_F {
        crate::surface::widget::muted(&self.theme)
    }

    /// 细分割线墨色（按当前材质契约 `hairline_alpha` 自动适配）。
    #[inline]
    pub fn hairline(&self) -> D2D1_COLOR_F {
        crate::surface::widget::hairline(&self.theme)
    }

    pub(crate) fn danger_rgb(&self) -> [u8; 3] {
        if self.is_monochrome() {
            self.theme.ink_rgb
        } else if self.light {
            [186, 26, 26]
        } else {
            [255, 137, 125]
        }
    }

    pub(crate) fn track(&self) -> D2D1_COLOR_F {
        let mut color = self.hairline();
        color.a = match (self.theme.material, self.light) {
            ("paper", true) => 0.10,
            ("paper", false) => 0.12,
            (_, true) => 0.12,
            (_, false) => 0.14,
        };
        color
    }

    /// 翻页时钟和专注计时共用同一张圆角面板，中缝两端不另做圆角。
    pub(crate) fn flip_panel(&self, rect: D2D_RECT_F, radius: f32) -> Result<()> {
        let (top, bottom) = if self.light {
            (rgba([255; 3], 0.86), rgba([238, 240, 248], 0.92))
        } else {
            (rgba([42, 46, 58], 0.92), rgba([30, 33, 43], 0.96))
        };
        self.canvas.linear_round_rect(
            D2D1_ROUNDED_RECT { rect, radiusX: radius, radiusY: radius },
            crate::surface::css_gradient_axis(rect, 180.0),
            &[
                D2D1_GRADIENT_STOP { position: 0.0, color: top },
                D2D1_GRADIENT_STOP { position: 0.5, color: top },
                D2D1_GRADIENT_STOP { position: 0.5, color: bottom },
                D2D1_GRADIENT_STOP { position: 1.0, color: bottom },
            ],
        )
    }

    /// 材质语义主强调色。
    #[inline]
    pub fn accent_primary(&self, alpha: f32) -> D2D1_COLOR_F {
        rgba(self.theme.accent.primary, alpha)
    }

    /// 材质语义次强调色。
    #[inline]
    pub fn accent_secondary(&self, alpha: f32) -> D2D1_COLOR_F {
        rgba(self.theme.accent.secondary, alpha)
    }

    /// 材质语义警示色。
    #[inline]
    pub fn accent_warn(&self, alpha: f32) -> D2D1_COLOR_F {
        rgba(self.theme.accent.warn, alpha)
    }

    /// 材质语义正常/成功色。
    #[inline]
    pub fn accent_ok(&self, alpha: f32) -> D2D1_COLOR_F {
        rgba(self.theme.accent.ok, alpha)
    }

    /// 当前材质是否处于纯单色印刷契约（如墨水暖纸 `paper`）。
    #[inline]
    pub fn is_monochrome(&self) -> bool {
        self.theme.chart_mode == ChartMode::MonochromeInk
    }

    /// 判断悬停指针是否正落在卡片内某按钮热区上（用于按钮微交互高亮）。
    pub fn is_hovered_rect(&self, rect: D2D_RECT_F) -> bool {
        let Some([px, py]) = self.pointer_local else {
            return false;
        };
        self.hover > 0.01 && px >= rect.left && px <= rect.right && py >= rect.top && py <= rect.bottom
    }

    /// 计算内嵌子矩形相对于外层卡片的同心圆角半径。
    #[inline]
    pub fn concentric_radius_for(&self, inner: D2D_RECT_F) -> f32 {
        self.layout.inner_radius_for(inner)
    }
}

/// 平滑三次贝塞尔微趋势曲线 + 底部渐隐填充。
///
/// - `ChartMode::MonochromeInk`（如 `paper`）下自动纯单色墨线，无霓虹渐变/发光。
/// - `values` 少于 2 个有效有限值时退化为水平细基线，绝不 panic。
pub fn draw_sparkline(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    values: &[f32],
    color: [u8; 3],
    show_latest_dot: bool,
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 4.0 || h <= 4.0 {
        return Ok(());
    }

    let mono = ctx.is_monochrome() || !ctx.theme.allow_neon_gradient;
    let effective_rgb = if ctx.is_monochrome() {
        ctx.theme.ink_rgb
    } else {
        color
    };

    let pts: Vec<f32> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if pts.len() < 2 {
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
            ctx.hairline(),
        )?;
        return Ok(());
    }

    let raw_min = pts.iter().copied().fold(f32::INFINITY, f32::min);
    let raw_max = pts.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    let min_v = (raw_min * 0.85).min(raw_min - 2.0);
    let max_v = raw_max.max(min_v + 10.0);
    let span = (max_v - min_v).max(1.0);

    let pad_x = 3.5_f32.min(w * 0.1);
    let pad_top = 4.0_f32.min(h * 0.2);
    let pad_bot = 3.0_f32.min(h * 0.15);
    let usable_w = (w - pad_x * 2.0).max(1.0);
    let usable_h = (h - pad_top - pad_bot).max(1.0);
    let last_idx = (pts.len() - 1) as f32;

    let coords: Vec<(f32, f32)> = pts
        .iter()
        .enumerate()
        .map(|(i, &v)| {
            let x = rect.left + pad_x + (i as f32 / last_idx) * usable_w;
            let norm = ((v - min_v) / span).clamp(0.0, 1.0);
            let y = rect.bottom - pad_bot - norm * usable_h;
            (x, y)
        })
        .collect();

    if !mono {
        ctx.canvas.fill_bezier_area(
            &coords,
            rect.bottom - 1.0,
            rgba(effective_rgb, 0.28),
            rgba(effective_rgb, 0.0),
        )?;
    }

    let stroke_w = if mono { 1.5 } else { 2.0 };
    let line_col = rgba(effective_rgb, if mono { 0.88 } else { 0.96 });
    let stops = [
        D2D1_GRADIENT_STOP {
            position: 0.0,
            color: rgba(effective_rgb, if mono { 0.82 } else { 0.78 }),
        },
        D2D1_GRADIENT_STOP {
            position: 1.0,
            color: line_col,
        },
    ];
    ctx.canvas.stroke_linear_bezier(&coords, stroke_w, &stops)?;

    if show_latest_dot && let Some(&(lx, ly)) = coords.last() {
        let tip = D2D_POINT_2F { x: lx, y: ly };
        if !mono {
            ctx.canvas.radial_ellipse(
                tip,
                6.5,
                6.5,
                rgba(effective_rgb, 0.42),
                rgba(effective_rgb, 0.0),
            )?;
        }
        ctx.canvas
            .fill_circle(tip, if mono { 2.2 } else { 3.0 }, rgba(effective_rgb, 1.0))?;
    }
    Ok(())
}

/// 圆角端点弧形进度仪表（12 点钟起顺时针扫描）。
///
/// - `ChartMode::CncPrecision`（金属）自动绘制内凹槽底轨与微反光边缘。
/// - `ChartMode::MonochromeInk`（暖纸）自动采用单色细轨与纯墨弧线。
pub fn draw_arc_gauge(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    thickness: f32,
    ratio: f32,
    color: [u8; 3],
) -> Result<()> {
    if radius <= 1.0 || thickness <= 0.4 {
        return Ok(());
    }
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mono = ctx.is_monochrome();
    let effective_rgb = if mono { ctx.theme.ink_rgb } else { color };

    match ctx.theme.chart_mode {
        ChartMode::CncPrecision => {
            // 阳极氧化金属 CNC 内凹槽：外暗内亮 + 微偏移底缘高光
            let groove_bg = if ctx.light {
                rgba([15, 23, 42], 0.14)
            } else {
                rgba([0, 0, 0], 0.44)
            };
            ctx.canvas
                .stroke_circle(center, radius, thickness + 1.4, groove_bg)?;
            ctx.canvas.stroke_circle(
                D2D_POINT_2F {
                    x: center.x,
                    y: center.y + 0.8,
                },
                radius + thickness * 0.5,
                0.8,
                rgba([255, 255, 255], if ctx.light { 0.42 } else { 0.12 }),
            )?;
            ctx.canvas.stroke_circle(
                D2D_POINT_2F {
                    x: center.x,
                    y: center.y - 0.6,
                },
                (radius - thickness * 0.5).max(1.0),
                0.8,
                rgba([0, 0, 0], if ctx.light { 0.14 } else { 0.34 }),
            )?;
        }
        ChartMode::MonochromeInk => {
            ctx.canvas
                .stroke_circle(center, radius, (thickness * 0.75).max(1.2), ctx.hairline())?;
        }
        _ => {
            ctx.canvas.stroke_circle(
                center,
                radius,
                thickness,
                ctx.track(),
            )?;
        }
    }

    let sweep = ratio * 360.0;
    if sweep > 0.4 {
        let active_w = if mono {
            (thickness * 0.88).max(1.5)
        } else {
            thickness
        };
        if matches!(
            ctx.theme.chart_mode,
            ChartMode::ObsidianGlow | ChartMode::LuminousGlass
        ) && ctx.theme.allow_neon_gradient
        {
            ctx.canvas.stroke_arc(
                center,
                radius,
                -90.0,
                sweep,
                active_w + 2.4,
                rgba(effective_rgb, 0.22),
            )?;
        }
        ctx.canvas.stroke_arc(
            center,
            radius,
            -90.0,
            sweep,
            active_w,
            rgba(effective_rgb, 0.96),
        )?;
    }
    Ok(())
}

/// 精密线性进度条 / 墨水暖纸刻度条。
pub fn draw_linear_meter(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    ratio: f32,
    color: [u8; 3],
) -> Result<()> {
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w <= 2.0 || h <= 1.0 {
        return Ok(());
    }
    let ratio = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let r = (h * 0.5).min(6.0);
    let track = D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    };

    match ctx.theme.chart_mode {
        ChartMode::MonochromeInk => {
            // 墨水暖纸：细线刻度槽 + 25%/50%/75% 刻度线 + 纯墨填充
            ctx.canvas.solid_round_rect(track, ctx.ink(0.06))?;
            ctx.canvas.stroke_round_rect(track, ctx.ink(0.22), 0.9)?;
            for frac in [0.25_f32, 0.5, 0.75] {
                let tx = rect.left + w * frac;
                ctx.canvas.stroke_line(
                    D2D_POINT_2F { x: tx, y: rect.top },
                    D2D_POINT_2F {
                        x: tx,
                        y: rect.bottom,
                    },
                    0.75,
                    ctx.ink(0.16),
                )?;
            }
            let fill_w = (w * ratio).max(if ratio > 0.01 { h } else { 0.0 }).min(w);
            if fill_w > 0.5 {
                let fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        right: rect.left + fill_w,
                        ..rect
                    },
                    radiusX: r,
                    radiusY: r,
                };
                ctx.canvas.solid_round_rect(fill, ctx.ink(0.88))?;
            }
        }
        ChartMode::CncPrecision => {
            // 阳极金属：CNC 内凹轨道 + 底部微亮边 + 锐利纯色填充
            let groove = if ctx.light {
                rgba([15, 23, 42], 0.14)
            } else {
                rgba([0, 0, 0], 0.42)
            };
            ctx.canvas.solid_round_rect(track, groove)?;
            ctx.canvas.stroke_line(
                D2D_POINT_2F {
                    x: rect.left + r,
                    y: rect.bottom + 0.6,
                },
                D2D_POINT_2F {
                    x: rect.right - r,
                    y: rect.bottom + 0.6,
                },
                0.8,
                rgba([255, 255, 255], if ctx.light { 0.44 } else { 0.14 }),
            )?;
            let fill_w = (w * ratio).max(if ratio > 0.01 { h } else { 0.0 }).min(w);
            if fill_w > 0.5 {
                let fill = D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        right: rect.left + fill_w,
                        ..rect
                    },
                    radiusX: r,
                    radiusY: r,
                };
                ctx.canvas.solid_round_rect(fill, rgba(color, 0.96))?;
            }
        }
        _ => {
            ctx.canvas
                .solid_round_rect(track, ctx.track())?;
            let fill_w = (w * ratio).max(if ratio > 0.01 { h } else { 0.0 }).min(w);
            if fill_w > 0.5 {
                let fill_rect = D2D_RECT_F {
                    right: rect.left + fill_w,
                    ..rect
                };
                let fill = D2D1_ROUNDED_RECT {
                    rect: fill_rect,
                    radiusX: r,
                    radiusY: r,
                };
                if ctx.theme.allow_neon_gradient {
                    let stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: rgba(color, 0.84),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: rgba(color, 1.0),
                        },
                    ];
                    ctx.canvas.linear_round_rect(
                        fill,
                        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: D2D_POINT_2F {
                                x: fill_rect.left,
                                y: fill_rect.top,
                            },
                            endPoint: D2D_POINT_2F {
                                x: fill_rect.right,
                                y: fill_rect.top,
                            },
                        },
                        &stops,
                    )?;
                } else {
                    ctx.canvas.solid_round_rect(fill, rgba(color, 0.94))?;
                }
            }
        }
    }
    Ok(())
}

/// 绘制黑胶唱片 / 圆形旋转封面（从内存图片字节解码并复用设备缓存；无封面时绘精致矢量黑胶回退）。
#[allow(clippy::too_many_arguments)]
pub fn draw_vinyl_artwork(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    artwork_key: Option<&str>,
    artwork_bytes: Option<&[u8]>,
    accent_rgb: [u8; 3],
    spin_rad: f32,
) -> Result<()> {
    let bitmap = artwork_bytes.and_then(|bytes| {
        if bytes.is_empty() {
            None
        } else {
            ctx.canvas.decoded_artwork_bitmap(artwork_key, bytes).ok()
        }
    });
    draw_vinyl_disc_inner(ctx, center, radius, bitmap.as_ref(), accent_rgb, spin_rad)
}

/// 直接复用 `MediaSessionInfo.artwork`（预乘 BGRA8 `Arc<ArtworkBitmap>`）的黑胶唱片绘制入口，零重编码。
pub fn draw_vinyl_artwork_bitmap(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    artwork: Option<&Arc<ArtworkBitmap>>,
    accent_rgb: [u8; 3],
    spin_rad: f32,
) -> Result<()> {
    let bitmap = artwork.and_then(|art| ctx.canvas.artwork_bitmap(art).ok());
    draw_vinyl_disc_inner(ctx, center, radius, bitmap.as_ref(), accent_rgb, spin_rad)
}

fn draw_vinyl_disc_inner(
    ctx: &WidgetDrawCtx,
    center: D2D_POINT_2F,
    radius: f32,
    bitmap: Option<&windows::Win32::Graphics::Direct2D::ID2D1Bitmap1>,
    accent_rgb: [u8; 3],
    spin_rad: f32,
) -> Result<()> {
    if radius <= 2.0 {
        return Ok(());
    }
    let mono = ctx.is_monochrome();
    let label_rgb = if mono { ctx.theme.ink_rgb } else { accent_rgb };
    let angle_deg = spin_rad.to_degrees();

    // 接触投影
    ctx.canvas.fill_circle(
        D2D_POINT_2F {
            x: center.x,
            y: center.y + (radius * 0.08).clamp(1.0, 3.0),
        },
        radius,
        rgba([0, 0, 0], if ctx.light { 0.14 } else { 0.34 }),
    )?;

    ctx.canvas.with_rotation(center.x, center.y, angle_deg, || {
        // 唱片外圈深色盘面
        let disc_base = if mono && ctx.light {
            rgba([34, 32, 28], 0.94)
        } else {
            rgba([16, 18, 24], 0.96)
        };
        ctx.canvas.fill_circle(center, radius, disc_base)?;

        // 同心音轨微纹
        for frac in [0.88_f32, 0.74, 0.60] {
            ctx.canvas.stroke_circle(
                center,
                radius * frac,
                0.75,
                rgba([255, 255, 255], 0.08),
            )?;
        }

        // 唱片盘面斜向高光弧
        ctx.canvas.stroke_arc(
            center,
            radius * 0.80,
            -55.0,
            42.0,
            (radius * 0.08).clamp(1.2, 3.0),
            rgba([255, 255, 255], 0.14),
        )?;
        ctx.canvas.stroke_arc(
            center,
            radius * 0.80,
            125.0,
            42.0,
            (radius * 0.08).clamp(1.2, 3.0),
            rgba([255, 255, 255], 0.10),
        )?;

        // 中心封面或主色标贴
        let label_r = (radius * 0.56).max(4.0);
        if let Some(bmp) = bitmap {
            let cover_rect = D2D_RECT_F {
                left: center.x - label_r,
                top: center.y - label_r,
                right: center.x + label_r,
                bottom: center.y + label_r,
            };
            ctx.canvas.with_circle_clip(center, label_r, || {
                ctx.canvas.draw_bitmap(bmp, cover_rect);
                Ok(())
            })?;
        } else {
            ctx.canvas
                .fill_circle(center, label_r, rgba(label_rgb, 0.90))?;
            ctx.canvas.stroke_circle(
                center,
                label_r * 0.72,
                0.9,
                rgba([255, 255, 255], 0.28),
            )?;
        }

        // 中央主轴孔与金属环
        let hole_r = (radius * 0.16).clamp(2.4, 7.0);
        ctx.canvas
            .fill_circle(center, hole_r, rgba([15, 23, 42], 0.92))?;
        ctx.canvas
            .stroke_circle(center, hole_r, 1.0, rgba([255, 255, 255], 0.32))?;
        Ok(())
    })?;

    // 外缘细描边
    ctx.canvas.stroke_circle(
        center,
        radius - 0.5,
        0.9,
        rgba([255, 255, 255], if ctx.light { 0.30 } else { 0.14 }),
    )
}

/// 基于 DirectWrite 的自动换行与省略号裁切文本原语。
pub fn draw_smart_text(
    ctx: &WidgetDrawCtx,
    text: &str,
    rect: D2D_RECT_F,
    font_size: f32,
    bold: bool,
    max_lines: usize,
    color: D2D1_COLOR_F,
) -> Result<()> {
    ctx.canvas
        .draw_smart_text(text, rect, font_size, bold, max_lines, color)
}

/// 复用 `SurfaceTheme` 绘制内嵌次级卡片表面（自动适配 7 套材质质感）。
pub fn draw_sub_card(ctx: &WidgetDrawCtx, rect: D2D_RECT_F, radius: f32) -> Result<()> {
    draw_sub_surface_with_radius(ctx.canvas, rect, radius, &ctx.theme, 1.0)
}

/// 支持自定义透明缩放因子的内嵌次级卡片绘制（适合悬停渐显或弱化状态）。
pub fn draw_sub_card_alpha(
    ctx: &WidgetDrawCtx,
    rect: D2D_RECT_F,
    radius: f32,
    alpha_scale: f32,
) -> Result<()> {
    draw_sub_surface_with_radius(ctx.canvas, rect, radius, &ctx.theme, alpha_scale)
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
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn primitives_render_cleanly_across_materials() {
        let surface = OffscreenSurface::new(360, 200).unwrap();
        let mut pixels = vec![0u8; 360 * 200 * 4];
        for mat in ["liquid_glass", "metal", "paper", "obsidian"] {
            let theme = resolve_surface_theme(
                mat,
                ThemePolarity::Dark,
                LocalWallpaperSample::fallback(false),
                65,
                None,
            );
            let layout = compute_card_layout(WidgetSizeClass::Medium, 352.0, 168.0);
            surface
                .draw_rgba(96, &mut pixels, |canvas| {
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
                    draw_sub_card(&ctx, layout.content, layout.inner_radius)?;
                    draw_sparkline(
                        &ctx,
                        D2D_RECT_F {
                            left: 20.0,
                            top: 20.0,
                            right: 160.0,
                            bottom: 70.0,
                        },
                        &[18.0, 24.0, 20.0, 34.0, 28.0],
                        theme.accent.primary,
                        true,
                    )?;
                    draw_arc_gauge(
                        &ctx,
                        D2D_POINT_2F { x: 220.0, y: 55.0 },
                        24.0,
                        5.0,
                        0.68,
                        theme.accent.ok,
                    )?;
                    draw_linear_meter(
                        &ctx,
                        D2D_RECT_F {
                            left: 20.0,
                            top: 90.0,
                            right: 160.0,
                            bottom: 98.0,
                        },
                        0.72,
                        theme.accent.secondary,
                    )?;
                    draw_vinyl_artwork(
                        &ctx,
                        D2D_POINT_2F { x: 295.0, y: 60.0 },
                        28.0,
                        None,
                        None,
                        theme.accent.primary,
                        0.6,
                    )?;
                    draw_smart_text(
                        &ctx,
                        "这是一段测试自动换行与省略号裁切的中文长文本示例，用来验证 DirectWrite 行为。",
                        D2D_RECT_F {
                            left: 20.0,
                            top: 112.0,
                            right: 220.0,
                            bottom: 152.0,
                        },
                        12.0,
                        false,
                        2,
                        ctx.ink(0.95),
                    )?;
                    ctx.push_action(
                        "demo.click",
                        D2D_RECT_F {
                            left: 20.0,
                            top: 112.0,
                            right: 120.0,
                            bottom: 140.0,
                        },
                    );
                    assert_eq!(ctx.take_actions().len(), 1);
                    Ok(())
                })
                .unwrap();
            assert!(pixels.as_chunks::<4>().0.iter().any(|p| p[3] > 0), "{mat}");
        }
    }
}
