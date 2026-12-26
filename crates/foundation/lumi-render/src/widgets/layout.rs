//! 基于 `taffy` 的桌面组件响应式布局引擎。
//!
//! 按 `WidgetSizeClass` 与实际卡片尺寸计算统一的内边距、间距、主内容区、顶栏/主体/底栏、
//! 双栏分列与网格单元，并与 `crate::surface::concentric_radius` 联动保证同心圆角。

use lumi_core::desktop_layout::WidgetSizeClass;
use taffy::{
    AvailableSpace, Dimension, Display, FlexDirection, Layout, LengthPercentage,
    LengthPercentageAuto, Rect, Size, Style, TaffyTree,
};
use windows::Win32::Graphics::Direct2D::Common::D2D_RECT_F;

use crate::surface::{concentric_inner_radius, concentric_radius};

/// 单张卡片按标准尺寸档位计算出的统一布局骨架。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CardLayoutMetrics {
    pub size_class: WidgetSizeClass,
    pub outer: D2D_RECT_F,
    pub outer_radius: f32,
    pub padding: f32,
    pub gap: f32,
    /// `content` 内层子表面相对于 `outer` 的默认同心圆角半径。
    pub inner_radius: f32,
    /// 扣除统一 `padding` 后的完整内容区域。
    pub content: D2D_RECT_F,
    /// 顶部标题/操作栏区域。
    pub header: D2D_RECT_F,
    /// 中部主展示区域。
    pub body: D2D_RECT_F,
    /// 底部信息/操作条区域。
    pub footer: D2D_RECT_F,
    /// `content` 左右等分双栏区域。
    pub columns: [D2D_RECT_F; 2],
}

impl CardLayoutMetrics {
    /// 计算任意内嵌矩形相对于外层卡片的精确同心圆角半径。
    pub fn inner_radius_for(&self, inner: D2D_RECT_F) -> f32 {
        concentric_inner_radius(self.outer, self.outer_radius, inner, 6.0)
    }
}

/// 按尺寸档位返回标准外层 G2 超椭圆圆角半径。
pub fn card_outer_radius(size_class: WidgetSizeClass, width: f32, height: f32) -> f32 {
    let base: f32 = match size_class {
        WidgetSizeClass::Banner => 22.0,
        WidgetSizeClass::Small => 24.0,
        WidgetSizeClass::Medium | WidgetSizeClass::Square => 26.0,
        WidgetSizeClass::Wide => 28.0,
    };
    base.min(width.min(height) * 0.45).max(8.0)
}

/// 按尺寸档位返回标准 `(padding, gap, default_header_h, default_footer_h)`。
pub const fn size_class_tokens(size_class: WidgetSizeClass) -> (f32, f32, f32, f32) {
    match size_class {
        WidgetSizeClass::Banner => (12.0, 8.0, 20.0, 18.0),
        WidgetSizeClass::Small => (14.0, 8.0, 22.0, 20.0),
        WidgetSizeClass::Medium => (16.0, 10.0, 24.0, 22.0),
        WidgetSizeClass::Square => (18.0, 12.0, 28.0, 26.0),
        WidgetSizeClass::Wide => (18.0, 14.0, 26.0, 24.0),
    }
}

#[inline]
fn layout_to_rect(origin_x: f32, origin_y: f32, l: &Layout) -> D2D_RECT_F {
    let left = origin_x + l.location.x;
    let top = origin_y + l.location.y;
    D2D_RECT_F {
        left,
        top,
        right: left + l.size.width.max(0.0),
        bottom: top + l.size.height.max(0.0),
    }
}

/// 按 `WidgetSizeClass` 和卡片宽高，用 `taffy` 一次性求解标准容器几何。
pub fn compute_card_layout(
    size_class: WidgetSizeClass,
    width: f32,
    height: f32,
) -> CardLayoutMetrics {
    let (_, _, default_header_h, default_footer_h) = size_class_tokens(size_class);
    compute_card_layout_with_bars(
        size_class,
        width,
        height,
        default_header_h,
        default_footer_h,
    )
}

/// 自定义顶栏/底栏高度求解卡片布局（高度传入 `0.0` 时该栏折叠不占空间）。
pub fn compute_card_layout_with_bars(
    size_class: WidgetSizeClass,
    width: f32,
    height: f32,
    header_h: f32,
    footer_h: f32,
) -> CardLayoutMetrics {
    let w = width.max(1.0);
    let h = height.max(1.0);
    let (base_pad, base_gap, _, _) = size_class_tokens(size_class);
    let padding = base_pad.min(w * 0.2).min(h * 0.2);
    let gap = base_gap.min(w * 0.1).min(h * 0.1);
    let outer = D2D_RECT_F {
        left: 0.0,
        top: 0.0,
        right: w,
        bottom: h,
    };
    let outer_radius = card_outer_radius(size_class, w, h);
    let inner_radius = concentric_radius(outer_radius, padding, 6.0);

    let mut tree: TaffyTree<()> = TaffyTree::new();
    tree.disable_rounding();
    let header_node = tree
        .new_leaf(Style {
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Length(header_h.max(0.0)),
            },
            flex_shrink: 0.0,
            ..Default::default()
        })
        .expect("taffy leaf");
    let body_node = tree
        .new_leaf(Style {
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Auto,
            },
            flex_grow: 1.0,
            flex_shrink: 1.0,
            ..Default::default()
        })
        .expect("taffy leaf");
    let footer_node = tree
        .new_leaf(Style {
            size: Size {
                width: Dimension::Percent(1.0),
                height: Dimension::Length(footer_h.max(0.0)),
            },
            flex_shrink: 0.0,
            ..Default::default()
        })
        .expect("taffy leaf");

    let mut children = Vec::with_capacity(3);
    if header_h > 0.0 {
        children.push(header_node);
    }
    children.push(body_node);
    if footer_h > 0.0 {
        children.push(footer_node);
    }

    let content_node = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Column,
                size: Size {
                    width: Dimension::Percent(1.0),
                    height: Dimension::Percent(1.0),
                },
                gap: Size {
                    width: LengthPercentage::Length(0.0),
                    height: LengthPercentage::Length(gap),
                },
                ..Default::default()
            },
            &children,
        )
        .expect("taffy content");

    let root = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                size: Size {
                    width: Dimension::Length(w),
                    height: Dimension::Length(h),
                },
                padding: Rect {
                    left: LengthPercentage::Length(padding),
                    right: LengthPercentage::Length(padding),
                    top: LengthPercentage::Length(padding),
                    bottom: LengthPercentage::Length(padding),
                },
                ..Default::default()
            },
            &[content_node],
        )
        .expect("taffy root");

    let _ = tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
    );

    let content_layout = tree.layout(content_node).copied().unwrap_or_default();
    let content = layout_to_rect(0.0, 0.0, &content_layout);
    let header = if header_h > 0.0 {
        layout_to_rect(
            content.left,
            content.top,
            tree.layout(header_node).unwrap_or(&Layout::new()),
        )
    } else {
        D2D_RECT_F {
            left: content.left,
            top: content.top,
            right: content.right,
            bottom: content.top,
        }
    };
    let body = layout_to_rect(
        content.left,
        content.top,
        tree.layout(body_node).unwrap_or(&Layout::new()),
    );
    let footer = if footer_h > 0.0 {
        layout_to_rect(
            content.left,
            content.top,
            tree.layout(footer_node).unwrap_or(&Layout::new()),
        )
    } else {
        D2D_RECT_F {
            left: content.left,
            top: content.bottom,
            right: content.right,
            bottom: content.bottom,
        }
    };

    let cols = split_horizontal(content, &[1.0, 1.0], gap);
    let columns = [cols[0], cols[1]];

    CardLayoutMetrics {
        size_class,
        outer,
        outer_radius,
        padding,
        gap,
        inner_radius,
        content,
        header,
        body,
        footer,
        columns,
    }
}

/// 用 `taffy` 水平 Flex 按权重切分矩形。
pub fn split_horizontal(rect: D2D_RECT_F, weights: &[f32], gap: f32) -> Vec<D2D_RECT_F> {
    split_flex(rect, weights, gap, FlexDirection::Row)
}

/// 用 `taffy` 垂直 Flex 按权重切分矩形。
pub fn split_vertical(rect: D2D_RECT_F, weights: &[f32], gap: f32) -> Vec<D2D_RECT_F> {
    split_flex(rect, weights, gap, FlexDirection::Column)
}

fn split_flex(
    rect: D2D_RECT_F,
    weights: &[f32],
    gap: f32,
    direction: FlexDirection,
) -> Vec<D2D_RECT_F> {
    if weights.is_empty() {
        return Vec::new();
    }
    let w = (rect.right - rect.left).max(0.0);
    let h = (rect.bottom - rect.top).max(0.0);
    let mut tree: TaffyTree<()> = TaffyTree::new();
    tree.disable_rounding();
    let mut nodes = Vec::with_capacity(weights.len());
    for &weight in weights {
        let node = tree
            .new_leaf(Style {
                flex_grow: weight.max(0.01),
                flex_shrink: 1.0,
                flex_basis: Dimension::Length(0.0),
                size: match direction {
                    FlexDirection::Row => Size {
                        width: Dimension::Auto,
                        height: Dimension::Percent(1.0),
                    },
                    _ => Size {
                        width: Dimension::Percent(1.0),
                        height: Dimension::Auto,
                    },
                },
                ..Default::default()
            })
            .expect("taffy split leaf");
        nodes.push(node);
    }
    let root = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: direction,
                size: Size {
                    width: Dimension::Length(w),
                    height: Dimension::Length(h),
                },
                gap: Size {
                    width: LengthPercentage::Length(if direction == FlexDirection::Row {
                        gap.max(0.0)
                    } else {
                        0.0
                    }),
                    height: LengthPercentage::Length(if direction == FlexDirection::Column {
                        gap.max(0.0)
                    } else {
                        0.0
                    }),
                },
                ..Default::default()
            },
            &nodes,
        )
        .expect("taffy split root");
    let _ = tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
    );
    nodes
        .into_iter()
        .map(|n| layout_to_rect(rect.left, rect.top, tree.layout(n).unwrap_or(&Layout::new())))
        .collect()
}

/// 左侧固定宽 + 右侧自适应填充（适用于封面+曲目信息、表盘+右侧数据等）。
pub fn split_columns_fixed_left(
    rect: D2D_RECT_F,
    left_width: f32,
    gap: f32,
) -> (D2D_RECT_F, D2D_RECT_F) {
    let w = (rect.right - rect.left).max(0.0);
    let h = (rect.bottom - rect.top).max(0.0);
    let mut tree: TaffyTree<()> = TaffyTree::new();
    tree.disable_rounding();
    let left_node = tree
        .new_leaf(Style {
            size: Size {
                width: Dimension::Length(left_width.clamp(0.0, w)),
                height: Dimension::Percent(1.0),
            },
            flex_shrink: 0.0,
            ..Default::default()
        })
        .expect("taffy left");
    let right_node = tree
        .new_leaf(Style {
            flex_grow: 1.0,
            flex_shrink: 1.0,
            flex_basis: Dimension::Length(0.0),
            size: Size {
                width: Dimension::Auto,
                height: Dimension::Percent(1.0),
            },
            ..Default::default()
        })
        .expect("taffy right");
    let root = tree
        .new_with_children(
            Style {
                display: Display::Flex,
                flex_direction: FlexDirection::Row,
                size: Size {
                    width: Dimension::Length(w),
                    height: Dimension::Length(h),
                },
                gap: Size {
                    width: LengthPercentage::Length(gap.max(0.0)),
                    height: LengthPercentage::Length(0.0),
                },
                ..Default::default()
            },
            &[left_node, right_node],
        )
        .expect("taffy fixed-left root");
    let _ = tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
    );
    (
        layout_to_rect(
            rect.left,
            rect.top,
            tree.layout(left_node).unwrap_or(&Layout::new()),
        ),
        layout_to_rect(
            rect.left,
            rect.top,
            tree.layout(right_node).unwrap_or(&Layout::new()),
        ),
    )
}

/// 用 `taffy` CSS Grid 生成 `cols × rows` 规则网格单元（行优先顺序，适用于日历、多仪表盘等）。
pub fn grid_cells(
    rect: D2D_RECT_F,
    cols: usize,
    rows: usize,
    col_gap: f32,
    row_gap: f32,
) -> Vec<D2D_RECT_F> {
    if cols == 0 || rows == 0 {
        return Vec::new();
    }
    let w = (rect.right - rect.left).max(0.0);
    let h = (rect.bottom - rect.top).max(0.0);
    let count = cols * rows;
    let mut tree: TaffyTree<()> = TaffyTree::new();
    tree.disable_rounding();
    let mut nodes = Vec::with_capacity(count);
    for _ in 0..count {
        let node = tree
            .new_leaf(Style {
                size: Size {
                    width: Dimension::Auto,
                    height: Dimension::Auto,
                },
                margin: Rect {
                    left: LengthPercentageAuto::Length(0.0),
                    right: LengthPercentageAuto::Length(0.0),
                    top: LengthPercentageAuto::Length(0.0),
                    bottom: LengthPercentageAuto::Length(0.0),
                },
                ..Default::default()
            })
            .expect("taffy grid cell");
        nodes.push(node);
    }
    let root = tree
        .new_with_children(
            Style {
                display: Display::Grid,
                size: Size {
                    width: Dimension::Length(w),
                    height: Dimension::Length(h),
                },
                grid_template_columns: vec![taffy::prelude::fr(1.0_f32); cols],
                grid_template_rows: vec![taffy::prelude::fr(1.0_f32); rows],
                gap: Size {
                    width: LengthPercentage::Length(col_gap.max(0.0)),
                    height: LengthPercentage::Length(row_gap.max(0.0)),
                },
                ..Default::default()
            },
            &nodes,
        )
        .expect("taffy grid root");
    let _ = tree.compute_layout(
        root,
        Size {
            width: AvailableSpace::Definite(w),
            height: AvailableSpace::Definite(h),
        },
    );
    nodes
        .into_iter()
        .map(|n| layout_to_rect(rect.left, rect.top, tree.layout(n).unwrap_or(&Layout::new())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn card_layout_respects_padding_gap_and_concentric_radius() {
        for sc in WidgetSizeClass::ALL {
            let [w, h] = sc.base_dimensions();
            let m = compute_card_layout(sc, w, h);
            assert!((m.content.left - m.padding).abs() < 0.01);
            assert!((m.content.right - (w - m.padding)).abs() < 0.01);
            assert!((m.content.top - m.padding).abs() < 0.01);
            assert!((m.content.bottom - (h - m.padding)).abs() < 0.01);
            assert!(m.body.top >= m.header.bottom - 0.01);
            assert!(m.footer.top >= m.body.bottom - 0.01);
            assert!(m.columns[1].left >= m.columns[0].right + m.gap - 0.05);
            assert!(m.inner_radius > 0.0 && m.inner_radius <= m.outer_radius);
        }
    }

    #[test]
    fn split_and_grid_produce_exact_non_overlapping_rects() {
        let box_r = D2D_RECT_F {
            left: 10.0,
            top: 20.0,
            right: 310.0,
            bottom: 200.0,
        };
        let cols = split_horizontal(box_r, &[1.0, 2.0], 12.0);
        assert_eq!(cols.len(), 2);
        let w0 = cols[0].right - cols[0].left;
        let w1 = cols[1].right - cols[1].left;
        assert!((w0 * 2.0 - w1).abs() < 0.5);
        assert!((cols[1].left - cols[0].right - 12.0).abs() < 0.2);

        let (fixed, rest) = split_columns_fixed_left(box_r, 80.0, 10.0);
        assert!(((fixed.right - fixed.left) - 80.0).abs() < 0.2);
        assert!(((rest.right - rest.left) - 210.0).abs() < 0.2);

        let cells = grid_cells(box_r, 7, 6, 2.0, 2.0);
        assert_eq!(cells.len(), 42);
        assert!((cells[0].left - 10.0).abs() < 0.1);
        assert!((cells[41].right - 310.0).abs() < 0.5);
        assert!((cells[41].bottom - 200.0).abs() < 0.5);
    }
}
