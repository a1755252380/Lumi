use std::time::Duration;

use lumi_core::{
    config::{
        DockBarConfig, DockContainerConfig, DockEdge, DockItemConfig, DockMaterial, DockWidgetKind,
    },
    spring::{JellySpring, Spring2D, SpringSolver},
};
use lumi_render::canvas::Canvas;
use windows::{
    Win32::Graphics::{
        Direct2D::Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
        Direct2D::{D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_ROUNDED_RECT},
    },
    core::{Interface, Result},
};

use crate::{
    icons::Icons,
    magnification::{cosine_scale, grid_scale, viewport_scale},
    shell::{self, AppIdentity, RunningWindow},
    widgets::Widgets,
};

const INSET: f32 = 8.0;
const PRISM_GROUP_PADDING: f32 = 22.0;
const GAP: f32 = 8.0;
const LABEL_HEIGHT: f32 = 16.0;
// The widest shadow extends 16 + 10.5 DIPs below its capsule.
pub(crate) const SHADOW_PAD: f32 = 28.0;
const NAME_HEIGHT: f32 = LABEL_HEIGHT + GAP;
const NAME_GAP: f32 = 12.0;
const NAME_FONT: f32 = LABEL_HEIGHT * 0.75;
const NAME_MAX_CHARS: usize = 8;
pub(crate) const NAME_SPACE: f32 = NAME_FONT * 16.0 + 2.0 * INSET + NAME_GAP;
/// 水平 Dock 悬停名称在垂直方向所需的最小透明预留边距（覆盖图标抬升/弹跳 + 间距 + 胶囊高度）。
pub(crate) const NAME_VERTICAL_SPACE: f32 = NAME_HEIGHT + NAME_GAP + 16.0;
const INDICATOR_INK: [u8; 3] = [15, 23, 42];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ResizeEdges {
    pub x: i32,
    pub y: i32,
}

pub(crate) fn rect(left: f32, top: f32, right: f32, bottom: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

fn rounded(rect: D2D_RECT_F, radius: f32) -> D2D1_ROUNDED_RECT {
    let radius = radius
        .min((rect.right - rect.left).min(rect.bottom - rect.top) / 2.0)
        .max(0.0);
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius,
        radiusY: radius,
    }
}

pub(crate) fn contains(r: D2D_RECT_F, x: f32, y: f32) -> bool {
    (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
}

fn color(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    let [r, g, b] = rgb.map(|channel| f32::from(channel) / 255.0);
    D2D1_COLOR_F { r, g, b, a }
}

fn gradient<const N: usize>(
    canvas: &Canvas,
    shape: D2D1_ROUNDED_RECT,
    stops: &[(f32, D2D1_COLOR_F); N],
) -> Result<()> {
    let bounds = shape.rect;
    let stops = stops.map(|(position, color)| D2D1_GRADIENT_STOP { position, color });
    canvas.linear_round_rect(
        shape,
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F {
                x: bounds.left,
                y: bounds.top,
            },
            endPoint: D2D_POINT_2F {
                x: bounds.left,
                y: bounds.bottom,
            },
        },
        &stops,
    )
}

fn inset(rect: D2D_RECT_F, amount: f32) -> D2D_RECT_F {
    self::rect(
        rect.left + amount,
        rect.top + amount,
        rect.right - amount,
        rect.bottom - amount,
    )
}

fn center(bounds: D2D_RECT_F) -> [f32; 2] {
    [
        (bounds.left + bounds.right) / 2.0,
        (bounds.top + bounds.bottom) / 2.0,
    ]
}

fn translated(bounds: D2D_RECT_F, [x, y]: [f32; 2]) -> D2D_RECT_F {
    rect(
        bounds.left + x,
        bounds.top + y,
        bounds.right + x,
        bounds.bottom + y,
    )
}

fn draw_shadow(canvas: &Canvas, capsule: D2D1_ROUNDED_RECT, fit: f32) -> Result<()> {
    for (spread, offset, alpha) in [
        (16.0, 10.5, 0.015),
        (12.5, 8.0, 0.028),
        (9.0, 5.5, 0.045),
        (6.0, 3.5, 0.068),
        (3.5, 2.0, 0.095),
        (1.5, 1.0, 0.13),
    ] {
        let mut bounds = inset(capsule.rect, -spread * fit);
        bounds.top += offset * fit;
        bounds.bottom += offset * fit;
        canvas.solid_round_rect(
            rounded(bounds, capsule.radiusX + spread * fit),
            color([0; 3], alpha),
        )?;
    }
    Ok(())
}

fn draw_apple_glass(
    canvas: &Canvas,
    capsule: D2D1_ROUNDED_RECT,
    style: &DockContainerConfig,
    light: bool,
    real_blur: bool,
    refraction: bool,
) -> Result<()> {
    let strength = 0.78 + 0.22 * style.glass;
    // 启用真·实时背景毛玻璃时，降低前景着色不透明度，让底层实时模糊透出。
    let blur_atten = if real_blur { 0.56 } else { 1.0 };
    let opacity = |base: f32| {
        let alpha = base * strength * blur_atten;
        alpha + (1.0 - alpha) * style.opacity
    };
    if light {
        gradient(
            canvas,
            capsule,
            &[
                (0.0, color([252, 253, 255], opacity(0.38))),
                (1.0, color([238, 242, 249], opacity(0.28))),
            ],
        )?;
    } else {
        gradient(
            canvas,
            capsule,
            &[
                (0.0, color([42, 48, 58], opacity(0.56))),
                (0.5, color([30, 35, 44], opacity(0.48))),
                (1.0, color([22, 26, 34], opacity(0.54))),
            ],
        )?;
    }
    let inner = rounded(inset(capsule.rect, 0.75), (capsule.radiusX - 0.75).max(0.0));
    gradient(
        canvas,
        inner,
        &[
            (0.0, color([255; 3], if refraction { 0.24 } else { 0.12 })),
            (0.24, color([255; 3], 0.0)),
            (1.0, color([255; 3], 0.0)),
        ],
    )?;
    if refraction && style.border > 0.0 {
        // Liquid Glass 边缘光学折射描边：顶边纯白高光，底边柔青色散反光。
        let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F { x: inner.rect.left, y: inner.rect.top },
            endPoint: D2D_POINT_2F { x: inner.rect.right, y: inner.rect.bottom },
        };
        let border_alpha = style.border.min(1.0);
        let rim = if light {
            [
                D2D1_GRADIENT_STOP { position: 0.0, color: color([255; 3], 0.78 * border_alpha) },
                D2D1_GRADIENT_STOP { position: 0.5, color: color([226, 232, 240], 0.22 * border_alpha) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color([125, 211, 252], 0.36 * border_alpha) },
            ]
        } else {
            [
                D2D1_GRADIENT_STOP { position: 0.0, color: color([255; 3], 0.42 * border_alpha) },
                D2D1_GRADIENT_STOP { position: 0.48, color: color([255; 3], 0.08 * border_alpha) },
                D2D1_GRADIENT_STOP { position: 1.0, color: color([56, 189, 248], 0.26 * border_alpha) },
            ]
        };
        canvas.stroke_linear_round_rect(inner, direction, &rim, 1.0)?;
    } else if style.border > 0.0 {
        canvas.stroke_round_rect(inner, color([255; 3], 0.09 * style.border.min(1.0)), 0.75)?;
    }
    Ok(())
}

pub(crate) fn magnification(distance: f32, radius: f32, maximum: f32) -> f32 {
    let t = (distance.abs() / radius).clamp(0.0, 1.0);
    1.0 + (maximum - 1.0) * (1.0 - t * t)
}

pub(crate) struct Item {
    pub config: DockItemConfig,
    pub identity: Option<AppIdentity>,
    name: Option<String>,
    base_width: f32,
    base_center: f32,
    spring: SpringSolver,
    slide: Spring2D,
    focus: SpringSolver,
    bounce: JellySpring,
    pub bounds: D2D_RECT_F,
}

impl Item {
    fn new(config: DockItemConfig, icon: f32, vertical: bool) -> Self {
        let (identity, name) = match &config {
            DockItemConfig::App { target, label, .. } => (
                Some(AppIdentity::new(target)),
                Some(shell::app_label(target, label)),
            ),
            _ => (None, None),
        };
        Self {
            base_width: Self::width(&config, icon, vertical),
            config,
            identity,
            name,
            base_center: 0.0,
            spring: SpringSolver::new(1.0, 24.0, 0.002),
            slide: [SpringSolver::new(0.0, 26.0, 0.08); 2],
            focus: SpringSolver::new(0.0, 31.0, 0.002),
            bounce: JellySpring::new(0.0, 24.0, 0.62, 0.04),
            bounds: D2D_RECT_F::default(),
        }
    }

    fn width(config: &DockItemConfig, icon: f32, vertical: bool) -> f32 {
        match config {
            DockItemConfig::Widget { kind, .. } if !vertical => match kind {
                DockWidgetKind::MiniAudio => 124.0_f32.max(icon),
                DockWidgetKind::MiniSpectrum => 72.0_f32.max(icon),
                DockWidgetKind::SystemPerf => 192.0_f32.max(icon),
                DockWidgetKind::FolderStack => icon,
            },
            _ => icon,
        }
    }

    fn is_icon(&self) -> bool {
        matches!(
            self.config,
            DockItemConfig::App { .. }
                | DockItemConfig::Widget {
                    kind: DockWidgetKind::FolderStack,
                    ..
                }
        )
    }

    pub fn running<'a>(&self, windows: &'a [RunningWindow]) -> Option<&'a RunningWindow> {
        let identity = self.identity.as_ref()?;
        // EnumWindows 按 Z 序返回，多个非活动窗口优先最近使用的一个。
        windows.iter().find(|window| window.active && identity.matches(window))
            .or_else(|| windows.iter().find(|window| identity.matches(window)))
    }

    fn slide_bounds(&self) -> D2D_RECT_F {
        translated(self.bounds, self.slide.map(|axis| axis.position()))
    }

    fn slide_from(&mut self, from: [f32; 2]) {
        for (axis, (start, end)) in self
            .slide
            .iter_mut()
            .zip(from.into_iter().zip(center(self.bounds)))
        {
            axis.snap(start - end);
            axis.target(0.0);
        }
    }

    fn visual_bounds(&self, edge: DockEdge, fit: f32) -> D2D_RECT_F {
        let focus = self.focus.position().clamp(0.0, 1.0);
        let lift = (5.0 * focus + self.bounce.position()) * fit;
        let offset = match edge {
            DockEdge::Top => [0.0, lift],
            DockEdge::Left => [lift, 0.0],
            DockEdge::Right => [-lift, 0.0],
            _ => [0.0, -lift],
        };
        inset(translated(self.slide_bounds(), offset), -1.5 * focus * fit)
    }
}

pub(crate) struct DockContainer {
    pub style: DockContainerConfig,
    pub items: Vec<Item>,
    pub bounds: D2D_RECT_F,
}

impl DockContainer {
    fn effective_slots(&self) -> usize {
        (self.style.slot_count.unwrap_or(0) as usize)
            .max(self.items.len())
            .max(1)
    }

    fn group_break(&self, edge: DockEdge) -> Option<usize> {
        (self.items.len() > 1 && !self.fixed_grid(edge))
            .then(|| self.items.len().div_ceil(2))
    }

    fn grid(&self) -> bool {
        self.style.columns.is_some() || self.style.rows > 1
    }

    pub fn dimensions(&self, edge: DockEdge) -> [usize; 2] {
        if !self.grid() {
            let slots = self.effective_slots();
            return if is_vertical(edge) {
                [1, slots]
            } else {
                [slots, 1]
            };
        }
        let count = self.items.len().max(1);
        let rows = self.style.rows.max(1) as usize;
        let cols = self
            .style
            .columns
            .or(self.style.slot_count)
            .map_or_else(|| count.div_ceil(rows), |cols| cols as usize);
        let rows = rows.max(count.div_ceil(cols).min(12));
        [cols.max(count.div_ceil(rows)), rows]
    }

    fn fixed_grid(&self, edge: DockEdge) -> bool {
        self.grid() && (is_vertical(edge) || self.dimensions(edge)[1] > 1)
    }

    fn grid_size(&self, icon: f32, edge: DockEdge, label_extra: f32) -> [f32; 2] {
        let step_x = icon + self.style.spacing;
        let step_y = icon + label_extra + self.style.spacing;
        let [cols, rows] = self.dimensions(DockEdge::Bottom);
        let [x, y] = cell_insets(edge);
        [
            cols as f32 * step_x - self.style.spacing + 2.0 * x,
            rows as f32 * step_y - self.style.spacing + 2.0 * y,
        ]
    }

    fn reserved_length(&self, icon: f32, edge: DockEdge) -> f32 {
        let slots = if self.grid() {
            self.dimensions(edge)[0]
        } else {
            self.effective_slots()
        };
        let free = slots - self.items.len();
        let gaps = free.saturating_sub(usize::from(self.items.is_empty()));
        free as f32 * icon + gaps as f32 * self.style.spacing
    }
}

pub(crate) struct DockLayout {
    pub containers: Vec<DockContainer>,
    edge: DockEdge,
    icon: f32,
    maximum: f32,
    show_labels: bool,
    major: f32,
    cross: f32,
    base_major: f32,
    fit: f32,
    has_linear_icons: bool,
    hover_axis: Option<f32>,
    hover_strength: SpringSolver,
    hover_moved: bool,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Insertion {
    pub container: usize,
    pub index: usize,
    marker: D2D_RECT_F,
}

#[derive(Clone, Copy)]
pub(crate) struct ItemPosition {
    pub item: (usize, usize),
    pub center: [f32; 2],
}

const RESIZE_ZONE: f32 = 8.0;

impl DockLayout {
    pub fn new(config: &DockBarConfig, max_size: [f32; 2]) -> Self {
        let vertical = is_vertical(config.edge);
        let containers = config
            .containers
            .iter()
            .cloned()
            .map(|style| {
                let items = style
                    .items
                    .iter()
                    .cloned()
                    .map(|item| Item::new(item, config.icon_size, vertical))
                    .collect();
                DockContainer {
                    style,
                    items,
                    bounds: D2D_RECT_F::default(),
                }
            })
            .collect();
        let mut layout = Self {
            containers,
            edge: config.edge,
            icon: config.icon_size,
            maximum: config.magnification,
            show_labels: config.show_labels,
            major: 0.0,
            cross: 0.0,
            base_major: 0.0,
            fit: 1.0,
            has_linear_icons: false,
            hover_axis: None,
            hover_strength: SpringSolver::new(0.0, 42.0, 0.002),
            hover_moved: false,
        };
        layout.reflow(config.edge, max_size);
        layout
    }

    fn label_extra(&self) -> f32 {
        if self.show_labels { LABEL_HEIGHT } else { 0.0 }
    }

    pub fn reflow(&mut self, edge: DockEdge, max_size: [f32; 2]) {
        let vertical = is_vertical(edge);
        let label_extra = self.label_extra();
        self.edge = edge;
        let mut cross: f32 = 0.0;
        let mut icons = 0;
        for container in &mut self.containers {
            if container.fixed_grid(edge) {
                let [width, height] = container.grid_size(self.icon, edge, label_extra);
                cross = cross.max(if vertical { width } else { height });
            } else {
                let linear_cross_extra = if vertical { 0.0 } else { label_extra };
                cross = cross.max(self.icon * self.maximum + 24.0 + linear_cross_extra);
                for item in &mut container.items {
                    let base = if container.style.columns.is_some() {
                        self.icon
                    } else {
                        Item::width(&item.config, self.icon, vertical)
                    };
                    item.base_width = if vertical && item.is_icon() {
                        base + label_extra
                    } else {
                        base
                    };
                    icons += usize::from(item.is_icon());
                }
            }
        }
        self.base_major = base_layout(&mut self.containers, self.icon, edge, label_extra);
        self.has_linear_icons = icons != 0 && self.maximum > 1.0;
        let extra = self.icon * (self.maximum - 1.0);
        // A 2.4-icon radius can affect at most five neighboring slots.
        self.major = self.base_major + extra * icons.min(5) as f32 + INSET;
        let min_cross_extra = if vertical { 0.0 } else { label_extra };
        self.cross = cross.max(self.icon + 24.0 + min_cross_extra);
        let limits = if vertical {
            [max_size[1], max_size[0]]
        } else {
            max_size
        };
        self.fit = viewport_scale([self.major, self.cross], limits);
        self.place();
    }

    pub fn size(&self) -> [f32; 2] {
        let (major, cross) = (self.major * self.fit, self.cross * self.fit);
        if is_vertical(self.edge) {
            [cross, major]
        } else {
            [major, cross]
        }
    }

    pub fn replace_items(
        &mut self,
        config: &DockBarConfig,
        max_size: [f32; 2],
        drag: Option<ItemPosition>,
    ) -> Vec<ItemPosition> {
        let mut previous = Vec::new();
        for (container, group) in self.containers.iter_mut().enumerate() {
            for (index, item) in std::mem::take(&mut group.items).into_iter().enumerate() {
                let origin = drag
                    .filter(|drag| drag.item == (container, index))
                    .map_or_else(
                        || center(item.visual_bounds(self.edge, self.fit)),
                        |drag| drag.center,
                    );
                previous.push((container, origin, Some(item)));
            }
        }
        let mut starts = Vec::new();
        for (container, (group, style)) in self
            .containers
            .iter_mut()
            .zip(&config.containers)
            .enumerate()
        {
            group.style = style.clone();
            for (index, config) in style.items.iter().enumerate() {
                let matched = previous
                    .iter()
                    .enumerate()
                    .filter(|(_, (_, _, item))| {
                        item.as_ref().is_some_and(|item| &item.config == config)
                    })
                    .min_by_key(|(_, (old_container, _, _))| *old_container != container)
                    .map(|(position, _)| position);
                let item = if let Some(position) = matched {
                    let (_, origin, item) = &mut previous[position];
                    starts.push(ItemPosition {
                        item: (container, index),
                        center: *origin,
                    });
                    let mut item = item.take().unwrap();
                    item.spring.snap(1.0);
                    item.focus.snap(0.0);
                    item.bounce.snap(0.0);
                    item
                } else {
                    Item::new(config.clone(), self.icon, is_vertical(self.edge))
                };
                group.items.push(item);
            }
        }
        self.hover_moved = false;
        self.hover_axis = None;
        self.hover_strength.snap(0.0);
        self.reflow(config.edge, max_size);
        starts
    }

    pub fn slide_from(&mut self, pose: ItemPosition) {
        self.containers[pose.item.0].items[pose.item.1].slide_from(pose.center);
    }

    pub fn item_center(&self, container: usize, index: usize) -> [f32; 2] {
        center(self.containers[container].items[index].visual_bounds(self.edge, self.fit))
    }

    pub fn focus_item(&mut self, focused: Option<(usize, usize)>) {
        for (container, group) in self.containers.iter_mut().enumerate() {
            for (index, item) in group.items.iter_mut().enumerate() {
                item.focus
                    .target(if item.is_icon() && focused == Some((container, index)) {
                        1.0
                    } else {
                        0.0
                    });
            }
        }
    }

    pub fn bounce_item(&mut self, container: usize, index: usize) {
        let bounce = &mut self.containers[container].items[index].bounce;
        bounce.snap(bounce.position().clamp(0.0, 9.0));
        bounce.impulse(550.0);
    }

    pub fn track(&mut self, cursor: Option<(f32, f32)>) {
        let (edge, fit, icon, maximum) = (self.edge, self.fit, self.icon, self.maximum);
        if self.has_linear_icons {
            self.hover_strength.target(if cursor.is_some() { 1.0 } else { 0.0 });
            if let Some((x, y)) = cursor {
                let axis = Some(if is_vertical(edge) { y } else { x });
                self.hover_moved |= self.hover_axis != axis;
                self.hover_axis = axis;
            }
        }
        for container in &mut self.containers {
            if !container.fixed_grid(edge) {
                continue;
            }
            let material = container.style.material;
            let grid_max = maximum.min(1.08).min(1.0 + container.style.spacing / icon);
            let multigrid_max = (1.0 + (maximum - 1.0) * 0.62)
                .min(1.0 + container.style.spacing / icon);
            for item in &mut container.items {
                let scale = cursor.filter(|_| item.is_icon()).map_or(1.0, |(x, y)| {
                    let b = item.bounds;
                    let center = ((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0);
                    if material == DockMaterial::MultiGrid {
                        grid_scale((x, y), center, (icon + container.style.spacing) * fit, multigrid_max)
                    } else {
                        magnification((x - center.0).hypot(y - center.1), icon * fit, grid_max)
                    }
                });
                item.spring.target(scale);
            }
        }
    }

    pub fn active(&self) -> bool {
        self.hover_moved
            || self.hover_strength.is_active()
            || self
                .containers
                .iter()
                .flat_map(|container| &container.items)
                .any(|item| {
                    item.spring.is_active()
                        || item.focus.is_active()
                        || item.bounce.is_active()
                        || item.slide.iter().any(SpringSolver::is_active)
                })
    }

    pub fn step(&mut self, dt: Duration) {
        self.hover_moved = false;
        self.hover_strength.advance(dt);
        let maximum = 1.0 + (self.maximum - 1.0) * self.hover_strength.position().clamp(0.0, 1.0);
        let axis = self
            .hover_axis
            .map(|axis| axis / self.fit - (self.major - self.base_major) / 2.0);
        for container in &mut self.containers {
            for item in &mut container.items {
                for axis in &mut item.slide {
                    axis.advance(dt);
                }
                item.focus.advance(dt);
                item.bounce.advance(dt);
            }
            if container.fixed_grid(self.edge) {
                for item in &mut container.items {
                    item.spring.advance(dt);
                }
            } else {
                for item in &mut container.items {
                    let scale = axis.filter(|_| item.is_icon()).map_or(1.0, |axis| {
                        cosine_scale(axis - item.base_center, self.icon * 2.4, maximum)
                    });
                    item.spring.snap(scale);
                }
            }
        }
        self.place();
    }

    fn place(&mut self) {
        let vertical = is_vertical(self.edge);
        let label_extra = self.label_extra();
        let total_extra: f32 = self
            .containers
            .iter()
            .filter(|container| !container.fixed_grid(self.edge))
            .flat_map(|container| &container.items)
            .map(|item| {
                let icon_major = if vertical && item.is_icon() {
                    self.icon
                } else {
                    item.base_width
                };
                icon_major * (item.spring.position() - 1.0)
            })
            .sum();
        let (edge, fit, icon, cross) = (self.edge, self.fit, self.icon, self.cross);
        let mut offset = ((self.major - self.base_major - total_extra) / 2.0).max(0.0);
        let cross_extra = if vertical { 0.0 } else { label_extra };
        let capsule_top = cross - icon - 24.0 - cross_extra;
        for container in &mut self.containers {
            let start = offset;
            if container.fixed_grid(edge) {
                let [width, height] = container.grid_size(icon, edge, label_extra);
                let (major, minor) = if vertical {
                    (height, width)
                } else {
                    (width, height)
                };
                container.bounds = oriented(edge, fit, cross, start, cross - minor, major, minor);
                let [cols, _] = container.dimensions(edge);
                let step_x = (icon + container.style.spacing) * fit;
                let step_y = (icon + label_extra + container.style.spacing) * fit;
                let base = container.bounds;
                let [inset_x, inset_y] = cell_insets(edge);
                for (i, item) in container.items.iter_mut().enumerate() {
                    let x = base.left + inset_x * fit + (i % cols) as f32 * step_x;
                    let y = base.top + inset_y * fit + (i / cols) as f32 * step_y;
                    let extra = (item.spring.position() - 1.0) * icon * fit / 2.0;
                    item.bounds = rect(
                        x - extra,
                        y - extra,
                        x + icon * fit + extra,
                        y + icon * fit + extra,
                    );
                }
                offset += major + GAP;
                continue;
            }
            offset += INSET;
            let group_break = container.group_break(edge);
            for (i, item) in container.items.iter_mut().enumerate() {
                if i != 0 {
                    offset += container.style.spacing;
                }
                if Some(i) == group_break && container.style.material == DockMaterial::PrismGlass {
                    offset += PRISM_GROUP_PADDING;
                }
                let scale = item.spring.position();
                let (width, slot_advance) = if vertical && item.is_icon() {
                    let scaled = icon * scale;
                    (scaled, scaled + label_extra)
                } else {
                    let scaled = item.base_width * scale;
                    (scaled, scaled)
                };
                let height = icon * scale;
                item.bounds = oriented(
                    edge,
                    fit,
                    cross,
                    offset,
                    cross - height - 12.0 - cross_extra,
                    width,
                    height,
                );
                offset += slot_advance;
            }
            offset += container.reserved_length(icon, edge);
            offset += INSET;
            container.bounds = oriented(
                edge,
                fit,
                cross,
                start,
                capsule_top,
                offset - start,
                icon + 24.0 + cross_extra,
            );
            offset += GAP;
        }
    }

    /// 与 hit 和 resize_edge 共用随动画移动的槽位和缩放后的边缘宽度。
    pub fn pointer_rects(&self, locked: bool, mut emit: impl FnMut(D2D_RECT_F)) {
        for container in &self.containers {
            let b = container.bounds;
            for item in &container.items {
                let r = item.slide_bounds();
                emit(rect(
                    r.left.max(b.left),
                    r.top.max(b.top),
                    r.right.min(b.right),
                    r.bottom.min(b.bottom),
                ));
            }
            if !locked {
                let z = RESIZE_ZONE * self.fit;
                emit(rect(b.left, b.top, b.right, (b.top + z).min(b.bottom)));
                emit(rect(b.left, (b.bottom - z).max(b.top), b.right, b.bottom));
                emit(rect(b.left, b.top, (b.left + z).min(b.right), b.bottom));
                emit(rect((b.right - z).max(b.left), b.top, b.right, b.bottom));
            }
        }
    }

    pub fn resize_edge(&self, x: f32, y: f32) -> Option<(usize, ResizeEdges)> {
        self.containers
            .iter()
            .enumerate()
            .find_map(|(index, container)| {
                let b = container.bounds;
                if !contains(b, x, y)
                    || container
                        .items
                        .iter()
                        .any(|item| contains(item.bounds, x, y))
                {
                    return None;
                }
                let axis = |point: f32, start: f32, end: f32| {
                    let zone = (RESIZE_ZONE * self.fit).min((end - start) / 2.0);
                    if point - start < zone {
                        -1
                    } else if end - point <= zone {
                        1
                    } else {
                        0
                    }
                };
                let edges = ResizeEdges {
                    x: axis(x, b.left, b.right),
                    y: axis(y, b.top, b.bottom),
                };
                (edges.x != 0 || edges.y != 0).then_some((index, edges))
            })
    }

    pub fn corner_radius(&self, container: &DockContainer) -> f32 {
        let style = &container.style;
        let radius = if style.material == DockMaterial::AppleGlass {
            (style.corner_radius * self.fit).max(20.0)
        } else {
            style.corner_radius * self.fit
        };
        rounded(container.bounds, radius).radiusX
    }

    pub fn slot_step(&self, container: usize) -> f32 {
        (self.icon + self.containers[container].style.spacing) * self.fit
    }

    /// 返回拖拽浮层图标的半宽（布局 DIP）及当前布局缩放系数。
    pub fn drag_ghost_metrics(&self, container: usize, index: usize) -> Option<(f32, f32)> {
        let item = self.containers.get(container)?.items.get(index)?;
        let original = item.visual_bounds(self.edge, self.fit);
        let half = (original.right - original.left).min(original.bottom - original.top) * 0.53;
        Some((half, self.fit))
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<(usize, Option<usize>)> {
        for (index, container) in self.containers.iter().enumerate() {
            if !contains(container.bounds, x, y) {
                continue;
            }
            // 放大后的相邻图标可能重叠。按可见中心距离决定归属，避免总是点到前一格。
            let mut closest = None;
            let mut distance = f32::INFINITY;
            for (i, item) in container.items.iter().enumerate() {
                let b = item.slide_bounds();
                if contains(b, x, y) {
                    let dx = x - (b.left + b.right) * 0.5;
                    let dy = y - (b.top + b.bottom) * 0.5;
                    let squared = dx * dx + dy * dy;
                    if squared < distance {
                        closest = Some(i);
                        distance = squared;
                    }
                }
            }
            return Some((index, closest));
        }
        None
    }

    pub fn insertion(&self, x: f32, y: f32) -> Option<Insertion> {
        let (index, _) = self.hit(x, y)?;
        let container = &self.containers[index];
        let grid = container.fixed_grid(self.edge);
        let vertical = !grid && is_vertical(self.edge);
        let (major, cross) = if vertical { (y, x) } else { (x, y) };
        let axes = |b: D2D_RECT_F| {
            if vertical {
                (b.top, b.bottom, b.left, b.right)
            } else {
                (b.left, b.right, b.top, b.bottom)
            }
        };
        let columns = if grid {
            container.dimensions(self.edge)[0]
        } else {
            container.items.len().max(1)
        };
        let row = container
            .items
            .chunks(columns)
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let distance = |row: &[Item]| {
                    let (_, _, lo, hi) = axes(row[0].bounds);
                    (cross - (lo + hi) / 2.0).abs()
                };
                distance(a).total_cmp(&distance(b))
            });
        let (slot, position, lo, hi) = if let Some((row_index, row)) = row {
            let slot = row
                .iter()
                .position(|item| {
                    let (lo, hi, _, _) = axes(item.bounds);
                    major < (lo + hi) / 2.0
                })
                .unwrap_or(row.len());
            let reference = &row[slot.min(row.len() - 1)];
            let (start, end, lo, hi) = axes(reference.bounds);
            let padding = (container.style.spacing * self.fit / 2.0).clamp(2.0, 7.0);
            let position = match slot {
                0 => start - padding,
                slot if slot == row.len() => end + padding,
                _ => (axes(row[slot - 1].bounds).1 + start) / 2.0,
            };
            (row_index * columns + slot, position, lo, hi)
        } else {
            let (start, _, lo, hi) = axes(container.bounds);
            (
                0,
                start + 7.0 * self.fit,
                lo + (hi - lo) * 0.25,
                hi - (hi - lo) * 0.25,
            )
        };
        let (start, end, cross_start, cross_end) = axes(container.bounds);
        let half_width = 1.5_f32.min((end - start) / 2.0);
        let position = position.clamp(start + half_width, end - half_width);
        let lo = lo.max(cross_start);
        let hi = hi.min(cross_end);
        let marker = if vertical {
            rect(lo, position - half_width, hi, position + half_width)
        } else {
            rect(position - half_width, lo, position + half_width, hi)
        };
        Some(Insertion {
            container: index,
            index: slot,
            marker,
        })
    }

    pub fn draw_insertion(&self, canvas: &Canvas, insertion: Insertion, alpha: f32) -> Result<()> {
        canvas.solid_round_rect(rounded(insertion.marker, 1.5), color([58, 157, 255], alpha))
    }

    pub fn has_widget(&self, kind: DockWidgetKind) -> bool {
        self.containers.iter().flat_map(|container| &container.items)
            .any(|item| matches!(item.config, DockItemConfig::Widget { kind: value, .. } if value == kind))
    }

    pub fn draw(&self, canvas: &Canvas, data: &mut DrawData<'_>) -> Result<()> {
        let [width, height] = self.size();
        let bounds = rect(
            -SHADOW_PAD,
            -SHADOW_PAD,
            width + SHADOW_PAD,
            height + SHADOW_PAD,
        );
        canvas.with_opacity(bounds, data.reveal_alpha, || {
            self.draw_content(canvas, data)
        })
    }

    /// 名称使用独立的绘制区域，不参与图标放大、命中或桌面工作区预留。
    pub fn draw_hover_name(
        &self,
        canvas: &Canvas,
        (group, index): (usize, usize),
        viewport: D2D_RECT_F,
    ) -> Result<()> {
        let Some(container) = self.containers.get(group) else {
            return Ok(());
        };
        let Some(item) = container.items.get(index) else {
            return Ok(());
        };
        let Some(name) = item.name.as_deref().filter(|s| !s.is_empty()) else {
            return Ok(());
        };
        let display = format_hover_name(name);
        let width = canvas.label_width_semibold(&display, NAME_FONT)?.ceil() + 2.0 * INSET + 2.0;
        let visual = item.visual_bounds(self.edge, self.fit);
        // 锚定到容器与放大/抬升后图标的外包络，避免悬停名称压住图标底板与边框。
        let anchor = rect(
            container.bounds.left.min(visual.left),
            container.bounds.top.min(visual.top),
            container.bounds.right.max(visual.right),
            container.bounds.bottom.max(visual.bottom),
        );
        let Some(bounds) = name_bounds(
            self.edge,
            anchor,
            center(visual),
            viewport,
            width,
        ) else {
            return Ok(());
        };
        canvas.solid_round_rect(
            rounded(bounds, NAME_HEIGHT / 2.0),
            color(INDICATOR_INK, 0.95),
        )?;
        let text = rect(
            bounds.left + INSET,
            bounds.top,
            bounds.right - INSET,
            bounds.bottom,
        );
        canvas.label(&display, text, NAME_FONT, color([255; 3], 1.0))
    }

    fn group_center(&self, container: &DockContainer) -> Option<f32> {
        let index = container.group_break(self.edge)?;
        let (previous, next) = (container.items[index - 1].bounds, container.items[index].bounds);
        Some(if is_vertical(self.edge) {
            (previous.bottom + next.top) / 2.0
        } else {
            (previous.right + next.left) / 2.0
        })
    }


    /// 绘制与系统毛玻璃共用分段边界，保持胶囊间隙透明。
    fn pill_segments(&self, container: &DockContainer, mut visit: impl FnMut(D2D_RECT_F, Option<D2D_RECT_F>) -> Result<()>) -> Result<()> {
        let bounds = container.bounds;
        let style = &container.style;
        let vertical = is_vertical(self.edge);
        let ends = |r: D2D_RECT_F| if vertical { (r.top, r.bottom) } else { (r.left, r.right) };
        let segment = |start, end| if vertical {
            rect(bounds.left, start, bounds.right, end)
        } else {
            rect(start, bounds.top, end, bounds.bottom)
        };
        let (start, end) = ends(bounds);
        let mut pill_start = start;
        for pair in container.items.chunks(3).zip(container.items.chunks(3).skip(1)) {
            let (previous, next) = pair;
            if let Some(last) = previous.last() {
                let divider = (ends(last.bounds).1 + ends(next[0].bounds).0) / 2.0;
                let gap = (style.spacing * 0.28).min(3.0) * self.fit;
                visit(segment(pill_start, divider - gap), Some(segment(divider - 0.35, divider + 0.35)))?;
                pill_start = divider + gap;
            }
        }
        visit(segment(pill_start, end), None)
    }

    pub(crate) fn blur_shapes(&self, unified_material: &str) -> Result<Vec<D2D1_ROUNDED_RECT>> {
        let mut shapes = Vec::new();
        for container in &self.containers {
            let style = &container.style;
            // 仅对开启了 real_backdrop_blur 且底层物理材质支持半透明模糊的容器启用超椭圆 DWM 实时模糊；
            // 不透明物理材质（metal / paper / obsidian）与无界/纯透明直接关闭 DWM 模糊释放合成开销。
            let resolved = style.material.resolve_surface_key(unified_material);
            let wants_dwm_blur = matches!(resolved, Some("liquid_glass" | "acrylic" | "mica"));
            if !style.real_backdrop_blur || !wants_dwm_blur {
                continue;
            }
            let radius = self.corner_radius(container);
            if style.material == DockMaterial::ModularPills && !container.fixed_grid(self.edge) {
                self.pill_segments(container, |bounds, _| {
                    shapes.push(rounded(bounds, radius));
                    Ok(())
                })?;
            } else {
                shapes.push(rounded(container.bounds, radius));
            }
        }
        Ok(shapes)
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_material(
        &self,
        canvas: &Canvas,
        container: &DockContainer,
        light: bool,
        real_blur: bool,
        refraction: bool,
        unified_material: &str,
        glass_intensity: u32,
        wallpaper: Option<lumi_render::wallpaper::WallpaperViewport>,
    ) -> Result<()> {
        let style = &container.style;
        let bounds = container.bounds;
        let radius = self.corner_radius(container);
        let effective_blur = real_blur && style.real_backdrop_blur;
        let glass = |bounds| {
            draw_apple_glass(
                canvas,
                rounded(bounds, radius),
                style,
                light,
                effective_blur,
                refraction,
            )
        };
        let container_wallpaper = |sub: D2D_RECT_F| {
            wallpaper.map(|vp| lumi_render::wallpaper::WallpaperViewport {
                monitor_size: vp.monitor_size,
                card_origin: [
                    vp.card_origin[0] + sub.left * vp.card_scale,
                    vp.card_origin[1] + sub.top * vp.card_scale,
                ],
                card_scale: vp.card_scale,
            })
        };
        match style.material {
            DockMaterial::Transparent => Ok(()),
            DockMaterial::Borderless => Ok(()),
            DockMaterial::Follow
            | DockMaterial::LiquidGlass
            | DockMaterial::Acrylic
            | DockMaterial::Mica
            | DockMaterial::Metal
            | DockMaterial::Paper
            | DockMaterial::Obsidian => {
                let Some(key) = style.material.resolve_surface_key(unified_material) else {
                    return Ok(());
                };
                if key == "borderless" {
                    return Ok(());
                }
                let alpha = (style.glass / 0.7).clamp(0., 1.);
                let border = style.border * self.fit;
                let use_live_backdrop =
                    effective_blur && matches!(key, "liquid_glass" | "acrylic" | "mica");
                let mut opts = lumi_render::surface::SurfaceOptions::new(key, light);
                opts.alpha = alpha;
                opts.border = if style.border_rgb.is_some() { 0.0 } else { border };
                opts.glass_intensity = glass_intensity;
                opts.wallpaper = container_wallpaper(bounds);
                opts.use_live_backdrop = use_live_backdrop;
                lumi_render::surface::draw_surface(canvas, bounds, radius, opts)?;
                if let Some(rgb) = style.tint_rgb
                    && style.opacity > 0.
                {
                    let geo: windows::Win32::Graphics::Direct2D::ID2D1Geometry = canvas
                        .squircle_geometry(
                            bounds,
                            radius,
                            lumi_render::surface::DEFAULT_SQUIRCLE_SMOOTHING,
                        )?
                        .cast()?;
                    canvas.fill_geometry_solid(&geo, color(rgb, style.opacity))?;
                }
                if let Some(rgb) = style.border_rgb
                    && border > 0.
                {
                    let rim_b = lumi_render::surface::inset_rect(bounds, 0.5 * border);
                    let rim_r = lumi_render::surface::concentric_radius(radius, 0.5 * border, 0.5);
                    let geo: windows::Win32::Graphics::Direct2D::ID2D1Geometry = canvas
                        .squircle_geometry(
                            rim_b,
                            rim_r,
                            lumi_render::surface::DEFAULT_SQUIRCLE_SMOOTHING,
                        )?
                        .cast()?;
                    canvas.stroke_geometry_solid(&geo, color(rgb, alpha), border)?;
                }
                Ok(())
            }
            DockMaterial::AppleGlass | DockMaterial::MultiGrid => glass(bounds),
            DockMaterial::ModularPills => {
                if container.fixed_grid(self.edge) {
                    return glass(bounds);
                }
                let vertical = is_vertical(self.edge);
                self.pill_segments(container, |bounds, divider| {
                    glass(bounds)?;
                    if let Some(line) = divider {
                        let cross = if vertical { line.right - line.left } else { line.bottom - line.top };
                        let line = if vertical {
                            rect(line.left + cross * 0.32, line.top, line.right - cross * 0.32, line.bottom)
                        } else {
                            rect(line.left, line.top + cross * 0.32, line.right, line.bottom - cross * 0.32)
                        };
                        canvas.solid_round_rect(rounded(line, 1.0), color(if light { [40; 3] } else { [255; 3] }, 0.20))?;
                    }
                    Ok(())
                })
            }
            DockMaterial::FrostedIsland => {
                let capsule = rounded(bounds, radius);
                let (tint, alpha, border) = if light {
                    ([255; 3], 0.68, color([15, 23, 42], 0.09))
                } else {
                    ([22, 26, 36], 0.62, color([255; 3], 0.13))
                };
                let alpha = alpha * (0.82 + 0.18 * style.glass);
                canvas.solid_round_rect(
                    capsule,
                    color(tint, alpha + (1.0 - alpha) * style.opacity),
                )?;
                if style.border > 0.0 {
                    canvas.stroke_round_rect(capsule, D2D1_COLOR_F { a: border.a * style.border, ..border }, self.fit)?;
                }
                if let Some(center) = self.group_center(container) {
                    let [x, y] = [(bounds.left + bounds.right) / 2.0, (bounds.top + bounds.bottom) / 2.0];
                    let (half, line) = (8.0 * self.fit, 0.5 * self.fit);
                    let divider = if is_vertical(self.edge) {
                        rect(x - half, center - line, x + half, center + line)
                    } else {
                        rect(center - line, y - half, center + line, y + half)
                    };
                    canvas.solid_round_rect(rounded(divider, line), border)?;
                }
                Ok(())
            }
            DockMaterial::PrismGlass => {
                let prism = |bounds: D2D_RECT_F| -> Result<()> {
                    let capsule = rounded(bounds, radius);
                    let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F { x: bounds.left, y: bounds.top },
                        endPoint: D2D_POINT_2F { x: bounds.right, y: bounds.bottom },
                    };
                    let tint = if light {
                        [(0.0, 0.72), (0.55, 0.36), (1.0, 0.62)]
                    } else {
                        [(0.0, 0.14), (0.55, 0.04), (1.0, 0.10)]
                    };
                    let stops = tint.map(|(position, alpha)| {
                        let alpha = alpha * (0.82 + 0.18 * style.glass);
                        D2D1_GRADIENT_STOP {
                            position,
                            color: color([255; 3], alpha + (1.0 - alpha) * style.opacity),
                        }
                    });
                    draw_shadow(canvas, capsule, self.fit)?;
                    canvas.linear_round_rect(capsule, direction, &stops)?;
                    let border = rounded(inset(bounds, 0.5), radius - 0.5);
                    let stops = [
                        D2D1_GRADIENT_STOP { position: 0.0, color: color([255; 3], 0.68) },
                        D2D1_GRADIENT_STOP { position: 0.45, color: color([255; 3], 0.12) },
                        D2D1_GRADIENT_STOP { position: 1.0, color: color([56, 189, 248], 0.38) },
                    ];
                    canvas.stroke_linear_round_rect(border, direction, &stops, self.fit)
                };
                if let Some(center) = self.group_center(container) {
                    let gap = 5.0 * self.fit;
                    let (mut first, mut second) = (bounds, bounds);
                    if is_vertical(self.edge) {
                        first.bottom = center - gap;
                        second.top = center + gap;
                    } else {
                        first.right = center - gap;
                        second.left = center + gap;
                    }
                    prism(first)?;
                    prism(second)
                } else {
                    prism(bounds)
                }
            }
            DockMaterial::AmbientAura => {
                let tint = if light { [255; 3] } else { [0; 3] };
                let stops = [
                    D2D1_GRADIENT_STOP { position: 0.0, color: color(tint, if light { 0.36 } else { 0.24 }) },
                    D2D1_GRADIENT_STOP { position: 1.0, color: color(tint, 0.0) },
                ];
                canvas.linear_round_rect(
                    rounded(bounds, radius),
                    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: edge_point(bounds, self.edge, 1.0),
                        endPoint: edge_point(bounds, self.edge, 0.0),
                    },
                    &stops,
                )
            }
        }
    }

    fn draw_content(&self, canvas: &Canvas, data: &mut DrawData<'_>) -> Result<()> {
        let (ink, accent) = if data.light {
            ([28, 28, 30], [21, 96, 174])
        } else {
            ([245, 245, 247], [120, 190, 255])
        };
        for container in &self.containers {
            if matches!(container.style.material, DockMaterial::AppleGlass | DockMaterial::FrostedIsland) {
                draw_shadow(
                    canvas,
                    rounded(container.bounds, self.corner_radius(container)),
                    self.fit,
                )?;
            }
        }
        for (index, container) in self.containers.iter().enumerate() {
            let style = &container.style;
            let bounds = container.bounds;
            let container_radius = self.corner_radius(container);
            self.draw_material(
                canvas,
                container,
                data.light,
                data.real_backdrop_blur,
                data.glass_refraction,
                data.unified_material,
                data.glass_intensity,
                data.wallpaper,
            )?;
            if data.resizing == Some(index) {
                let [cols, rows] = container.dimensions(self.edge);
                let [inset_x, inset_y] = cell_insets(self.edge);
                let icon = self.icon * self.fit;
                let step = self.slot_step(index);
                for row in 0..rows {
                    for col in 0..cols {
                        let x = bounds.left + inset_x * self.fit + col as f32 * step;
                        let y = bounds.top + inset_y * self.fit + row as f32 * step;
                        canvas.stroke_round_rect(
                            rounded(rect(x, y, x + icon, y + icon), 5.0 * self.fit),
                            color(accent, 0.23),
                            self.fit,
                        )?;
                    }
                }
            }
            let ink = color(style.ink_rgb.unwrap_or(ink), 1.0);
            let reflect = style.reflection && container.dimensions(self.edge)[1] == 1;
            for (j, item) in container.items.iter().enumerate() {
                let hovered = data.hover == Some((index, Some(j)));
                let bounds = item.visual_bounds(self.edge, self.fit);
                if data.dragging.is_some_and(|drag| drag.item == (index, j)) {
                    canvas.solid_round_rect(
                        rounded(inset(bounds, 2.0 * self.fit), 12.0 * self.fit),
                        color(accent, 0.12),
                    )?;
                    continue;
                }
                let focus = item
                    .focus
                    .position()
                    .max(item.bounce.position() / 10.0)
                    .clamp(0.0, 1.0);
                // 嵌套图标底板圆角按外层 Dock 容器圆角与内边距同心计算，保证双圆角曲率一致。
                let badge_radius = lumi_render::surface::concentric_inner_radius(
                    container.bounds,
                    container_radius,
                    bounds,
                    6.0,
                );
                let has_badge =
                    matches!(item.config, DockItemConfig::App { .. }) && style.icon_glass_badge;
                if focus > 0.002 && !has_badge {
                    let highlight = rounded(bounds, badge_radius);
                    canvas.solid_round_rect(highlight, color(accent, 0.19 * focus))?;
                    canvas.stroke_round_rect(
                        highlight,
                        color(accent, 0.72 * focus),
                        1.5 * self.fit,
                    )?;
                } else if hovered && !item.is_icon() && style.material != DockMaterial::AmbientAura
                {
                    canvas.solid_round_rect(
                        rounded(inset(bounds, -2.0 * self.fit), 12.0 * self.fit),
                        if data.light {
                            color([15, 23, 42], 0.08)
                        } else {
                            color([255; 3], 0.12)
                        },
                    )?;
                }
                match &item.config {
                    DockItemConfig::App { target, .. } => {
                        let running = item.running(data.windows);
                        let rgb = data.icons.as_ref().and_then(|icons| icons.dominant_rgb(target)).unwrap_or(accent);
                        let ambient = matches!(style.material,DockMaterial::AmbientAura | DockMaterial::Borderless);
                        if ambient || (style.material == DockMaterial::PrismGlass && (running.is_some() || hovered)) {
                            let extent = if ambient { 0.91 } else { 0.73 };
                            let depth = if ambient { 0.75 } else { 0.34 };
                            let (rx, ry) = if is_vertical(self.edge) { (depth, extent) } else { (extent, depth) };
                            let alpha = if hovered { 0.75 } else if running.is_some() {
                                if ambient { 0.52 } else { 0.28 }
                            } else {
                                0.10
                            };
                            canvas.radial_ellipse(
                                edge_point(bounds, self.edge, if ambient { 0.66 } else { 0.98 }),
                                (bounds.right - bounds.left) * rx,
                                (bounds.bottom - bounds.top) * ry,
                                color(rgb, alpha),
                                color(rgb, 0.0),
                            )?;
                        }
                        let draw_bounds = if style.icon_glass_badge {
                            // 同心圆角 G2 超椭圆玻璃图标底板，与外层 Dock 容器圆角曲率中心一致。
                            let badge_geo: windows::Win32::Graphics::Direct2D::ID2D1Geometry =
                                canvas
                                    .squircle_geometry(
                                        bounds,
                                        badge_radius,
                                        lumi_render::surface::DEFAULT_SQUIRCLE_SMOOTHING,
                                    )?
                                    .cast()?;
                            let badge_stops = if data.light {
                                [
                                    D2D1_GRADIENT_STOP {
                                        position: 0.0,
                                        color: color([255, 255, 255], 0.76),
                                    },
                                    D2D1_GRADIENT_STOP {
                                        position: 1.0,
                                        color: color([235, 241, 250], 0.56),
                                    },
                                ]
                            } else {
                                [
                                    D2D1_GRADIENT_STOP {
                                        position: 0.0,
                                        color: color([255, 255, 255], 0.16),
                                    },
                                    D2D1_GRADIENT_STOP {
                                        position: 1.0,
                                        color: color([255, 255, 255], 0.06),
                                    },
                                ]
                            };
                            let grad_dir = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                startPoint: D2D_POINT_2F {
                                    x: bounds.left,
                                    y: bounds.top,
                                },
                                endPoint: D2D_POINT_2F {
                                    x: bounds.left,
                                    y: bounds.bottom,
                                },
                            };
                            canvas.fill_geometry_linear(&badge_geo, grad_dir, &badge_stops)?;
                            canvas.stroke_geometry_solid(
                                &badge_geo,
                                color([255; 3], if data.light { 0.62 } else { 0.22 }),
                                0.9 * self.fit,
                            )?;
                            if focus > 0.002 {
                                // 焦点高亮边框紧贴超椭圆底板轮廓，无缝隙。
                                canvas.fill_geometry_solid(&badge_geo, color(accent, 0.12 * focus))?;
                                canvas.stroke_geometry_solid(
                                    &badge_geo,
                                    color(accent, 0.78 * focus),
                                    1.5 * self.fit,
                                )?;
                            }
                            let pad = (bounds.right - bounds.left) * 0.14;
                            inset(bounds, pad)
                        } else {
                            bounds
                        };
                        let bitmap = if let Some(icons) = &mut data.icons {
                            icons.bitmap(canvas, target)?
                        } else {
                            None
                        };
                        if let Some(bitmap) = bitmap {
                            canvas.draw_bitmap(&bitmap, draw_bounds);
                            if reflect && !self.show_labels {
                                let top = bounds.bottom + self.fit;
                                let bottom = (top + 9.0 * self.fit).min(container.bounds.bottom);
                                if bottom > top {
                                    canvas.draw_bitmap_reflection(
                                        &bitmap,
                                        rect(bounds.left, top, bounds.right, bottom),
                                    );
                                }
                            }
                        } else {
                            draw_app_placeholder(canvas, bounds, ink)?;
                        }
                        if self.show_labels && let Some(name) = &item.name {
                            let pad = (container.style.spacing * 0.45 * self.fit).max(2.0 * self.fit);
                            let label_rect = rect(
                                bounds.left - pad,
                                bounds.bottom + 1.5 * self.fit,
                                bounds.right + pad,
                                bounds.bottom + LABEL_HEIGHT * self.fit,
                            );
                            canvas.label_regular(name, label_rect, 10.0 * self.fit, ink)?;
                        }
                        if let Some(window) = running {
                            let indicator = self.indicator(bounds, window.active);
                            canvas.solid_round_rect(
                                rounded(inset(indicator, -1.25 * self.fit), 4.0 * self.fit),
                                color(INDICATOR_INK, 0.95),
                            )?;
                            canvas.solid_round_rect(
                                rounded(indicator, 3.0 * self.fit),
                                color(if window.active { [93, 211, 255] } else { [255; 3] }, 1.0),
                            )?;
                        }
                    }
                    DockItemConfig::Widget { kind, .. } => {
                        self.widget(canvas, *kind, bounds, data.widgets, ink, accent)?
                    }
                }
            }
        }
        if !data.hide_drag_preview
            && let Some(drag) = data.dragging
        {
            let item = &self.containers[drag.item.0].items[drag.item.1];
            if let DockItemConfig::App { target, .. } = &item.config {
                let original = item.visual_bounds(self.edge, self.fit);
                let half =
                    (original.right - original.left).min(original.bottom - original.top) * 0.53;
                draw_drag_ghost_plate(
                    canvas,
                    target,
                    drag.center,
                    half,
                    self.fit,
                    data.light,
                    data.icons,
                )?;
            }
        }
        Ok(())
    }

    fn indicator(&self, bounds: D2D_RECT_F, active: bool) -> D2D_RECT_F {
        let len = (if active { 13.0 } else { 6.0 }) * self.fit;
        let thickness = 6.0 * self.fit;
        let x = (bounds.left + bounds.right) / 2.0;
        let bottom = bounds.bottom - 2.0 * self.fit;
        rect(x - len / 2.0, bottom - thickness, x + len / 2.0, bottom)
    }

    fn widget(
        &self,
        canvas: &Canvas,
        kind: DockWidgetKind,
        bounds: D2D_RECT_F,
        widgets: &Widgets,
        ink: D2D1_COLOR_F,
        accent: [u8; 3],
    ) -> Result<()> {
        let font = 10.5 * self.fit;
        match kind {
            DockWidgetKind::MiniAudio => {
                let Some(device) = &widgets.audio else {
                    return canvas.label_regular("音频", bounds, font, ink);
                };
                let value = if device.muted {
                    "静音".into()
                } else {
                    format!("{:.0}%", device.volume * 100.0)
                };
                let y = (bounds.top + bounds.bottom) / 2.0;
                canvas.label_regular(
                    &device.display_name,
                    rect(bounds.left, bounds.top, bounds.right, y + 1.0),
                    font,
                    ink,
                )?;
                canvas.label_regular(
                    &value,
                    rect(bounds.left, y + 1.0, bounds.right, bounds.bottom),
                    font,
                    D2D1_COLOR_F { a: 0.70, ..ink },
                )
            }
            DockWidgetKind::MiniSpectrum => {
                let w = (bounds.right - bounds.left - 8.0 * self.fit) / widgets.bars.len() as f32;
                let center = (bounds.top + bounds.bottom) / 2.0;
                let height = (bounds.bottom - bounds.top) * 0.36;
                canvas.solid_round_rects(
                    widgets.bars.iter().enumerate().map(|(i, sample)| {
                        let x = bounds.left + 4.0 * self.fit + i as f32 * w;
                        let half = (sample.clamp(0.0, 1.0) * height).max(self.fit);
                        rounded(rect(x, center - half, x + w * 0.6, center + half), w * 0.3)
                    }),
                    color(accent, 0.78),
                )
            }
            DockWidgetKind::FolderStack => {
                let x = (bounds.left + bounds.right) / 2.0;
                let y = (bounds.top + bounds.bottom) / 2.0;
                let scale = (bounds.right - bounds.left) / 40.0;
                let box_at = |x1, y1, x2, y2| {
                    rounded(
                        rect(
                            x + x1 * scale,
                            y + y1 * scale,
                            x + x2 * scale,
                            y + y2 * scale,
                        ),
                        2.0 * scale,
                    )
                };
                canvas.solid_round_rect(
                    box_at(-10.0, -7.0, 0.0, -2.0),
                    D2D1_COLOR_F { a: 0.58, ..ink },
                )?;
                canvas.stroke_round_rect(box_at(-10.0, -4.0, 10.0, 8.0), ink, 1.3 * scale)
            }
            DockWidgetKind::SystemPerf => {
                canvas.label_regular(&widgets.perf.label, bounds, font, ink)
            }
        }
    }
}

pub(crate) struct DrawData<'a> {
    pub light: bool,
    pub real_backdrop_blur: bool,
    pub glass_refraction: bool,
    pub unified_material: &'a str,
    pub glass_intensity: u32,
    pub wallpaper: Option<lumi_render::wallpaper::WallpaperViewport>,
    pub reveal_alpha: f32,
    pub resizing: Option<usize>,
    pub hover: Option<(usize, Option<usize>)>,
    pub dragging: Option<ItemPosition>,
    pub hide_drag_preview: bool,
    pub icons: &'a mut Option<Icons>,
    pub windows: &'a [RunningWindow],
    pub widgets: &'a Widgets,
}

/// 悬停名称超过 8 个字符时才省略，8 个字符及以内完整显示。
fn format_hover_name(name: &str) -> std::borrow::Cow<'_, str> {
    if name.chars().nth(NAME_MAX_CHARS).is_some() {
        let prefix: String = name.chars().take(NAME_MAX_CHARS).collect();
        std::borrow::Cow::Owned(format!("{}…", prefix.trim_end()))
    } else {
        std::borrow::Cow::Borrowed(name)
    }
}

/// 贴边时朝屏幕内侧展开，悬浮栏靠近屏幕上方时改在下方显示。
fn name_bounds(
    edge: DockEdge,
    bar: D2D_RECT_F,
    [x, y]: [f32; 2],
    view: D2D_RECT_F,
    measured: f32,
) -> Option<D2D_RECT_F> {
    let mut width = measured
        .min(NAME_SPACE - NAME_GAP)
        .min(view.right - view.left);
    let (left, top) = if is_vertical(edge) {
        let right = edge == DockEdge::Left;
        let space = if right {
            view.right - bar.right
        } else {
            bar.left - view.left
        };
        width = width.min(space - NAME_GAP);
        let left = if right {
            bar.right + NAME_GAP
        } else {
            bar.left - NAME_GAP - width
        };
        (left, y - NAME_HEIGHT / 2.0)
    } else {
        let above = bar.top - NAME_GAP - NAME_HEIGHT;
        let below = bar.bottom + NAME_GAP;
        let top = if edge == DockEdge::Top || above < view.top {
            below
        } else {
            above
        };
        (x - width / 2.0, top)
    };
    if width <= INSET * 2.0 || view.bottom - view.top < NAME_HEIGHT {
        return None;
    }
    let left = left.max(view.left).min(view.right - width);
    let top = top.max(view.top).min(view.bottom - NAME_HEIGHT);
    Some(rect(left, top, left + width, top + NAME_HEIGHT))
}

pub(crate) fn is_vertical(edge: DockEdge) -> bool {
    matches!(edge, DockEdge::Left | DockEdge::Right)
}

fn edge_point(bounds: D2D_RECT_F, edge: DockEdge, weight: f32) -> D2D_POINT_2F {
    let blend = |start, end| start + (end - start) * weight;
    let cx = (bounds.left + bounds.right) / 2.0;
    let cy = (bounds.top + bounds.bottom) / 2.0;
    match edge {
        DockEdge::Top => D2D_POINT_2F { x: cx, y: blend(bounds.bottom, bounds.top) },
        DockEdge::Left => D2D_POINT_2F { x: blend(bounds.right, bounds.left), y: cy },
        DockEdge::Right => D2D_POINT_2F { x: blend(bounds.left, bounds.right), y: cy },
        _ => D2D_POINT_2F { x: cx, y: blend(bounds.top, bounds.bottom) },
    }
}

fn cell_insets(edge: DockEdge) -> [f32; 2] {
    if is_vertical(edge) {
        [12.0, INSET]
    } else {
        [INSET, 12.0]
    }
}

fn oriented(
    edge: DockEdge,
    scale: f32,
    cross: f32,
    major: f32,
    minor: f32,
    width: f32,
    height: f32,
) -> D2D_RECT_F {
    let (minor, end) = if matches!(edge, DockEdge::Top | DockEdge::Left) {
        (cross - minor - height, cross - minor)
    } else {
        (minor, minor + height)
    };
    if is_vertical(edge) {
        rect(
            minor * scale,
            major * scale,
            end * scale,
            (major + width) * scale,
        )
    } else {
        rect(
            major * scale,
            minor * scale,
            (major + width) * scale,
            end * scale,
        )
    }
}

/// 绘制跨栏/栏内拖拽时的应用图标浮层卡片，返回是否已绘出真实位图。
pub(crate) fn draw_drag_ghost_plate(
    canvas: &Canvas,
    target: &str,
    [x, y]: [f32; 2],
    half: f32,
    fit: f32,
    light: bool,
    icons: &mut Option<Icons>,
) -> Result<bool> {
    let (ink, accent) = if light {
        ([28, 28, 30], [21, 96, 174])
    } else {
        ([245, 245, 247], [120, 190, 255])
    };
    let bounds = rect(x - half, y - half, x + half, y + half);
    let plate = rounded(inset(bounds, -4.0 * fit), 14.0 * fit);
    canvas.solid_round_rect(
        plate,
        color(if light { [250; 3] } else { [25, 31, 44] }, 0.92),
    )?;
    canvas.stroke_round_rect(plate, color(accent, 0.8), 1.5 * fit)?;
    let bitmap = if let Some(icons) = icons {
        icons.bitmap(canvas, target)?
    } else {
        None
    };
    if let Some(bitmap) = bitmap {
        canvas.draw_bitmap(&bitmap, bounds);
        Ok(true)
    } else {
        draw_app_placeholder(canvas, bounds, color(ink, 1.0))?;
        Ok(false)
    }
}

fn draw_app_placeholder(canvas: &Canvas, bounds: D2D_RECT_F, ink: D2D1_COLOR_F) -> Result<()> {
    let edge = (bounds.right - bounds.left).min(bounds.bottom - bounds.top);
    let window = inset(bounds, edge * 0.22);
    let radius = edge * 0.07;
    let ink = D2D1_COLOR_F { a: ink.a * 0.7, ..ink };
    canvas.stroke_round_rect(rounded(window, radius), ink, edge * 0.045)?;
    let title_bar = rect(
        window.left + radius,
        window.top + edge * 0.14,
        window.right - radius,
        window.top + edge * 0.18,
    );
    canvas.solid_round_rect(rounded(title_bar, edge * 0.02), ink)
}

fn base_layout(containers: &mut [DockContainer], icon: f32, edge: DockEdge, label_extra: f32) -> f32 {
    let mut offset = 0.0;
    for container in containers.iter_mut() {
        if container.fixed_grid(edge) {
            let [width, height] = container.grid_size(icon, edge, label_extra);
            offset += if is_vertical(edge) { height } else { width };
            offset += GAP;
            continue;
        }
        offset += INSET;
        let group_break = container.group_break(edge);
        for (index, item) in container.items.iter_mut().enumerate() {
            if index != 0 {
                offset += container.style.spacing;
            }
            if Some(index) == group_break && container.style.material == DockMaterial::PrismGlass {
                offset += PRISM_GROUP_PADDING;
            }
            item.base_center = offset + item.base_width / 2.0;
            offset += item.base_width;
        }
        offset += container.reserved_length(icon, edge) + INSET + GAP;
    }
    if containers.is_empty() {
        icon
    } else {
        offset - GAP
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dock_hover_name_uses_custom_label_and_fallback() {
        let app = |label: &str| {
            Item::new(
                DockItemConfig::App {
                    target: r"C:\Apps\Editor.exe".into(),
                    label: label.into(),
                },
                48.0,
                false,
            )
        };
        assert_eq!(app("编辑器").name.as_deref(), Some("编辑器"));
        assert_eq!(app("").name.as_deref(), Some("Editor"));
    }

    #[test]
    fn dock_hover_name_only_ellipsizes_past_eight_chars() {
        assert_eq!(format_hover_name("我的电脑").as_ref(), "我的电脑");
        assert_eq!(format_hover_name("一二三四五六七八").as_ref(), "一二三四五六七八");
        assert_eq!(format_hover_name("12345678").as_ref(), "12345678");
        assert_eq!(format_hover_name("一二三四五六七八九").as_ref(), "一二三四五六七八…");
        assert_eq!(format_hover_name("Visual Studio Code").as_ref(), "Visual S…");
        assert_eq!(format_hover_name("Windows Terminal").as_ref(), "Windows…");
    }

    #[test]
    fn dock_hover_name_keeps_long_labels_inside_each_edge() {
        let view = rect(0.0, 0.0, 480.0, 320.0);
        for edge in [
            DockEdge::Top,
            DockEdge::Bottom,
            DockEdge::Left,
            DockEdge::Right,
            DockEdge::Floating,
        ] {
            let bar = match edge {
                DockEdge::Top | DockEdge::Floating => rect(0.0, 0.0, 480.0, 80.0),
                DockEdge::Bottom => rect(0.0, 240.0, 480.0, 320.0),
                DockEdge::Left => rect(0.0, 0.0, 80.0, 320.0),
                DockEdge::Right => rect(400.0, 0.0, 480.0, 320.0),
            };
            for point in [[bar.left, bar.top], [bar.right, bar.bottom]] {
                let tip = name_bounds(edge, bar, point, view, 900.0).unwrap();
                assert!(tip.left >= view.left && tip.right <= view.right);
                assert!(tip.top >= view.top && tip.bottom <= view.bottom);
                assert!(
                    tip.right < bar.left
                        || tip.left > bar.right
                        || tip.bottom < bar.top
                        || tip.top > bar.bottom
                );
            }
        }
    }

    #[test]
    fn dock_pointer_regions_skip_empty_slots_and_unlocked_edges_resize() {
        let mut bar = DockBarConfig::default();
        bar.containers[0].slot_count = Some(6);
        bar.containers[0].pin("a.exe".into());
        let layout = DockLayout::new(&bar, [1920.0, 1080.0]);
        let b = layout.containers[0].bounds;
        let [x, y] = layout.item_center(0, 0);
        let hit = |locked, x, y| {
            let mut found = false;
            layout.pointer_rects(locked, |r| found |= contains(r, x, y));
            found
        };
        for locked in [true, false] {
            assert!(hit(locked, x, y));
            assert!(!hit(locked, b.right - 24.0, y));
            assert_eq!(hit(locked, b.left + 1.0, b.top + 1.0), !locked);
        }
    }

    #[test]
    fn reordered_items_start_from_their_visible_positions() {
        let mut bar = DockBarConfig::default();
        bar.containers[0].items.clear();
        for executable in ["a.exe", "b.exe", "c.exe"] {
            assert!(bar.containers[0].pin(executable.into()));
        }
        let viewport = [1920.0, 1080.0];
        let mut layout = DockLayout::new(&bar, viewport);
        let old_neighbor = layout.item_center(0, 1);
        let release = layout.item_center(0, 2).map(|axis| axis + 10.0);
        let items = &mut bar.containers[0].items;
        items.rotate_left(1);

        let starts = layout.replace_items(
            &bar,
            viewport,
            Some(ItemPosition {
                item: (0, 0),
                center: release,
            }),
        );
        for start in starts {
            layout.slide_from(start);
        }
        assert_eq!(layout.item_center(0, 0), old_neighbor);
        assert_eq!(layout.item_center(0, 2), release);
        layout.step(Duration::from_millis(40));
        assert_ne!(layout.item_center(0, 0), old_neighbor);
        assert!(layout.active());
        layout.step(Duration::from_secs(2));
        assert_eq!(
            layout.item_center(0, 0),
            center(layout.containers[0].items[0].bounds)
        );
        assert_eq!(
            layout.item_center(0, 2),
            center(layout.containers[0].items[2].bounds)
        );
        assert!(!layout.active());
    }

    #[test]
    fn focus_and_launch_lift_an_icon_then_settle() {
        let mut bar = DockBarConfig {
            edge: DockEdge::Bottom,
            ..Default::default()
        };
        bar.containers[0].items.clear();
        assert!(bar.containers[0].pin("app.exe".into()));
        let mut layout = DockLayout::new(&bar, [1920.0, 1080.0]);
        let idle = layout.item_center(0, 0);
        layout.focus_item(Some((0, 0)));
        layout.step(Duration::from_millis(150));
        assert!(layout.item_center(0, 0)[1] < idle[1] - 4.0);
        layout.focus_item(None);
        layout.bounce_item(0, 0);
        layout.step(Duration::from_millis(45));
        assert!(layout.item_center(0, 0)[1] < idle[1] - 7.0);
        layout.step(Duration::from_secs(2));
        assert_eq!(layout.item_center(0, 0), idle);
        assert!(!layout.active());
    }

    #[test]
    fn insertion_respects_icon_midpoints_and_grid_rows() {
        for (edge, grid) in [
            (DockEdge::Bottom, false),
            (DockEdge::Right, false),
            (DockEdge::Left, true),
        ] {
            let mut bar = DockBarConfig {
                edge,
                ..Default::default()
            };
            let container = &mut bar.containers[0];
            container.items.clear();
            container.columns = grid.then_some(2);
            container.rows = if grid { 2 } else { 1 };
            let empty = DockLayout::new(&bar, [1920.0, 1080.0]);
            let b = empty.containers[0].bounds;
            assert_eq!(
                empty
                    .insertion((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0)
                    .unwrap()
                    .index,
                0
            );
            for name in ["a.exe", "b.exe", "c.exe"] {
                assert!(bar.containers[0].pin(name.into()));
            }
            let layout = DockLayout::new(&bar, [1920.0, 1080.0]);
            let b = layout.containers[0].items[2].bounds;
            let (x, y) = ((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0);
            let (before, after) = if is_vertical(edge) && !grid {
                ((x, y - 2.0), (x, y + 2.0))
            } else {
                ((x - 2.0, y), (x + 2.0, y))
            };
            assert_eq!(layout.insertion(before.0, before.1).unwrap().index, 2);
            assert_eq!(layout.insertion(after.0, after.1).unwrap().index, 3);
        }
    }

    #[test]
    fn parabolic_magnification_is_continuous_symmetric_and_bounded() {
        assert_eq!(magnification(0.0, 100.0, 1.5), 1.5);
        assert_eq!(magnification(50.0, 100.0, 1.5), 1.375);
        assert_eq!(magnification(-50.0, 100.0, 1.5), 1.375);
        assert_eq!(magnification(100.0, 100.0, 1.5), 1.0);
        assert_eq!(magnification(110.0, 100.0, 1.5), 1.0);
    }

    #[test]
    fn reserved_slots_grow_by_one_icon_and_gap_on_either_axis() {
        for edge in [DockEdge::Bottom, DockEdge::Right] {
            let mut bar = DockBarConfig {
                edge,
                ..Default::default()
            };
            bar.containers[0].slot_count = Some(2);
            let mut layout = DockLayout::new(&bar, [1920.0, 1080.0]);
            let vertical = is_vertical(edge);
            let extent = |bounds: D2D_RECT_F| {
                if vertical {
                    bounds.bottom - bounds.top
                } else {
                    bounds.right - bounds.left
                }
            };
            let first = layout.containers[0].bounds;
            assert_eq!(
                extent(first),
                2.0 * bar.icon_size + bar.containers[0].spacing + 2.0 * INSET
            );
            assert_eq!(
                layout.resize_edge(first.left + 1.0, first.top + 1.0),
                Some((0, ResizeEdges { x: -1, y: -1 }))
            );
            layout.containers[0].style.slot_count = Some(3);
            layout.reflow(edge, [1920.0, 1080.0]);
            let resized = layout.containers[0].bounds;
            assert_eq!(extent(resized) - extent(first), layout.slot_step(0));
            assert_eq!(
                layout.hit(resized.right - 2.0, resized.bottom - 2.0),
                Some((0, None))
            );
            assert_eq!(
                layout.resize_edge(resized.right - 1.0, resized.bottom - 1.0),
                Some((0, ResizeEdges { x: 1, y: 1 }))
            );
        }
    }

    #[test]
    fn grid_hit_tracks_the_nearest_center_during_fast_sweeps() {
        let mut bar = lumi_core::config::Dock::default().bars.remove(0);
        let style = &mut bar.containers[0];
        style.columns = Some(6);
        style.rows = 2;
        style.material = DockMaterial::MultiGrid;
        style.items.resize(12, style.items[0].clone());
        let mut layout = DockLayout::new(&bar, [1920.0, 1080.0]);
        for n in 0..120 {
            let i = n * 7 % 12;
            let b = layout.containers[0].items[i].bounds;
            let x = (b.left + b.right) * 0.5;
            let y = (b.top + b.bottom) * 0.5;
            layout.track(Some((x, y)));
            layout.step(Duration::from_millis(16));
            assert_eq!(layout.hit(x, y), Some((0, Some(i))));
        }
        let items = &mut layout.containers[0].items;
        let b = items[1].bounds;
        items[0].bounds.right = b.right;
        assert_eq!(layout.hit(b.right - 1.0, b.top + 2.0), Some((0, Some(1))));
    }

    #[test]
    fn multigrid_fits_and_keeps_cell_hit_targets() {
        let mut bar = lumi_core::config::Dock::default().bars.remove(0);
        let style = &mut bar.containers[0];
        style.material = DockMaterial::MultiGrid;
        style.rows = 2;
        style.columns = Some(6);
        let app = style.items[0].clone();
        style.items.resize(12, app);
        let mut layout = DockLayout::new(&bar, [230.0, 96.0]);
        assert!(layout.size()[0] <= 230.001 && layout.size()[1] <= 96.001);
        assert_eq!(layout.containers[0].dimensions(DockEdge::Bottom), [6, 2]);
        let first = layout.containers[0].items[0].bounds;
        let center = ((first.left + first.right) / 2.0, (first.top + first.bottom) / 2.0);
        layout.track(Some(center));
        layout.step(Duration::from_millis(60));
        assert_eq!(layout.hit(center.0, center.1), Some((0, Some(0))));
        assert!(layout.containers[0].items[6].spring.position() > 1.0);
    }

    #[test]
    fn capsules_are_independent_and_springs_settle_after_hover() {
        let config = lumi_core::config::Dock::default();
        for edge in [DockEdge::Bottom, DockEdge::Right] {
            let mut bar = DockBarConfig {
                edge,
                ..config.bars[0].clone()
            };
            bar.containers.push(DockContainerConfig::default());
            let mut layout = DockLayout::new(&bar, [1920.0, 1080.0]);
            let first = layout.containers[0].items[0].bounds;
            let second = layout.containers[1].bounds;
            if is_vertical(edge) {
                assert!(first.bottom < second.top);
            } else {
                assert!(first.right < second.left);
            }
            layout.track(Some((
                (first.left + first.right) / 2.0,
                (first.top + first.bottom) / 2.0,
            )));
            layout.step(Duration::from_millis(60));
            assert!(layout.active());
            layout.track(None);
            layout.step(Duration::from_secs(2));
            assert!(!layout.active());
        }
    }

    #[test]
    fn linear_magnification_follows_pointer_on_the_next_frame() {
        for edge in [DockEdge::Bottom, DockEdge::Right] {
            let mut bar = DockBarConfig {
                edge,
                ..DockBarConfig::default()
            };
            bar.containers[0].items = vec![DockItemConfig::App {
                target: "example.exe".into(),
                label: String::new(),
            }; 5];
            let mut layout = DockLayout::new(&bar, [1920.0, 1080.0]);
            let center = |index: usize| {
                let b = layout.containers[0].items[index].bounds;
                ((b.left + b.right) / 2.0, (b.top + b.bottom) / 2.0)
            };
            let first = center(0);
            let last = center(4);
            let scale = |layout: &DockLayout, index: usize| {
                layout.containers[0].items[index].spring.position()
            };
            let frame = Duration::from_millis(7);
            let settle = Duration::from_secs(2);

            layout.track(Some(first));
            layout.step(frame);
            assert!((1.0..bar.magnification).contains(&scale(&layout, 0)));
            assert!(scale(&layout, 0) > 1.0);
            layout.step(settle);
            assert!(!layout.active());

            layout.track(Some(last));
            assert!(layout.active());
            layout.step(frame);
            assert_eq!(scale(&layout, 0), 1.0);
            assert_eq!(scale(&layout, 4), bar.magnification);
            assert!(!layout.active());

            layout.track(Some(first));
            layout.step(frame);
            assert_eq!(scale(&layout, 0), bar.magnification);

            layout.track(None);
            layout.step(frame);
            assert!(scale(&layout, 0) > 1.0);
            layout.step(settle);
            assert_eq!(scale(&layout, 0), 1.0);
            assert!(!layout.active());
        }
    }
}
