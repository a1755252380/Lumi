use std::{f32::consts::TAU, time::Duration};

use lumi_core::{
    config::{DockEdge, DockEdgeHintStyle},
    display::{Monitor, ScreenEdge, to_pixels},
    spring::SpringSolver,
};
use lumi_render::{device::Device, window::OverlayWindow};
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        Graphics::Direct2D::{
            Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT,
        },
    },
    core::Result,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Placement {
    pub bounds: RECT,
    pub proximity: RECT,
    pub trigger: RECT,
    edge: ScreenEdge,
    shared_seam: bool,
}

impl Placement {
    pub fn for_dock(edge: DockEdge, dock: RECT, monitor: &Monitor) -> Option<Self> {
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
        let length = to_pixels(180.0, monitor.dpi).clamp(1, (max - min).max(1));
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
        Some(Self {
            bounds: strip(26.0),
            proximity: strip(48.0),
            trigger: strip(if shared_seam { 3.0 } else { 8.0 }),
            edge,
            shared_seam,
        })
    }
}

pub(crate) struct EdgeHint {
    window: OverlayWindow,
    placement: Placement,
    approach: SpringSolver,
    style: DockEdgeHintStyle,
    colors: Vec<[u8; 3]>,
    elapsed: Duration,
    light: bool,
    capture: bool,
    dirty: bool,
}

impl EdgeHint {
    pub fn new(host: HWND, placement: Placement) -> Result<Self> {
        Ok(Self {
            window: OverlayWindow::new(host, placement.bounds)?,
            placement,
            approach: SpringSolver::new(0.0, 28.0, 0.002),
            style: DockEdgeHintStyle::default(),
            colors: Vec::new(),
            elapsed: Duration::ZERO,
            light: false,
            capture: false,
            dirty: true,
        })
    }

    pub fn update(
        &mut self,
        placement: Placement,
        style: DockEdgeHintStyle,
        near: bool,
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
        self.dirty |= self.placement != placement || self.light != light || self.style != style;
        self.placement = placement;
        self.style = style;
        self.light = light;
        self.approach.target(if near { 1.0 } else { 0.0 });
        Ok(())
    }

    pub fn set_colors(&mut self, colors: Vec<[u8; 3]>) {
        if self.colors != colors {
            self.colors = colors;
            self.dirty = true;
        }
    }

    pub fn animating(&self) -> bool {
        self.approach.is_active() || self.style == DockEdgeHintStyle::Pill
    }

    pub fn advance(&mut self, elapsed: Duration) {
        if self.animating() {
            self.elapsed += elapsed;
            self.approach.advance(elapsed);
            self.dirty = true;
        }
    }

    pub fn needs_draw(&self) -> bool {
        self.dirty
    }

    pub fn draw(&mut self, device: &Device) -> Result<()> {
        let near = self.approach.position().clamp(0.0, 1.0);
        let tint = if self.light {
            [21, 96, 174]
        } else {
            [56, 189, 248]
        };
        let opacity = if self.placement.shared_seam {
            0.78
        } else {
            1.0
        };
        let color = |[r, g, b]: [u8; 3], alpha| D2D1_COLOR_F {
            r: f32::from(r) / 255.0,
            g: f32::from(g) / 255.0,
            b: f32::from(b) / 255.0,
            a: alpha * opacity,
        };
        self.window.draw(device, |canvas, width, height| {
            let edge = self.placement.edge;
            let vertical = matches!(edge, ScreenEdge::Left | ScreenEdge::Right);
            let span = if vertical { height } else { width };
            let point = |along, depth| match edge {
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
            let middle = span / 2.0;
            let backdrop = if self.light { [255; 3] } else { [15, 23, 42] };
            match self.style {
                DockEdgeHintStyle::Pill => {
                    let phase = self.elapsed.as_secs_f32().rem_euclid(3.2) / 3.2;
                    let breath = 0.89 - 0.11 * (phase * TAU).cos();
                    let length = (68.0 + near * 28.0).min(span);
                    let depth = 4.5 + near * 1.5;
                    canvas.solid_round_rect(
                        shape(middle, length + 8.0, 0.5, depth + 6.5, (depth + 6.5) / 2.0),
                        color(backdrop, 0.42 + near * 0.18),
                    )?;
                    canvas.solid_round_rect(
                        shape(middle, length + 4.0, 1.0, depth + 4.5, (depth + 4.5) / 2.0),
                        color(tint, 0.34 + near * 0.28),
                    )?;
                    canvas.solid_round_rect(
                        shape(middle, length, 3.0 + near, depth, depth / 2.0),
                        color(tint, breath + (1.0 - breath) * near),
                    )?;
                    canvas.solid_round_rect(
                        shape(middle, (length - 8.0).max(8.0), 3.6 + near, (depth * 0.42).max(1.2), 1.2),
                        color([255; 3], 0.55 + near * 0.25),
                    )
                }
                DockEdgeHintStyle::Glow => {
                    let length = (116.0 + near * 40.0).min(span);
                    let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: point(middle - length / 2.0, 0.0),
                        endPoint: point(middle + length / 2.0, 0.0),
                    };
                    for (depth, alpha) in [(18.0, 0.24), (8.0, 0.45), (2.5, 0.92)] {
                        let stops = [(0.0, 0.0), (0.5, (alpha * (1.0 + near * 0.35)).min(1.0)), (1.0, 0.0)]
                            .map(|(position, alpha)| D2D1_GRADIENT_STOP {
                                position,
                                color: color(tint, alpha),
                            });
                        canvas.linear_round_rect(
                            shape(middle, length, 0.0, depth, depth / 2.0),
                            direction,
                            &stops,
                        )?;
                    }
                    Ok(())
                }
                DockEdgeHintStyle::Notch => {
                    let length = (56.0 + near * 12.0).min(span);
                    let depth = 10.0 + near * 4.0;
                    let body = shape(middle, length, -8.0, depth + 8.0, 8.0);
                    let fill = if self.light { [255; 3] } else { [22, 30, 44] };
                    canvas.solid_round_rect(body, color(fill, 0.90))?;
                    canvas.stroke_round_rect(body, color(tint, 0.68), 1.25)?;
                    for offset in [-7.5, 0.0, 7.5] {
                        canvas.solid_round_rect(
                            shape(middle + offset, 3.2, depth / 2.0 - 1.6, 3.2, 1.6),
                            color(tint, 0.95),
                        )?;
                    }
                    Ok(())
                }
                DockEdgeHintStyle::Dots => {
                    let colors = if self.colors.is_empty() {
                        std::slice::from_ref(&tint)
                    } else {
                        &self.colors
                    };
                    let count = colors.len().min((span / 14.0).floor().max(1.0) as usize);
                    let size = 5.0 + near * 1.8;
                    let step = size + 6.5 + near * 2.0;
                    let total = (count - 1) as f32 * step + size + 10.0;
                    canvas.solid_round_rect(
                        shape(middle, total.min(span), 1.5, size + 6.0, (size + 6.0) / 2.0),
                        color(backdrop, 0.46 + near * 0.16),
                    )?;
                    let start = middle - (count - 1) as f32 * step / 2.0;
                    for (index, &rgb) in colors.iter().take(count).enumerate() {
                        let center = start + index as f32 * step;
                        canvas.solid_round_rect(
                            shape(center, size + 3.5, 2.5, size + 3.5, (size + 3.5) / 2.0),
                            color(rgb, 0.42),
                        )?;
                        canvas.solid_round_rect(
                            shape(center, size, 4.2, size, size / 2.0),
                            color(rgb, 0.95 + near * 0.05),
                        )?;
                    }
                    Ok(())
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
        assert_eq!(external.trigger.right - external.trigger.left, to_pixels(8.0, monitor.dpi));
        assert!(external.proximity.right > external.trigger.right);
        assert!(seam.proximity.left < seam.bounds.left);
        assert_eq!(seam.proximity.right, 0);
        let bottom = Placement::for_dock(DockEdge::Bottom, dock, &monitor).unwrap();
        assert_eq!(bottom.bounds.bottom, area.bottom);
        assert!(
            bottom.bounds.right - bottom.bounds.left > bottom.bounds.bottom - bottom.bounds.top
        );
        assert!(bottom.bounds.left >= area.left && bottom.bounds.right <= area.right);
        assert!(Placement::for_dock(DockEdge::Floating, dock, &monitor).is_none());
    }
}
