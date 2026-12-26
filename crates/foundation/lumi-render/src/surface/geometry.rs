//! G2 连续曲率超椭圆（Squircle）几何构造与嵌套卡片同心圆角计算。
//!
//! 1:1 对齐定稿 `prototype/widgets-studio/materials.js` 的三段式超椭圆算法
//! （三次贝塞尔平滑过渡 + 精确圆弧核心 + 对称三次贝塞尔），同时提供：
//! - 嵌套卡片同心圆角契约：`concentric_radius` / `concentric_inner_radius`
//! - Direct2D `ID2D1PathGeometry` 构造与设备级 LRU 缓存
//! - 供 Win32 DWM `CreatePolygonRgn` 使用的同源超椭圆轮廓采样

use std::collections::VecDeque;
use std::f32::consts::FRAC_PI_4;

use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D_SIZE_F, D2D1_BEZIER_SEGMENT, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED},
        D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_SMALL, D2D1_SWEEP_DIRECTION_CLOCKWISE, ID2D1Factory,
        ID2D1PathGeometry,
    },
    core::Result,
};

/// 默认 G2 超椭圆平滑系数（Apple / Figma 60% 连续曲率）。
pub const DEFAULT_SQUIRCLE_SMOOTHING: f32 = 0.6;

/// 超椭圆几何缓存上限（覆盖 9+ 桌面组件 + Dock 容器 + 嵌套子卡 + 描边，零每帧重复分配）。
const SQUIRCLE_CACHE_LIMIT: usize = 96;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct SquircleCacheKey {
    left_q: i32,
    top_q: i32,
    right_q: i32,
    bottom_q: i32,
    radius_q: i32,
    smoothing_q: i32,
}

impl SquircleCacheKey {
    pub(crate) fn new(bounds: D2D_RECT_F, radius: f32, smoothing: f32) -> Self {
        let q = |v: f32| (v * 10.0).round() as i32;
        Self {
            left_q: q(bounds.left),
            top_q: q(bounds.top),
            right_q: q(bounds.right),
            bottom_q: q(bounds.bottom),
            radius_q: q(radius),
            smoothing_q: (smoothing * 100.0).round() as i32,
        }
    }
}

#[derive(Default)]
pub(crate) struct SquircleCache {
    entries: VecDeque<(SquircleCacheKey, ID2D1PathGeometry)>,
}

impl SquircleCache {
    pub(crate) fn get(&self, key: SquircleCacheKey) -> Option<ID2D1PathGeometry> {
        self.entries
            .iter()
            .rev()
            .find(|(k, _)| *k == key)
            .map(|(_, geo)| geo.clone())
    }

    pub(crate) fn insert(&mut self, key: SquircleCacheKey, geo: ID2D1PathGeometry) {
        if self.entries.len() >= SQUIRCLE_CACHE_LIMIT {
            self.entries.pop_front();
        }
        self.entries.push_back((key, geo));
    }
}

/// 同心圆角计算：`r_inner = max(min_radius, r_outer - inset)`。
///
/// 当外层卡片包含内层卡片、描边或高光轨道时，按两层之间的内边距做等距同心扣减，
/// 保证双圆角视觉曲率中心完全重合、无视觉挤压或过锐失衡。
#[inline]
pub fn concentric_radius(outer_radius: f32, inset: f32, min_radius: f32) -> f32 {
    if outer_radius <= 0.0 {
        return 0.0;
    }
    let min_r = min_radius.max(0.0).min(outer_radius);
    (outer_radius - inset.max(0.0)).max(min_r)
}

/// 按外层容器与内嵌子卡片的实际矩形几何自动计算同心圆角半径。
///
/// 取内嵌子卡片距离外层四边的最小贴合边距作为同心扣减量，同时限制不超过子卡片短边的 44%
/// 以防窄胶囊或小徽标几何过弯。
pub fn concentric_inner_radius(
    outer_bounds: D2D_RECT_F,
    outer_radius: f32,
    inner_bounds: D2D_RECT_F,
    min_radius: f32,
) -> f32 {
    let inner_w = (inner_bounds.right - inner_bounds.left).max(0.0);
    let inner_h = (inner_bounds.bottom - inner_bounds.top).max(0.0);
    if outer_radius <= 0.0 || inner_w <= 0.0 || inner_h <= 0.0 {
        return 0.0;
    }
    let pad_l = (inner_bounds.left - outer_bounds.left).max(0.0);
    let pad_r = (outer_bounds.right - inner_bounds.right).max(0.0);
    let pad_t = (inner_bounds.top - outer_bounds.top).max(0.0);
    let pad_b = (outer_bounds.bottom - inner_bounds.bottom).max(0.0);

    // 水平方向取左右较贴边的一侧，垂直方向取上下较贴边的一侧，二者再取较小值作为角部真实边距。
    let edge_inset = pad_l.min(pad_r).min(pad_t.min(pad_b));
    let max_inner_r = (inner_w.min(inner_h) * 0.44).max(min_radius.min(inner_w.min(inner_h) * 0.5));
    concentric_radius(outer_radius, edge_inset, min_radius).min(max_inner_r)
}

/// 等距内缩矩形。
#[inline]
pub fn inset_rect(b: D2D_RECT_F, delta: f32) -> D2D_RECT_F {
    let cx = (b.left + b.right) * 0.5;
    let cy = (b.top + b.bottom) * 0.5;
    let left = (b.left + delta).min(cx);
    let right = (b.right - delta).max(cx);
    let top = (b.top + delta).min(cy);
    let bottom = (b.bottom - delta).max(cy);
    D2D_RECT_F {
        left,
        top,
        right,
        bottom,
    }
}

/// 三段式 G2 超椭圆几何参数。
#[derive(Clone, Copy, Debug)]
pub struct SquircleParams {
    pub r: f32,
    pub p: f32,
    pub c1: f32,
    pub c2: f32,
    pub ax: f32,
    pub ay: f32,
}

impl SquircleParams {
    pub fn compute(width: f32, height: f32, radius: f32, smoothing: f32) -> Option<Self> {
        let min_dim = width.min(height);
        if min_dim < 2.0 || radius <= 0.5 {
            return None;
        }
        let max_r = (min_dim * 0.44).max(1.0);
        let r = radius.clamp(1.0, max_r);
        let s = smoothing.clamp(0.08, 0.82);

        let theta = FRAC_PI_4 * s;
        let (sin_t, cos_t) = theta.sin_cos();
        let tan_t = theta.tan();

        let ax = r * (1.0 - sin_t);
        let ay = r * (1.0 - cos_t);
        let tx = ax + ay / tan_t;
        let leg = ay / sin_t;
        let p = (tx + leg * 1.85).min(min_dim * 0.48);
        let c1 = tx + (p - tx) * 0.45;
        let c2 = tx;

        Some(Self {
            r,
            p,
            c1,
            c2,
            ax,
            ay,
        })
    }
}

/// 构造精确三段式 G2 连续曲率超椭圆 `ID2D1PathGeometry`。
pub fn build_squircle_geometry(
    factory: &ID2D1Factory,
    bounds: D2D_RECT_F,
    radius: f32,
    smoothing: f32,
) -> Result<ID2D1PathGeometry> {
    let x0 = bounds.left;
    let y0 = bounds.top;
    let x1 = bounds.right;
    let y1 = bounds.bottom;
    let w = (x1 - x0).max(0.0);
    let h = (y1 - y0).max(0.0);

    let pt = |x: f32, y: f32| D2D_POINT_2F { x, y };
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        if let Some(sp) = SquircleParams::compute(w, h, radius, smoothing) {
            let arc_size = D2D_SIZE_F {
                width: sp.r,
                height: sp.r,
            };
            let arc = |end: D2D_POINT_2F| D2D1_ARC_SEGMENT {
                point: end,
                size: arc_size,
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: D2D1_ARC_SIZE_SMALL,
            };
            let bez = |p1: D2D_POINT_2F, p2: D2D_POINT_2F, p3: D2D_POINT_2F| D2D1_BEZIER_SEGMENT {
                point1: p1,
                point2: p2,
                point3: p3,
            };

            // 顶边 → 右上角
            sink.BeginFigure(pt(x0 + sp.p, y0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(pt(x1 - sp.p, y0));
            sink.AddBezier(&bez(
                pt(x1 - sp.c1, y0),
                pt(x1 - sp.c2, y0),
                pt(x1 - sp.ax, y0 + sp.ay),
            ));
            sink.AddArc(&arc(pt(x1 - sp.ay, y0 + sp.ax)));
            sink.AddBezier(&bez(
                pt(x1, y0 + sp.c2),
                pt(x1, y0 + sp.c1),
                pt(x1, y0 + sp.p),
            ));

            // 右边 → 右下角
            sink.AddLine(pt(x1, y1 - sp.p));
            sink.AddBezier(&bez(
                pt(x1, y1 - sp.c1),
                pt(x1, y1 - sp.c2),
                pt(x1 - sp.ay, y1 - sp.ax),
            ));
            sink.AddArc(&arc(pt(x1 - sp.ax, y1 - sp.ay)));
            sink.AddBezier(&bez(
                pt(x1 - sp.c2, y1),
                pt(x1 - sp.c1, y1),
                pt(x1 - sp.p, y1),
            ));

            // 底边 → 左下角
            sink.AddLine(pt(x0 + sp.p, y1));
            sink.AddBezier(&bez(
                pt(x0 + sp.c1, y1),
                pt(x0 + sp.c2, y1),
                pt(x0 + sp.ax, y1 - sp.ay),
            ));
            sink.AddArc(&arc(pt(x0 + sp.ay, y1 - sp.ax)));
            sink.AddBezier(&bez(
                pt(x0, y1 - sp.c2),
                pt(x0, y1 - sp.c1),
                pt(x0, y1 - sp.p),
            ));

            // 左边 → 左上角
            sink.AddLine(pt(x0, y0 + sp.p));
            sink.AddBezier(&bez(
                pt(x0, y0 + sp.c1),
                pt(x0, y0 + sp.c2),
                pt(x0 + sp.ay, y0 + sp.ax),
            ));
            sink.AddArc(&arc(pt(x0 + sp.ax, y0 + sp.ay)));
            sink.AddBezier(&bez(
                pt(x0 + sp.c2, y0),
                pt(x0 + sp.c1, y0),
                pt(x0 + sp.p, y0),
            ));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        } else {
            sink.BeginFigure(pt(x0, y0), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLine(pt(x1, y0));
            sink.AddLine(pt(x1, y1));
            sink.AddLine(pt(x0, y1));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        }
        sink.Close()?;
        Ok(path)
    }
}

/// 采样精确 G2 超椭圆轮廓为多边形顶点（供 Win32 DWM `CreatePolygonRgn` 使用）。
///
/// 与 `build_squircle_geometry` 共享完全相同的三段式数学参数，保证 DWM 实时模糊裁剪区与前景超椭圆边缘严丝合缝。
pub fn sample_squircle_polygon(
    bounds: D2D_RECT_F,
    radius: f32,
    smoothing: f32,
    steps_per_segment: usize,
) -> Vec<[f32; 2]> {
    let x0 = bounds.left;
    let y0 = bounds.top;
    let x1 = bounds.right;
    let y1 = bounds.bottom;
    let w = (x1 - x0).max(0.0);
    let h = (y1 - y0).max(0.0);
    let Some(sp) = SquircleParams::compute(w, h, radius, smoothing) else {
        return vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    };

    let steps = steps_per_segment.clamp(3, 16);
    let mut out = Vec::with_capacity(4 * (3 * steps + 2));

    let push_cubic = |out: &mut Vec<[f32; 2]>,
                      p0: [f32; 2],
                      p1: [f32; 2],
                      p2: [f32; 2],
                      p3: [f32; 2]| {
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let u = 1.0 - t;
            let x = u * u * u * p0[0]
                + 3.0 * u * u * t * p1[0]
                + 3.0 * u * t * t * p2[0]
                + t * t * t * p3[0];
            let y = u * u * u * p0[1]
                + 3.0 * u * u * t * p1[1]
                + 3.0 * u * t * t * p2[1]
                + t * t * t * p3[1];
            out.push([x, y]);
        }
    };

    let push_arc = |out: &mut Vec<[f32; 2]>, center: [f32; 2], a0: f32, a1: f32| {
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let a = a0 + (a1 - a0) * t;
            out.push([center[0] + sp.r * a.cos(), center[1] + sp.r * a.sin()]);
        }
    };

    let s = smoothing.clamp(0.08, 0.82);
    let theta = FRAC_PI_4 * s;
    let half_pi = std::f32::consts::FRAC_PI_2;
    let pi = std::f32::consts::PI;

    // 顶边 → 右上角
    out.push([x0 + sp.p, y0]);
    out.push([x1 - sp.p, y0]);
    push_cubic(
        &mut out,
        [x1 - sp.p, y0],
        [x1 - sp.c1, y0],
        [x1 - sp.c2, y0],
        [x1 - sp.ax, y0 + sp.ay],
    );
    push_arc(
        &mut out,
        [x1 - sp.r, y0 + sp.r],
        -half_pi + theta,
        -theta,
    );
    push_cubic(
        &mut out,
        [x1 - sp.ay, y0 + sp.ax],
        [x1, y0 + sp.c2],
        [x1, y0 + sp.c1],
        [x1, y0 + sp.p],
    );

    // 右边 → 右下角
    out.push([x1, y1 - sp.p]);
    push_cubic(
        &mut out,
        [x1, y1 - sp.p],
        [x1, y1 - sp.c1],
        [x1, y1 - sp.c2],
        [x1 - sp.ay, y1 - sp.ax],
    );
    push_arc(
        &mut out,
        [x1 - sp.r, y1 - sp.r],
        theta,
        half_pi - theta,
    );
    push_cubic(
        &mut out,
        [x1 - sp.ax, y1 - sp.ay],
        [x1 - sp.c2, y1],
        [x1 - sp.c1, y1],
        [x1 - sp.p, y1],
    );

    // 底边 → 左下角
    out.push([x0 + sp.p, y1]);
    push_cubic(
        &mut out,
        [x0 + sp.p, y1],
        [x0 + sp.c1, y1],
        [x0 + sp.c2, y1],
        [x0 + sp.ax, y1 - sp.ay],
    );
    push_arc(
        &mut out,
        [x0 + sp.r, y1 - sp.r],
        half_pi + theta,
        pi - theta,
    );
    push_cubic(
        &mut out,
        [x0 + sp.ay, y1 - sp.ax],
        [x0, y1 - sp.c2],
        [x0, y1 - sp.c1],
        [x0, y1 - sp.p],
    );

    // 左边 → 左上角
    out.push([x0, y0 + sp.p]);
    push_cubic(
        &mut out,
        [x0, y0 + sp.p],
        [x0, y0 + sp.c1],
        [x0, y0 + sp.c2],
        [x0 + sp.ay, y0 + sp.ax],
    );
    push_arc(
        &mut out,
        [x0 + sp.r, y0 + sp.r],
        pi + theta,
        pi + half_pi - theta,
    );
    push_cubic(
        &mut out,
        [x0 + sp.ax, y0 + sp.ay],
        [x0 + sp.c2, y0],
        [x0 + sp.c1, y0],
        [x0 + sp.p, y0],
    );

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concentric_radius_subtracts_inset_and_clamps() {
        assert_eq!(concentric_radius(28.0, 12.0, 4.0), 16.0);
        assert_eq!(concentric_radius(28.0, 26.0, 6.0), 6.0);
        assert_eq!(concentric_radius(0.0, 4.0, 2.0), 0.0);
    }

    #[test]
    fn concentric_inner_radius_tracks_nested_card_padding() {
        let outer = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 352.0,
            bottom: 216.0,
        };
        let inner = D2D_RECT_F {
            left: 16.0,
            top: 16.0,
            right: 336.0,
            bottom: 200.0,
        };
        // 外圆角 28px，内边距 16px → 同心内圆角必须为 12px
        assert!((concentric_inner_radius(outer, 28.0, inner, 4.0) - 12.0).abs() < 0.001);

        // 贴底卡片（左右 22px、底 18px）→ 按最小角距 18px 计算同心内圆角 10px
        let bottom_memo = D2D_RECT_F {
            left: 22.0,
            top: 124.0,
            right: 330.0,
            bottom: 198.0,
        };
        assert!((concentric_inner_radius(outer, 28.0, bottom_memo, 4.0) - 10.0).abs() < 0.001);
    }

    #[test]
    fn sampled_squircle_polygon_stays_within_bounds_and_excludes_sharp_corners() {
        let bounds = D2D_RECT_F {
            left: 10.0,
            top: 20.0,
            right: 210.0,
            bottom: 120.0,
        };
        let pts = sample_squircle_polygon(bounds, 24.0, DEFAULT_SQUIRCLE_SMOOTHING, 6);
        assert!(pts.len() >= 60);
        for [x, y] in &pts {
            assert!(*x >= bounds.left - 0.01 && *x <= bounds.right + 0.01);
            assert!(*y >= bounds.top - 0.01 && *y <= bounds.bottom + 0.01);
            // 绝不能触碰外接矩形四个直角尖端
            let near_tl = (*x - bounds.left) < 2.0 && (*y - bounds.top) < 2.0;
            assert!(!near_tl, "squircle point leaked into sharp top-left corner");
        }
    }
}
