use std::{f32::consts::TAU, time::Duration};

use lumi_core::{
    config::{DockBarConfig, DockEdge, DockEdgeHintColor, DockEdgeHintStyle},
    display::{Monitor, ScreenEdge, to_pixels},
    spring::SpringSolver,
};
use lumi_render::{device::Device, window::OverlayWindow};
use windows::{
    Win32::{
        Foundation::{HWND, POINT, RECT},
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct HintParams {
    pub style: DockEdgeHintStyle,
    pub color: DockEdgeHintColor,
    pub length: f32,
    pub thickness: f32,
    pub offset: f32,
    pub idle_opacity: f32,
}

impl HintParams {
    pub fn from_config(config: &DockBarConfig) -> Self {
        Self {
            style: config.edge_hint_style,
            color: config.edge_hint_color,
            length: config.edge_hint_length.clamp(40.0, 180.0),
            thickness: config.edge_hint_thickness.clamp(1.5, 8.0),
            offset: config.edge_hint_offset.clamp(0.0, 12.0),
            idle_opacity: config.edge_hint_idle_opacity.clamp(0.05, 0.80),
        }
    }
}

impl Default for HintParams {
    fn default() -> Self {
        let preset = DockEdgeHintStyle::default().preset();
        Self {
            style: DockEdgeHintStyle::default(),
            color: DockEdgeHintColor::default(),
            length: preset.length,
            thickness: preset.thickness,
            offset: preset.offset,
            idle_opacity: preset.idle_opacity,
        }
    }
}

#[derive(Clone, Copy)]
struct Palette {
    core: [u8; 3],
    glow: [u8; 3],
    accent: [u8; 3],
}

impl Palette {
    const fn for_color(color: DockEdgeHintColor) -> Self {
        match color {
            DockEdgeHintColor::White => Self {
                core: [255, 255, 255],
                glow: [226, 232, 240],
                accent: [186, 230, 253],
            },
            DockEdgeHintColor::Cyan => Self {
                core: [125, 211, 252],
                glow: [56, 189, 248],
                accent: [45, 212, 191],
            },
            DockEdgeHintColor::Amber => Self {
                core: [253, 224, 71],
                glow: [251, 191, 36],
                accent: [251, 146, 60],
            },
            DockEdgeHintColor::Prism => Self {
                core: [232, 121, 249],
                glow: [168, 85, 247],
                accent: [56, 189, 248],
            },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    pub bounds: RECT,
    pub proximity: RECT,
    pub trigger: RECT,
    edge: ScreenEdge,
    shared_seam: bool,
}

impl Placement {
    #[cfg(test)]
    pub fn for_dock(edge: DockEdge, dock: RECT, monitor: &Monitor) -> Option<Self> {
        Self::for_dock_with_length(
            edge,
            dock,
            monitor,
            DockEdgeHintStyle::default().preset().length,
        )
    }

    pub fn for_dock_with_length(
        edge: DockEdge,
        dock: RECT,
        monitor: &Monitor,
        hint_length_dip: f32,
    ) -> Option<Self> {
        let edge = match edge {
            DockEdge::Left => ScreenEdge::Left,
            DockEdge::Right => ScreenEdge::Right,
            DockEdge::Top => ScreenEdge::Top,
            DockEdge::Bottom => ScreenEdge::Bottom,
            DockEdge::Floating => return None,
        };
        let vertical = matches!(edge, ScreenEdge::Left | ScreenEdge::Right);
        let area = monitor.area;
        let (min, max, center) = if vertical {
            (
                area.top,
                area.bottom,
                dock.top + (dock.bottom - dock.top) / 2,
            )
        } else {
            (
                area.left,
                area.right,
                dock.left + (dock.right - dock.left) / 2,
            )
        };
        // 预留靠近拉伸（最高 1.3x）与光晕扩散边距，避免任意长度下被窗口裁剪。
        let window_span_dip = (hint_length_dip.clamp(40.0, 180.0) * 1.35 + 48.0).max(180.0);
        let length = to_pixels(window_span_dip, monitor.dpi).clamp(1, (max - min).max(1));
        let start = (center - length / 2).clamp(min, max - length);
        let end = start + length;
        let shared_seam = monitor
            .shared_seams
            .iter()
            .any(|seam| seam.edge == edge && seam.span.start < end && start < seam.span.end);
        let strip = |depth: f32| {
            let depth = to_pixels(depth, monitor.dpi).max(1);
            match edge {
                ScreenEdge::Left => RECT {
                    left: area.left,
                    right: (area.left + depth).min(area.right),
                    top: start,
                    bottom: end,
                },
                ScreenEdge::Right => RECT {
                    left: (area.right - depth).max(area.left),
                    right: area.right,
                    top: start,
                    bottom: end,
                },
                ScreenEdge::Top => RECT {
                    left: start,
                    right: end,
                    top: area.top,
                    bottom: (area.top + depth).min(area.bottom),
                },
                ScreenEdge::Bottom => RECT {
                    left: start,
                    right: end,
                    top: (area.bottom - depth).max(area.top),
                    bottom: area.bottom,
                },
            }
        };
        let taskbar_edge = match edge {
            ScreenEdge::Left => monitor.work.left > area.left,
            ScreenEdge::Right => monitor.work.right < area.right,
            ScreenEdge::Top => monitor.work.top > area.top,
            ScreenEdge::Bottom => monitor.work.bottom < area.bottom,
        };
        Some(Self {
            bounds: strip(44.0),
            proximity: strip(100.0),
            // 跨屏交界或系统任务栏所在边收紧触发带，避免划到任务栏按钮下部时误唤出 Dock。
            trigger: strip(if shared_seam || taskbar_edge { 3.0 } else { 8.0 }),
            edge,
            shared_seam,
        })
    }

    fn pointer_metrics(&self, point: Option<POINT>) -> (bool, f32, f32) {
        let Some(pt) = point else {
            return (false, 0.0, 0.5);
        };
        let in_prox = pt.x >= self.proximity.left
            && pt.x < self.proximity.right
            && pt.y >= self.proximity.top
            && pt.y < self.proximity.bottom;
        if !in_prox {
            return (false, 0.0, 0.5);
        }
        let (dist, depth, along, span) = match self.edge {
            ScreenEdge::Left => (
                (pt.x - self.proximity.left).max(0) as f32,
                (self.proximity.right - self.proximity.left).max(1) as f32,
                (pt.y - self.bounds.top) as f32,
                (self.bounds.bottom - self.bounds.top).max(1) as f32,
            ),
            ScreenEdge::Right => (
                (self.proximity.right - pt.x).max(0) as f32,
                (self.proximity.right - self.proximity.left).max(1) as f32,
                (pt.y - self.bounds.top) as f32,
                (self.bounds.bottom - self.bounds.top).max(1) as f32,
            ),
            ScreenEdge::Top => (
                (pt.y - self.proximity.top).max(0) as f32,
                (self.proximity.bottom - self.proximity.top).max(1) as f32,
                (pt.x - self.bounds.left) as f32,
                (self.bounds.right - self.bounds.left).max(1) as f32,
            ),
            ScreenEdge::Bottom => (
                (self.proximity.bottom - pt.y).max(0) as f32,
                (self.proximity.bottom - self.proximity.top).max(1) as f32,
                (pt.x - self.bounds.left) as f32,
                (self.bounds.right - self.bounds.left).max(1) as f32,
            ),
        };
        let raw = (1.0 - dist / depth).clamp(0.0, 1.0);
        // Smoothstep 缓动曲线：越靠近屏幕边缘反馈越细腻。
        let smooth = raw * raw * (3.0 - 2.0 * raw);
        let ratio = (along / span).clamp(0.0, 1.0);
        (true, smooth, ratio)
    }
}

pub(crate) struct EdgeHint {
    window: OverlayWindow,
    placement: Placement,
    approach: SpringSolver,
    coord: SpringSolver,
    params: HintParams,
    elapsed: Duration,
    tracking: bool,
    light: bool,
    capture: bool,
    dirty: bool,
}

impl EdgeHint {
    pub fn new(host: HWND, placement: Placement) -> Result<Self> {
        Ok(Self {
            window: OverlayWindow::new(host, placement.bounds)?,
            placement,
            approach: SpringSolver::new(0.0, 22.0, 0.002),
            coord: SpringSolver::new(0.5, 18.0, 0.002),
            params: HintParams::default(),
            elapsed: Duration::ZERO,
            tracking: false,
            light: false,
            capture: false,
            dirty: true,
        })
    }

    pub fn update(
        &mut self,
        placement: Placement,
        params: HintParams,
        pointer: Option<POINT>,
        light: bool,
        capture: bool,
    ) -> Result<()> {
        if self.placement.bounds != placement.bounds {
            self.window.set_bounds(placement.bounds)?;
        }
        if self.capture != capture {
            self.window.capture_excluded(capture)?;
            self.capture = capture;
        }
        self.dirty |= self.placement != placement || self.light != light || self.params != params;
        self.placement = placement;
        self.params = params;
        self.light = light;
        self.update_pointer(pointer);
        Ok(())
    }

    pub fn update_pointer(&mut self, pointer: Option<POINT>) {
        let (tracking, target_prox, target_ratio) = self.placement.pointer_metrics(pointer);
        if self.tracking != tracking {
            self.tracking = tracking;
            self.dirty = true;
        }
        self.approach.target(target_prox);
        self.coord.target(target_ratio);
    }

    pub fn animating(&self) -> bool {
        self.tracking
            || self.approach.is_active()
            || self.coord.is_active()
            || self.params.style == DockEdgeHintStyle::Aurora
    }

    pub fn advance(&mut self, elapsed: Duration) {
        if self.animating() {
            self.elapsed += elapsed;
            self.approach.advance(elapsed);
            self.coord.advance(elapsed);
            self.dirty = true;
        }
    }

    pub fn needs_draw(&self) -> bool {
        self.dirty
    }

    pub fn draw(&mut self, device: &Device) -> Result<()> {
        let p = self.approach.position().clamp(0.0, 1.0);
        let coord = self.coord.position().clamp(0.0, 1.0);
        let params = self.params;
        let palette = Palette::for_color(params.color);
        let auto_light = params.color == DockEdgeHintColor::White && self.light;

        let idle = params.idle_opacity.clamp(0.05, 0.80);
        let active_opacity = (idle + p * (0.96 - idle)).min(1.0);
        let seam_scale = if self.placement.shared_seam {
            0.78
        } else {
            1.0
        };
        let master_alpha = active_opacity * seam_scale;

        let color = |[r, g, b]: [u8; 3], alpha: f32| D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: (alpha * master_alpha).clamp(0.0, 1.0),
        };

        self.window.draw(device, |canvas, width, height| {
            let edge = self.placement.edge;
            let vertical = matches!(edge, ScreenEdge::Left | ScreenEdge::Right);
            let span = if vertical { height } else { width };
            let middle = span / 2.0;

            let point = |along: f32, depth: f32| match edge {
                ScreenEdge::Left => D2D_POINT_2F { x: depth, y: along },
                ScreenEdge::Right => D2D_POINT_2F {
                    x: width - depth,
                    y: along,
                },
                ScreenEdge::Top => D2D_POINT_2F { x: along, y: depth },
                ScreenEdge::Bottom => D2D_POINT_2F {
                    x: along,
                    y: height - depth,
                },
            };

            let shape = |center: f32, length: f32, inset: f32, depth: f32, radius: f32| {
                let a = point(center - length / 2.0, inset);
                let b = point(center + length / 2.0, inset + depth);
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: a.x.min(b.x),
                        top: a.y.min(b.y),
                        right: a.x.max(b.x),
                        bottom: a.y.max(b.y),
                    },
                    radiusX: radius,
                    radiusY: radius,
                }
            };

            let ellipse_radii = |along_r: f32, perp_r: f32| {
                if vertical {
                    (perp_r, along_r)
                } else {
                    (along_r, perp_r)
                }
            };

            let base_len = params.length;
            let base_thick = params.thickness;
            let base_offset = params.offset;

            match params.style {
                // 1. 液态棱镜胶囊：毛玻璃圆角胶囊 + 1px 镜面高光边 + 靠近拉长上浮
                DockEdgeHintStyle::Capsule => {
                    let inset = base_offset + p * 3.5;
                    let dyn_len = (base_len * (1.0 + p * 0.24)).min((span - 8.0).max(8.0));
                    let dyn_thick = base_thick * (1.0 + p * 0.14);

                    // 柔和外发光（模拟多层 box-shadow）
                    let outer_pad = 4.0 + p * 6.0;
                    canvas.solid_round_rect(
                        shape(
                            middle,
                            (dyn_len + outer_pad * 2.0).min(span),
                            (inset - outer_pad * 0.5).max(0.0),
                            dyn_thick + outer_pad,
                            (dyn_thick + outer_pad) / 2.0,
                        ),
                        color(palette.glow, 0.10 + p * 0.20),
                    )?;
                    let inner_pad = 1.8 + p * 2.6;
                    canvas.solid_round_rect(
                        shape(
                            middle,
                            (dyn_len + inner_pad * 2.0).min(span),
                            (inset - inner_pad * 0.5).max(0.0),
                            dyn_thick + inner_pad,
                            (dyn_thick + inner_pad) / 2.0,
                        ),
                        color(palette.glow, 0.15 + p * 0.28),
                    )?;

                    // 胶囊主体填充（自动冷白在浅色背景下切换为深岩灰磨砂）
                    let body = shape(middle, dyn_len, inset, dyn_thick, dyn_thick / 2.0);
                    let fill_rgb = if auto_light { [30, 41, 59] } else { palette.core };
                    let fill_alpha = if auto_light {
                        0.42 + p * 0.35
                    } else {
                        0.32 + p * 0.42
                    };
                    canvas.solid_round_rect(body, color(fill_rgb, fill_alpha))?;

                    // 1px 镜面高光描边
                    canvas.stroke_round_rect(body, color(palette.accent, 0.45 + p * 0.50), 1.0)?;

                    // 内顶高光细丝
                    let hi_len = (dyn_len - 4.0).max(4.0);
                    let hi_thick = (dyn_thick * 0.36).max(1.0);
                    canvas.solid_round_rect(
                        shape(
                            middle,
                            hi_len,
                            inset + dyn_thick * 0.52,
                            hi_thick,
                            hi_thick / 2.0,
                        ),
                        color([255, 255, 255], 0.55 + p * 0.35),
                    )
                }

                // 2. 极光微光带：无硬边羽化光带 + 3.6s 呼吸 + 光核随鼠标游走
                DockEdgeHintStyle::Aurora => {
                    let inset = base_offset;
                    let phase = self.elapsed.as_secs_f32().rem_euclid(3.6) / 3.6;
                    let breath = 0.92 + 0.26 * (0.5 - 0.5 * (phase * TAU).cos());

                    let band_len = (base_len * (1.0 + p * 0.30)).min((span - 4.0).max(8.0));
                    let thick = base_thick * (1.0 + p * 0.65);
                    let band_rgb = if auto_light { [71, 85, 105] } else { palette.core };
                    let glow_rgb = if auto_light { [100, 116, 139] } else { palette.glow };

                    let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: point(middle - band_len / 2.0, inset),
                        endPoint: point(middle + band_len / 2.0, inset),
                    };

                    // 多层羽化光带，模拟 CSS filter: blur(1.2 + p * 1.4)
                    let layers = [
                        (thick + 6.0 + p * 5.0, (0.18 + p * 0.14) * breath, glow_rgb),
                        (thick + 2.6 + p * 2.4, (0.36 + p * 0.22) * breath, band_rgb),
                        (thick, ((0.55 + p * 0.45) * breath).min(1.0), band_rgb),
                    ];
                    for (layer_thick, alpha, rgb) in layers {
                        let layer_inset = (inset + (thick - layer_thick) * 0.5).max(0.0);
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: color(rgb, 0.0),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 0.5,
                                color: color(rgb, alpha),
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: color(rgb, 0.0),
                            },
                        ];
                        canvas.linear_round_rect(
                            shape(middle, band_len, layer_inset, layer_thick, layer_thick / 2.0),
                            direction,
                            &stops,
                        )?;
                    }

                    // 鼠标跟随光核
                    let track_offset = (coord - 0.5) * band_len * 0.75;
                    let core_center = point(middle + track_offset, inset + thick * 0.5);
                    let core_along_r = (28.0 + p * 36.0) * 0.5;
                    let core_perp_r = (thick * 3.2) * 0.5;
                    let (rx, ry) = ellipse_radii(core_along_r, core_perp_r);
                    canvas.radial_ellipse(
                        core_center,
                        rx,
                        ry,
                        color(band_rgb, ((0.40 + p * 0.60) * breath).min(1.0)),
                        color(palette.accent, 0.0),
                    )
                }

                // 3. 呼吸光点阵：5 颗渐变微光点 + 靠近舒展间距并浮现连晕
                DockEdgeHintStyle::Dots => {
                    let inset = base_offset + p * 2.5;
                    let scales = [0.58_f32, 0.78, 1.0, 0.78, 0.58];
                    let opacities = [0.42_f32, 0.72, 1.0, 0.72, 0.42];
                    let dot_rgb = if auto_light { [30, 41, 59] } else { palette.core };

                    // 靠近时点阵间浮现柔和连晕
                    if p > 0.01 {
                        let halo_span = (base_len * (1.0 + p * 0.25)).min((span - 4.0).max(8.0));
                        let (rx, ry) = ellipse_radii(halo_span * 0.5, base_thick * 1.1 + 2.0);
                        canvas.radial_ellipse(
                            point(middle, inset + base_thick * 0.5),
                            rx,
                            ry,
                            color(palette.glow, p * 0.35),
                            color(palette.glow, 0.0),
                        )?;
                    }

                    let gap = ((base_len - base_thick * 5.0) / 5.0).max(4.0) * (1.0 + p * 0.45);
                    let sizes = scales.map(|s| base_thick * s * (1.0 + p * 0.22));
                    let total_span = sizes.iter().sum::<f32>() + gap * 4.0;
                    let scale_fit = if total_span > span - 8.0 {
                        (span - 8.0).max(8.0) / total_span
                    } else {
                        1.0
                    };
                    let mut cursor_along = middle - (total_span * scale_fit) * 0.5;
                    let center_depth = inset + base_thick * (1.0 + p * 0.22) * 0.5;

                    for (size, base_op) in sizes.into_iter().zip(opacities) {
                        let d = size * scale_fit;
                        let dot_center = cursor_along + d * 0.5;
                        cursor_along += d + gap * scale_fit;

                        // 单点柔和光晕
                        let glow_r = d * 0.5 + 2.2 + p * 3.8;
                        canvas.radial_ellipse(
                            point(dot_center, center_depth),
                            glow_r,
                            glow_r,
                            color(palette.glow, 0.25 + p * 0.55),
                            color(palette.glow, 0.0),
                        )?;

                        // 光点核心
                        canvas.solid_round_rect(
                            shape(dot_center, d, center_depth - d * 0.5, d, d * 0.5),
                            color(dot_rgb, (base_op + p * 0.28).min(1.0)),
                        )?;
                    }
                    Ok(())
                }

                // 4. 月牙磁吸耳翼：贴边半弧，靠近时如磁吸抽屉向内探头
                DockEdgeHintStyle::Crescent => {
                    let inset = base_offset;
                    let dyn_len = (base_len * (1.0 + p * 0.16)).min((span - 8.0).max(8.0));
                    let dyn_thick = base_thick + p * 5.5;
                    let radius = dyn_thick.min(dyn_len * 0.5);

                    // 裁剪至 inset 内侧，保证贴边一侧平整、内侧呈完整半月弧形
                    let clip_rect = match edge {
                        ScreenEdge::Left => D2D_RECT_F {
                            left: inset,
                            top: 0.0,
                            right: width,
                            bottom: height,
                        },
                        ScreenEdge::Right => D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: (width - inset).max(0.0),
                            bottom: height,
                        },
                        ScreenEdge::Top => D2D_RECT_F {
                            left: 0.0,
                            top: inset,
                            right: width,
                            bottom: height,
                        },
                        ScreenEdge::Bottom => D2D_RECT_F {
                            left: 0.0,
                            top: 0.0,
                            right: width,
                            bottom: (height - inset).max(0.0),
                        },
                    };

                    canvas.with_clip(clip_rect, || {
                        let extend = radius;
                        // 外柔和光晕
                        let glow_pad = 3.5 + p * 4.5;
                        canvas.solid_round_rect(
                            shape(
                                middle,
                                (dyn_len + glow_pad * 2.0).min(span),
                                inset - extend,
                                dyn_thick + extend + glow_pad,
                                (radius + glow_pad).min((dyn_len + glow_pad * 2.0) * 0.5),
                            ),
                            color(palette.glow, 0.12 + p * 0.35),
                        )?;

                        // 半月主体
                        let body = shape(middle, dyn_len, inset - extend, dyn_thick + extend, radius);
                        let fill_rgb = if auto_light { [15, 23, 42] } else { palette.core };
                        let fill_alpha = if auto_light {
                            0.28 + p * 0.32
                        } else {
                            0.24 + p * 0.36
                        };
                        canvas.solid_round_rect(body, color(fill_rgb, fill_alpha))?;
                        canvas.stroke_round_rect(body, color(palette.core, 0.35 + p * 0.40), 1.0)
                    })
                }

                // 5. 棱镜流光针：极细渐隐光针 + 镜面高光核心沿针体追踪鼠标
                DockEdgeHintStyle::Needle => {
                    let inset = base_offset + p * 2.0;
                    let span_len = (base_len * (1.0 + p * 0.18)).min((span - 4.0).max(8.0));
                    let thick = base_thick.max(1.5);
                    let line_rgb = if auto_light { [51, 65, 85] } else { palette.core };

                    let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: point(middle - span_len / 2.0, inset),
                        endPoint: point(middle + span_len / 2.0, inset),
                    };
                    let base_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: color(line_rgb, 0.0),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.5,
                            color: color(line_rgb, 0.60 + p * 0.35),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: color(line_rgb, 0.0),
                        },
                    ];
                    canvas.linear_round_rect(
                        shape(middle, span_len, inset, thick, thick * 0.5),
                        direction,
                        &base_stops,
                    )?;

                    // 沿针体追踪的镜面高光核心与光晕
                    let track_offset = (coord - 0.5) * span_len * 0.70;
                    let glint_center = middle + track_offset;
                    let glint_len = (22.0 + p * 26.0).min(span_len);
                    let glint_thick = thick + 1.5;

                    let (rx, ry) = ellipse_radii(glint_len * 0.55, glint_thick * 1.4 + p * 2.5);
                    canvas.radial_ellipse(
                        point(glint_center, inset + thick * 0.5),
                        rx,
                        ry,
                        color(palette.glow, 0.30 + p * 0.65),
                        color(palette.glow, 0.0),
                    )?;

                    let glint_dir = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: point(glint_center - glint_len * 0.5, inset),
                        endPoint: point(glint_center + glint_len * 0.5, inset),
                    };
                    let glint_stops = [
                        D2D1_GRADIENT_STOP {
                            position: 0.0,
                            color: color([255, 255, 255], 0.0),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 0.5,
                            color: color([255, 255, 255], 0.40 + p * 0.60),
                        },
                        D2D1_GRADIENT_STOP {
                            position: 1.0,
                            color: color([255, 255, 255], 0.0),
                        },
                    ];
                    canvas.linear_round_rect(
                        shape(
                            glint_center,
                            glint_len,
                            (inset - (glint_thick - thick) * 0.5).max(0.0),
                            glint_thick,
                            glint_thick * 0.5,
                        ),
                        glint_dir,
                        &glint_stops,
                    )
                }

                // 6. 自适应反色细轨：双对比微描边哑光细轨，黑白背景通吃
                DockEdgeHintStyle::Hairline => {
                    let inset = base_offset + p * 3.5;
                    let dyn_len = (base_len * (1.0 + p * 0.20)).min((span - 8.0).max(8.0));
                    let dyn_thick = base_thick * (1.0 + p * 0.12);

                    // 柔和深色投影
                    let shadow_pad = 2.0 + p * 3.0;
                    canvas.solid_round_rect(
                        shape(
                            middle,
                            (dyn_len + shadow_pad * 2.0).min(span),
                            (inset - shadow_pad * 0.5).max(0.0),
                            dyn_thick + shadow_pad,
                            (dyn_thick + shadow_pad) * 0.5,
                        ),
                        color([0, 0, 0], 0.18 + p * 0.22),
                    )?;

                    // 高对比浅色核心
                    let core_rect = shape(middle, dyn_len, inset, dyn_thick, dyn_thick * 0.5);
                    canvas.solid_round_rect(core_rect, color(palette.core, 0.78 + p * 0.22))?;

                    // 1px 克制深色外轮廓，确保纯白背景下依然清晰
                    let stroke_rect = shape(
                        middle,
                        dyn_len + 1.0,
                        (inset - 0.5).max(0.0),
                        dyn_thick + 1.0,
                        (dyn_thick + 1.0) * 0.5,
                    );
                    canvas.stroke_round_rect(stroke_rect, color([0, 0, 0], 0.26 + p * 0.12), 1.0)
                }
            }
        })?;
        self.window.set_visible(true);
        self.dirty = false;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_core::display::SharedSeam;

    #[test]
    fn hints_follow_the_dock_axis_and_narrow_the_shared_seam_trigger() {
        let area = RECT {
            left: -1200,
            top: -200,
            right: 0,
            bottom: 800,
        };
        let monitor = Monitor {
            handle: Default::default(),
            area,
            work: area,
            dpi: 144,
            primary: false,
            name: "DISPLAY2".into(),
            physical_displays: Vec::new(),
            shared_seams: vec![SharedSeam {
                edge: ScreenEdge::Right,
                span: 0..600,
            }],
        };
        let dock = RECT {
            left: -100,
            top: 20,
            right: -10,
            bottom: 220,
        };
        let seam = Placement::for_dock(DockEdge::Right, dock, &monitor).unwrap();
        let external = Placement::for_dock(DockEdge::Left, dock, &monitor).unwrap();
        assert!(seam.shared_seam);
        assert!(!external.shared_seam);
        assert_eq!(seam.bounds.right, 0);
        assert_eq!(external.bounds.left, -1200);
        assert!(
            seam.trigger.right - seam.trigger.left < external.trigger.right - external.trigger.left
        );
        assert_eq!(
            external.trigger.right - external.trigger.left,
            to_pixels(8.0, monitor.dpi)
        );
        assert!(external.proximity.right > external.trigger.right);
        assert!(seam.proximity.left < seam.bounds.left);
        assert_eq!(seam.proximity.right, 0);
        let bottom = Placement::for_dock(DockEdge::Bottom, dock, &monitor).unwrap();
        assert_eq!(bottom.bounds.bottom, area.bottom);
        assert_eq!(
            bottom.trigger.bottom - bottom.trigger.top,
            to_pixels(8.0, monitor.dpi)
        );
        let mut monitor_with_taskbar = monitor.clone();
        monitor_with_taskbar.work.bottom -= 48;
        let bottom_taskbar =
            Placement::for_dock(DockEdge::Bottom, dock, &monitor_with_taskbar).unwrap();
        assert_eq!(
            bottom_taskbar.trigger.bottom - bottom_taskbar.trigger.top,
            to_pixels(3.0, monitor.dpi)
        );
        assert!(
            bottom.bounds.right - bottom.bounds.left > bottom.bounds.bottom - bottom.bounds.top
        );
        assert!(bottom.bounds.left >= area.left && bottom.bounds.right <= area.right);
        assert!(Placement::for_dock(DockEdge::Floating, dock, &monitor).is_none());
    }

    #[test]
    fn pointer_metrics_compute_smooth_proximity_and_axis_ratio() {
        let area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        let monitor = Monitor {
            handle: Default::default(),
            area,
            work: area,
            dpi: 96,
            primary: true,
            name: "DISPLAY1".into(),
            physical_displays: Vec::new(),
            shared_seams: Vec::new(),
        };
        let dock = RECT {
            left: 760,
            top: 1000,
            right: 1160,
            bottom: 1070,
        };
        let placement = Placement::for_dock_with_length(DockEdge::Bottom, dock, &monitor, 148.0)
            .unwrap();
        assert_eq!(placement.pointer_metrics(None), (false, 0.0, 0.5));
        let (inside, prox_mid, ratio_mid) = placement.pointer_metrics(Some(POINT {
            x: (placement.bounds.left + placement.bounds.right) / 2,
            y: 1030,
        }));
        assert!(inside);
        assert!((prox_mid - 0.5).abs() < 0.02);
        assert!((ratio_mid - 0.5).abs() < 0.02);
        let (inside_edge, prox_edge, _) = placement.pointer_metrics(Some(POINT {
            x: placement.bounds.left,
            y: 1079,
        }));
        assert!(inside_edge);
        assert!(prox_edge > 0.99);
    }
}
