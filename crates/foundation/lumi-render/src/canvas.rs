use std::{
    cell::RefCell,
    mem::ManuallyDrop,
    sync::{Arc, OnceLock, Weak},
};

use lumi_core::event::ArtworkBitmap;

use crate::device::Device;

use windows::{
    Foundation::Numerics::Matrix3x2,
    Win32::Graphics::{
        Direct2D::{Common::*, *},
        DirectWrite::*,
        Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    },
    core::{Error, HRESULT, Interface, PCWSTR, Result, w},
};

pub(crate) struct ArtworkCache {
    source: Weak<ArtworkBitmap>,
    bitmap: ID2D1Bitmap1,
}

const IDENTITY: Matrix3x2 = Matrix3x2 {
    M11: 1.0,
    M12: 0.0,
    M21: 0.0,
    M22: 1.0,
    M31: 0.0,
    M32: 0.0,
};

/// 无缝话泡弧尾朝向（弧尾与主体圆角矩形合并为单一闭合路径，零接缝）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BubbleTail {
    None,
    /// 左上角向左上弯曲（岛在上方、气泡在下方且左对齐指表情）。
    TopLeft,
    /// 右上角向右上弯曲（岛在上方右避让镜像）。
    TopRight,
    /// 左下角向左下弯曲（岛在底部、气泡在上方）。
    BottomLeft,
    /// 右下角向右下弯曲（岛在底部右避让镜像）。
    BottomRight,
    /// 左下角向左弯曲（气泡在岛右侧翼，尾巴指向左侧岛体）。
    SideLeft,
    /// 右下角向右弯曲（气泡在岛左侧翼，尾巴指向右侧岛体）。
    SideRight,
}

pub struct Canvas<'a> {
    device: &'a Device,
    context: &'a ID2D1DeviceContext,
    write: &'a IDWriteFactory,
    font_family: RefCell<Option<Vec<u16>>>,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(device: &'a Device) -> Self {
        Self {
            device,
            context: &device.context,
            write: &device.write,
            font_family: RefCell::new(None),
        }
    }

    /// 在当前绘制作用域内临时覆盖字体族；传入 `None`、`"auto"` 或未安装字体时回退到系统默认字体。
    pub fn with_font_family<T>(
        &self,
        family: Option<&str>,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let next = family.and_then(|name| resolve_font_family(self.write, name));
        let previous = self.font_family.replace(next);
        let result = draw();
        self.font_family.replace(previous);
        result
    }

    pub fn with_translation<T>(
        &self,
        x: f32,
        y: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let mut previous = IDENTITY;
        unsafe {
            self.context.GetTransform(&mut previous);
            self.context.SetTransform(&Matrix3x2 {
                M31: previous.M31 + x * previous.M11 + y * previous.M21,
                M32: previous.M32 + x * previous.M12 + y * previous.M22,
                ..previous
            });
        }
        let result = draw();
        unsafe { self.context.SetTransform(&previous) };
        result
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_jelly_transform<T>(
        &self,
        pivot_x: f32,
        pivot_y: f32,
        scale_x: f32,
        scale_y: f32,
        skew_x: f32,
        skew_y: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let local = Matrix3x2 {
            M11: scale_x,
            M12: skew_y,
            M21: skew_x,
            M22: scale_y,
            M31: pivot_x * (1.0 - scale_x) - pivot_y * skew_x,
            M32: pivot_y * (1.0 - scale_y) - pivot_x * skew_y,
        };
        let mut previous = IDENTITY;
        unsafe {
            self.context.GetTransform(&mut previous);
            let combined = Matrix3x2 {
                M11: local.M11 * previous.M11 + local.M12 * previous.M21,
                M12: local.M11 * previous.M12 + local.M12 * previous.M22,
                M21: local.M21 * previous.M11 + local.M22 * previous.M21,
                M22: local.M21 * previous.M12 + local.M22 * previous.M22,
                M31: local.M31 * previous.M11 + local.M32 * previous.M21 + previous.M31,
                M32: local.M31 * previous.M12 + local.M32 * previous.M22 + previous.M32,
            };
            self.context.SetTransform(&combined);
        }
        let result = draw();
        unsafe { self.context.SetTransform(&previous) };
        result
    }

    pub fn with_clip<T>(&self, bounds: D2D_RECT_F, draw: impl FnOnce() -> Result<T>) -> Result<T> {
        unsafe {
            self.context
                .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_ALIASED);
        }
        let result = draw();
        unsafe { self.context.PopAxisAlignedClip() };
        result
    }

    pub fn with_opacity(
        &self,
        bounds: D2D_RECT_F,
        opacity: f32,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        self.with_masked_opacity(bounds, opacity, None, draw)
    }

    pub fn with_masked_opacity(
        &self,
        bounds: D2D_RECT_F,
        opacity: f32,
        mask: Option<ID2D1Geometry>,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        if opacity >= 1.0 && mask.is_none() {
            return draw();
        }
        if opacity <= 0.0 {
            return Ok(());
        }
        let parameters = D2D1_LAYER_PARAMETERS1 {
            contentBounds: bounds,
            geometricMask: ManuallyDrop::new(mask),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: IDENTITY,
            opacity,
            ..Default::default()
        };
        unsafe { self.context.PushLayer(&parameters, None::<&ID2D1Layer>) };
        let result = draw();
        unsafe { self.context.PopLayer() };
        drop(ManuallyDrop::into_inner(parameters.geometricMask));
        result
    }

    pub fn rounded_rect_geometry(&self, shape: D2D1_ROUNDED_RECT) -> Result<ID2D1Geometry> {
        unsafe {
            self.context
                .GetFactory()?
                .CreateRoundedRectangleGeometry(&shape)?
                .cast()
        }
    }

    pub fn device_generation(&self) -> u64 {
        self.device.generation
    }

    pub fn artwork_bitmap(&self, artwork: &Arc<ArtworkBitmap>) -> Result<ID2D1Bitmap1> {
        let mut cache = self.device.artwork.borrow_mut();
        if let Some(cached) = &*cache
            && std::ptr::eq(cached.source.as_ptr(), Arc::as_ptr(artwork))
        {
            return Ok(cached.bitmap.clone());
        }
        let bitmap = self.bitmap(
            D2D_SIZE_U {
                width: artwork.width,
                height: artwork.height,
            },
            &artwork.pixels,
        )?;
        *cache = Some(ArtworkCache {
            source: Arc::downgrade(artwork),
            bitmap: bitmap.clone(),
        });
        Ok(bitmap)
    }

    pub fn rounded_bitmap(
        &self,
        bitmap: &ID2D1Bitmap1,
        bounds: D2D_RECT_F,
        radius: f32,
        opacity: f32,
    ) -> Result<()> {
        unsafe {
            let size = bitmap.GetSize();
            let brush = self.context.CreateBitmapBrush(
                bitmap,
                None,
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity,
                    transform: Matrix3x2 {
                        M11: (bounds.right - bounds.left) / size.width,
                        M22: (bounds.bottom - bounds.top) / size.height,
                        M31: bounds.left,
                        M32: bounds.top,
                        ..IDENTITY
                    },
                }),
            )?;
            self.context.FillRoundedRectangle(
                &D2D1_ROUNDED_RECT {
                    rect: bounds,
                    radiusX: radius,
                    radiusY: radius,
                },
                &brush,
            );
        }
        Ok(())
    }

    pub fn solid_round_rect(&self, rect: D2D1_ROUNDED_RECT, color: D2D1_COLOR_F) -> Result<()> {
        self.solid_round_rects([rect], color)
    }

    pub fn solid_round_rects(
        &self,
        rects: impl IntoIterator<Item = D2D1_ROUNDED_RECT>,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            for rect in rects {
                self.context.FillRoundedRectangle(&rect, &brush);
            }
        }
        Ok(())
    }

    pub fn fill_notch_with_ears(
        &self,
        width: f32,
        height: f32,
        ear: f32,
        radius: f32,
        fill: D2D1_COLOR_F,
    ) -> Result<()> {
        let left = ear;
        let right = width - ear;
        let bottom = height;
        let radius = radius.min(bottom - ear).min((right - left) / 2.0);
        let ear_control = ear * 0.65;
        let corner_control = radius * 0.55;
        let point = |x, y| D2D_POINT_2F { x, y };
        unsafe {
            let path = self.context.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            let curve = |point1, point2, point3| {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1,
                    point2,
                    point3,
                });
            };
            sink.BeginFigure(point(width, 0.0), D2D1_FIGURE_BEGIN_FILLED);
            curve(
                point(width - ear_control, 0.0),
                point(right, ear - ear_control),
                point(right, ear),
            );
            sink.AddLine(point(right, bottom - radius));
            curve(
                point(right, bottom - radius + corner_control),
                point(right - radius + corner_control, bottom),
                point(right - radius, bottom),
            );
            sink.AddLine(point(left + radius, bottom));
            curve(
                point(left + radius - corner_control, bottom),
                point(left, bottom - radius + corner_control),
                point(left, bottom - radius),
            );
            sink.AddLine(point(left, ear));
            curve(
                point(left, ear - ear_control),
                point(ear_control, 0.0),
                point(0.0, 0.0),
            );
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            let fill_brush = self.context.CreateSolidColorBrush(&fill, None)?;
            self.context
                .FillGeometry(&path, &fill_brush, None::<&ID2D1Brush>);
            Ok(())
        }
    }

    /// 绘制无边框纯阴影的无缝话泡：主体圆角矩形与贝塞尔弧尾合并为单一闭合路径，
    /// 先投多层柔和阴影再填充实色，保证主体与弧尾零接缝。
    pub fn fill_seamless_bubble(
        &self,
        body: D2D_RECT_F,
        radius: f32,
        tail: BubbleTail,
        fill: D2D1_COLOR_F,
        shadow_color: D2D1_COLOR_F,
    ) -> Result<()> {
        let w = (body.right - body.left).max(12.0);
        let h = (body.bottom - body.top).max(12.0);
        let r = radius.min(w * 0.5).min(h * 0.5);
        let tight = (r * 0.42).clamp(5.0, 7.5).min(r);
        let k = 0.552_284_8_f32;
        let pt = |x, y| D2D_POINT_2F { x, y };

        let (r_tl, r_tr, r_br, r_bl) = match tail {
            BubbleTail::TopLeft => (tight, r, r, r),
            BubbleTail::TopRight => (r, tight, r, r),
            BubbleTail::BottomLeft => (r, r, r, tight),
            BubbleTail::BottomRight => (r, r, tight, r),
            BubbleTail::SideLeft => (r, r, r, tight),
            BubbleTail::SideRight => (r, r, tight, r),
            BubbleTail::None => (r, r, r, r),
        };

        unsafe {
            let factory = self.context.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            let curve = |p1, p2, p3| {
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: p1,
                    point2: p2,
                    point3: p3,
                });
            };

            let l = body.left;
            let t = body.top;
            let ri = body.right;
            let b = body.bottom;

            // 从左上角圆角末端出发，按顺时针闭合路径；在对应角无缝切入贝塞尔弧尾。
            match tail {
                BubbleTail::TopLeft => {
                    // 弧尾从左上顶边向左上弯曲探出
                    let tail_end = (l + r_tl + 11.0).min(ri - r_tr);
                    sink.BeginFigure(pt(tail_end, t), D2D1_FIGURE_BEGIN_FILLED);
                }
                _ => {
                    sink.BeginFigure(pt(l + r_tl, t), D2D1_FIGURE_BEGIN_FILLED);
                }
            }

            // 顶边 -> 右上角
            match tail {
                BubbleTail::TopRight => {
                    let tail_start = (ri - r_tr - 11.0).max(l + r_tl);
                    sink.AddLine(pt(tail_start, t));
                    curve(
                        pt(ri - 4.5, t - 2.0),
                        pt(ri + 1.2, t - 6.2),
                        pt(ri + 4.8, t - 7.8),
                    );
                    curve(
                        pt(ri + 1.8, t - 4.2),
                        pt(ri + 0.2, t - 0.8),
                        pt(ri, t + r_tr + 2.5),
                    );
                }
                _ => {
                    sink.AddLine(pt(ri - r_tr, t));
                    curve(
                        pt(ri - r_tr + r_tr * k, t),
                        pt(ri, t + r_tr - r_tr * k),
                        pt(ri, t + r_tr),
                    );
                }
            }

            // 右边 -> 右下角
            match tail {
                BubbleTail::SideRight => {
                    let tail_top = (b - 15.0).max(t + r_tr);
                    sink.AddLine(pt(ri, tail_top));
                    curve(
                        pt(ri + 0.6, b - 6.0),
                        pt(ri + 3.4, b - 1.4),
                        pt(ri + 7.8, b),
                    );
                    sink.AddLine(pt(ri - r_br, b));
                }
                BubbleTail::BottomRight => {
                    sink.AddLine(pt(ri, b - r_br - 2.5));
                    curve(
                        pt(ri + 0.2, b + 0.8),
                        pt(ri + 1.8, b + 4.2),
                        pt(ri + 4.8, b + 7.8),
                    );
                    curve(
                        pt(ri + 1.2, b + 6.2),
                        pt(ri - 4.5, b + 2.0),
                        pt((ri - r_br - 11.0).max(l + r_bl), b),
                    );
                }
                _ => {
                    sink.AddLine(pt(ri, b - r_br));
                    curve(
                        pt(ri, b - r_br + r_br * k),
                        pt(ri - r_br + r_br * k, b),
                        pt(ri - r_br, b),
                    );
                }
            }

            // 底边 -> 左下角
            match tail {
                BubbleTail::SideLeft => {
                    sink.AddLine(pt(l - 7.8, b));
                    curve(
                        pt(l - 3.4, b - 1.4),
                        pt(l - 0.6, b - 6.0),
                        pt(l, (b - 15.0).max(t + r_tl)),
                    );
                }
                BubbleTail::BottomLeft => {
                    let tail_end = (l + r_bl + 11.0).min(ri - r_br);
                    sink.AddLine(pt(tail_end, b));
                    curve(
                        pt(l + 4.5, b + 2.0),
                        pt(l - 1.2, b + 6.2),
                        pt(l - 4.8, b + 7.8),
                    );
                    curve(
                        pt(l - 1.8, b + 4.2),
                        pt(l - 0.2, b + 0.8),
                        pt(l, b - r_bl - 2.5),
                    );
                }
                _ => {
                    sink.AddLine(pt(l + r_bl, b));
                    curve(
                        pt(l + r_bl - r_bl * k, b),
                        pt(l, b - r_bl + r_bl * k),
                        pt(l, b - r_bl),
                    );
                }
            }

            // 左边 -> 左上角
            match tail {
                BubbleTail::TopLeft => {
                    sink.AddLine(pt(l, t + r_tl + 2.5));
                    curve(
                        pt(l - 0.2, t - 0.8),
                        pt(l - 1.8, t - 4.2),
                        pt(l - 4.8, t - 7.8),
                    );
                    curve(
                        pt(l - 1.2, t - 6.2),
                        pt(l + 4.5, t - 2.0),
                        pt((l + r_tl + 11.0).min(ri - r_tr), t),
                    );
                }
                _ => {
                    sink.AddLine(pt(l, t + r_tl));
                    curve(
                        pt(l, t + r_tl - r_tl * k),
                        pt(l + r_tl - r_tl * k, t),
                        pt(l + r_tl, t),
                    );
                }
            }

            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;

            // 多层柔和无边框阴影（基于同一合并路径，保证主体与弧尾阴影浑然一体）。
            if shadow_color.a > 0.001 {
                let style = factory.CreateStrokeStyle(
                    &D2D1_STROKE_STYLE_PROPERTIES {
                        lineJoin: D2D1_LINE_JOIN_ROUND,
                        startCap: D2D1_CAP_STYLE_ROUND,
                        endCap: D2D1_CAP_STYLE_ROUND,
                        ..Default::default()
                    },
                    None,
                )?;
                let layers: &[(f32, f32, f32)] = &[
                    (7.0, 14.0, 0.14),
                    (5.0, 9.0, 0.18),
                    (3.2, 5.2, 0.22),
                    (1.8, 2.6, 0.24),
                    (0.8, 1.0, 0.20),
                ];
                for &(dy, spread, weight) in layers {
                    let layer_color = D2D1_COLOR_F {
                        a: (shadow_color.a * weight).clamp(0.0, 1.0),
                        ..shadow_color
                    };
                    let brush = self.context.CreateSolidColorBrush(&layer_color, None)?;
                    self.with_translation(0.0, dy, || {
                        self.context
                            .FillGeometry(&path, &brush, None::<&ID2D1Brush>);
                        self.context
                            .DrawGeometry(&path, &brush, spread, &style);
                        Ok(())
                    })?;
                }
            }

            let fill_brush = self.context.CreateSolidColorBrush(&fill, None)?;
            self.context
                .FillGeometry(&path, &fill_brush, None::<&ID2D1Brush>);
            Ok(())
        }
    }

    pub fn fill_polygon(&self, points: &[D2D_POINT_2F], color: D2D1_COLOR_F) -> Result<()> {
        let Some((first, rest)) = points.split_first() else {
            return Ok(());
        };
        unsafe {
            let path = self.context.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(*first, D2D1_FIGURE_BEGIN_FILLED);
            sink.AddLines(rest);
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context
                .FillGeometry(&path, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn stroke_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        color: D2D1_COLOR_F,
        width: f32,
    ) -> Result<()> {
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context
                .DrawRoundedRectangle(&rect, &brush, width, None);
        }
        Ok(())
    }

    pub fn linear_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        self.linear_round_rects([rect], direction, stops)
    }

    pub fn linear_round_rects(
        &self,
        rects: impl IntoIterator<Item = D2D1_ROUNDED_RECT>,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        unsafe {
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context,
                stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self
                .context
                .CreateLinearGradientBrush(&direction, None, &colors)?;
            for rect in rects {
                self.context.FillRoundedRectangle(&rect, &brush);
            }
        }
        Ok(())
    }

    pub fn stroke_linear_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
        width: f32,
    ) -> Result<()> {
        unsafe {
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context,
                stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateLinearGradientBrush(&direction, None, &colors)?;
            self.context.DrawRoundedRectangle(&rect, &brush, width, None);
        }
        Ok(())
    }

    pub fn radial_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        gradient: D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        unsafe {
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context,
                stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self
                .context
                .CreateRadialGradientBrush(&gradient, None, &colors)?;
            self.context.FillRoundedRectangle(&rect, &brush);
        }
        Ok(())
    }

    pub fn radial_ellipse(
        &self, center: D2D_POINT_2F, rx: f32, ry: f32, inner: D2D1_COLOR_F, outer: D2D1_COLOR_F,
    ) -> Result<()> {
        if rx <= 0.0 || ry <= 0.0 {
            return Ok(());
        }
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: inner },
            D2D1_GRADIENT_STOP { position: 1.0, color: outer },
        ];
        unsafe {
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center, gradientOriginOffset: D2D_POINT_2F::default(), radiusX: rx, radiusY: ry,
                }, None, &colors,
            )?;
            self.context.FillEllipse(&D2D1_ELLIPSE { point: center, radiusX: rx, radiusY: ry }, &brush);
        }
        Ok(())
    }

    pub fn fill_linear_polygon(
        &self, points: &[(f32, f32)], bottom_y: f32, top_color: D2D1_COLOR_F, bottom_color: D2D1_COLOR_F,
    ) -> Result<()> {
        if points.len() < 2 {
            return Ok(());
        }
        let point = |(x, y)| D2D_POINT_2F { x, y };
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: top_color },
            D2D1_GRADIENT_STOP { position: 1.0, color: bottom_color },
        ];
        // 倒影位于基线下方，渐变同样从远端指向基线。
        let top_y = points.iter().map(|&(_, y)| y).fold(bottom_y, |far, y| {
            if (y - bottom_y).abs() > (far - bottom_y).abs() { y } else { far }
        });
        unsafe {
            let path = self.context.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for &next in &points[1..] {
                sink.AddLine(point(next));
            }
            sink.AddLine(point((points[points.len() - 1].0, bottom_y)));
            sink.AddLine(point((points[0].0, bottom_y)));
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let stops = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: point((0.0, top_y)), endPoint: point((0.0, bottom_y)),
                }, None, &stops,
            )?;
            self.context.FillGeometry(&path, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn stroke_polyline(&self, points: &[(f32, f32)], width: f32, color: D2D1_COLOR_F) -> Result<()> {
        if points.len() < 2 || width <= 0.0 {
            return Ok(());
        }
        let point = |(x, y)| D2D_POINT_2F { x, y };
        unsafe {
            let factory = self.context.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(point(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            for &next in &points[1..] {
                sink.AddLine(point(next));
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let style = factory.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND,
                dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0, dashStyle: D2D1_DASH_STYLE_SOLID, dashOffset: 0.0,
            }, None)?;
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawGeometry(&path, &brush, width, &style);
        }
        Ok(())
    }

    pub fn with_rotation<T>(
        &self,
        pivot_x: f32,
        pivot_y: f32,
        degrees: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let rad = degrees.to_radians();
        let (sin, cos) = rad.sin_cos();
        let local = Matrix3x2 {
            M11: cos,
            M12: sin,
            M21: -sin,
            M22: cos,
            M31: pivot_x - pivot_x * cos + pivot_y * sin,
            M32: pivot_y - pivot_x * sin - pivot_y * cos,
        };
        let mut previous = IDENTITY;
        unsafe {
            self.context.GetTransform(&mut previous);
            let combined = Matrix3x2 {
                M11: local.M11 * previous.M11 + local.M12 * previous.M21,
                M12: local.M11 * previous.M12 + local.M12 * previous.M22,
                M21: local.M21 * previous.M11 + local.M22 * previous.M21,
                M22: local.M21 * previous.M12 + local.M22 * previous.M22,
                M31: local.M31 * previous.M11 + local.M32 * previous.M21 + previous.M31,
                M32: local.M31 * previous.M12 + local.M32 * previous.M22 + previous.M32,
            };
            self.context.SetTransform(&combined);
        }
        let result = draw();
        unsafe { self.context.SetTransform(&previous) };
        result
    }

    pub fn fill_circle(&self, center: D2D_POINT_2F, radius: f32, color: D2D1_COLOR_F) -> Result<()> {
        if radius <= 0.0 {
            return Ok(());
        }
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.FillEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius,
                    radiusY: radius,
                },
                &brush,
            );
        }
        Ok(())
    }

    pub fn stroke_circle(
        &self,
        center: D2D_POINT_2F,
        radius: f32,
        width: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        if radius <= 0.0 || width <= 0.0 {
            return Ok(());
        }
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawEllipse(
                &D2D1_ELLIPSE {
                    point: center,
                    radiusX: radius,
                    radiusY: radius,
                },
                &brush,
                width,
                None,
            );
        }
        Ok(())
    }

    pub fn stroke_line(
        &self,
        from: D2D_POINT_2F,
        to: D2D_POINT_2F,
        width: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        if width <= 0.0 {
            return Ok(());
        }
        unsafe {
            let factory = self.context.GetFactory()?;
            let style = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawLine(from, to, &brush, width, &style);
        }
        Ok(())
    }

    /// 以平滑水平控制点三次贝塞尔曲线填充下方渐变面积（用于 24 小时温度曲线）
    pub fn fill_bezier_area(
        &self,
        points: &[(f32, f32)],
        bottom_y: f32,
        top_color: D2D1_COLOR_F,
        bottom_color: D2D1_COLOR_F,
    ) -> Result<()> {
        if points.len() < 2 {
            return Ok(());
        }
        let pt = |(x, y)| D2D_POINT_2F { x, y };
        // 倒影位于基线下方，渐变同样从远端指向基线。
        let top_y = points.iter().map(|&(_, y)| y).fold(bottom_y, |far, y| {
            if (y - bottom_y).abs() > (far - bottom_y).abs() { y } else { far }
        });
        let stops = [
            D2D1_GRADIENT_STOP { position: 0.0, color: top_color },
            D2D1_GRADIENT_STOP { position: 1.0, color: bottom_color },
        ];
        unsafe {
            let path = self.context.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(pt(points[0]), D2D1_FIGURE_BEGIN_FILLED);
            for pair in points.windows(2) {
                let (x0, y0) = pair[0];
                let (x1, y1) = pair[1];
                let cx = (x0 + x1) * 0.5;
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx, y: y0 },
                    point2: D2D_POINT_2F { x: cx, y: y1 },
                    point3: D2D_POINT_2F { x: x1, y: y1 },
                });
            }
            sink.AddLine(D2D_POINT_2F { x: points[points.len() - 1].0, y: bottom_y });
            sink.AddLine(D2D_POINT_2F { x: points[0].0, y: bottom_y });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            sink.Close()?;
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: 0.0, y: top_y },
                    endPoint: D2D_POINT_2F { x: 0.0, y: bottom_y },
                },
                None,
                &collection,
            )?;
            self.context.FillGeometry(&path, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    /// 以平滑水平控制点三次贝塞尔曲线绘制线性渐变折线（用于 24 小时温度曲线）
    pub fn stroke_linear_bezier(
        &self,
        points: &[(f32, f32)],
        width: f32,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        if points.len() < 2 || width <= 0.0 {
            return Ok(());
        }
        let pt = |(x, y)| D2D_POINT_2F { x, y };
        unsafe {
            let factory = self.context.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(pt(points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            for pair in points.windows(2) {
                let (x0, y0) = pair[0];
                let (x1, y1) = pair[1];
                let cx = (x0 + x1) * 0.5;
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: D2D_POINT_2F { x: cx, y: y0 },
                    point2: D2D_POINT_2F { x: cx, y: y1 },
                    point3: D2D_POINT_2F { x: x1, y: y1 },
                });
            }
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            sink.Close()?;
            let style = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                },
                None,
            )?;
            let collection = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: D2D_POINT_2F { x: points[0].0, y: 0.0 },
                    endPoint: D2D_POINT_2F { x: points[points.len() - 1].0, y: 0.0 },
                },
                None,
                &collection,
            )?;
            self.context.DrawGeometry(&path, &brush, width, &style);
        }
        Ok(())
    }

    pub fn bitmap(&self, size: D2D_SIZE_U, pixels: &[u8]) -> Result<ID2D1Bitmap1> {
        let pitch = size.width.checked_mul(4).ok_or_else(invalid_argument)?;
        if size.width == 0
            || size.height == 0
            || size.height as u64 * pitch as u64 != pixels.len() as u64
        {
            return Err(invalid_argument());
        }
        unsafe {
            self.context.CreateBitmap(
                size,
                Some(pixels.as_ptr().cast()),
                pitch,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    ..Default::default()
                },
            )
        }
    }

    pub fn draw_bitmap(&self, bitmap: &ID2D1Bitmap1, bounds: D2D_RECT_F) {
        self.draw_bitmap_alpha(bitmap, bounds, 1.0);
    }

    pub fn draw_bitmap_alpha(&self, bitmap: &ID2D1Bitmap1, bounds: D2D_RECT_F, opacity: f32) {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.001 {
            return;
        }
        unsafe {
            self.context.DrawBitmap(
                bitmap,
                Some(&bounds),
                opacity,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            )
        };
    }

    /// Draw a compressed, vertically mirrored bitmap using the current transform.
    pub fn draw_bitmap_reflection(&self, bitmap: &ID2D1Bitmap1, bounds: D2D_RECT_F) {
        let mut previous = IDENTITY;
        unsafe {
            self.context.GetTransform(&mut previous);
            let pivot = bounds.top + bounds.bottom;
            self.context.SetTransform(&Matrix3x2 {
                M21: -previous.M21,
                M22: -previous.M22,
                M31: previous.M31 + pivot * previous.M21,
                M32: previous.M32 + pivot * previous.M22,
                ..previous
            });
            self.context.DrawBitmap(
                bitmap,
                Some(&bounds),
                0.22,
                D2D1_INTERPOLATION_MODE_LINEAR,
                None,
                None,
            );
            self.context.SetTransform(&previous);
        }
    }

    pub fn blur(&self, bitmap: &ID2D1Bitmap1, origin: D2D_POINT_2F, std_dev: f32) -> Result<()> {
        self.effect(bitmap, origin, std_dev, &CLSID_D2D1GaussianBlur)
    }

    pub fn shadow(&self, bitmap: &ID2D1Bitmap1, origin: D2D_POINT_2F, std_dev: f32) -> Result<()> {
        self.effect(bitmap, origin, std_dev, &CLSID_D2D1Shadow)
    }

    fn effect(
        &self,
        bitmap: &ID2D1Bitmap1,
        origin: D2D_POINT_2F,
        std_dev: f32,
        effect_id: &windows::core::GUID,
    ) -> Result<()> {
        unsafe {
            let effect = self.context.CreateEffect(effect_id)?;
            effect.SetValue(0, D2D1_PROPERTY_TYPE_FLOAT, &std_dev.to_ne_bytes())?;
            effect.SetInput(0, bitmap, true);
            let output = effect.GetOutput()?;
            self.context.DrawImage(
                &output,
                Some(&origin),
                None,
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_OVER,
            );
        }
        Ok(())
    }

    pub fn label(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        self.aligned_label(
            text,
            rect,
            font_size,
            ink,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
        )
    }

    pub fn label_regular(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        self.aligned_label(
            text,
            rect,
            font_size,
            ink,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            DWRITE_FONT_WEIGHT_NORMAL,
        )
    }

    pub fn label_left(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        self.aligned_label(
            text,
            rect,
            font_size,
            ink,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
        )
    }

    pub fn label_left_regular(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        self.aligned_label(
            text,
            rect,
            font_size,
            ink,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            DWRITE_FONT_WEIGHT_NORMAL,
        )
    }

    pub fn paragraph(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        let format = self.text_format(font_size, DWRITE_FONT_WEIGHT_NORMAL)?;
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
        }
        self.draw_text_layout(text, rect, ink, &format)
    }

    pub fn label_right(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        self.aligned_label(
            text,
            rect,
            font_size,
            ink,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            DWRITE_FONT_WEIGHT_NORMAL,
        )
    }

    pub fn label_width(&self, text: &str, font_size: f32) -> Result<f32> {
        self.measure_label(text, font_size, DWRITE_FONT_WEIGHT_NORMAL)
    }

    pub fn label_width_semibold(&self, text: &str, font_size: f32) -> Result<f32> {
        self.measure_label(text, font_size, DWRITE_FONT_WEIGHT_SEMI_BOLD)
    }

    /// 测量在给定最大宽度下自动换行后的段落包围盒（宽、高，单位 DIP）。
    pub fn measure_paragraph(
        &self,
        text: &str,
        max_width: f32,
        font_size: f32,
    ) -> Result<(f32, f32)> {
        let format = self.text_format(font_size, DWRITE_FONT_WEIGHT_NORMAL)?;
        let utf16: Vec<_> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            let layout =
                self.write
                    .CreateTextLayout(&utf16, &format, max_width.max(16.0), 400.0)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok((
            metrics.widthIncludingTrailingWhitespace.min(max_width),
            metrics.height.max(font_size * 1.25),
        ))
    }

    fn measure_label(&self, text: &str, font_size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<f32> {
        let format = self.text_format(font_size, weight)?;
        let utf16: Vec<_> = text.encode_utf16().collect();
        let mut metrics = DWRITE_TEXT_METRICS::default();
        unsafe {
            let layout = self.write.CreateTextLayout(&utf16, &format, 0.0, 0.0)?;
            layout.GetMetrics(&mut metrics)?;
        }
        Ok(metrics.widthIncludingTrailingWhitespace)
    }

    fn text_format(&self, font_size: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        let custom = self.font_family.borrow();
        let family = custom
            .as_ref()
            .map_or_else(|| default_font_family(self.write), |utf16| PCWSTR(utf16.as_ptr()));
        unsafe {
            let format = self.write.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                w!("zh-CN"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            Ok(format)
        }
    }

    fn aligned_label(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        ink: D2D1_COLOR_F,
        alignment: DWRITE_TEXT_ALIGNMENT,
        weight: DWRITE_FONT_WEIGHT,
    ) -> Result<()> {
        let format = self.text_format(font_size, weight)?;
        unsafe {
            format.SetTextAlignment(alignment)?;
        }
        self.draw_text_layout(text, rect, ink, &format)
    }

    fn draw_text_layout(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        ink: D2D1_COLOR_F,
        format: &IDWriteTextFormat,
    ) -> Result<()> {
        unsafe {
            let ellipsis = self.write.CreateEllipsisTrimmingSign(format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;
            let utf16: Vec<_> = text.encode_utf16().collect();
            let layout = self.write.CreateTextLayout(
                &utf16,
                format,
                (rect.right - rect.left).max(0.0),
                (rect.bottom - rect.top).max(0.0),
            )?;
            let brush = self.context.CreateSolidColorBrush(&ink, None)?;
            ID2D1RenderTarget::DrawTextLayout(
                self.context,
                D2D_POINT_2F {
                    x: rect.left,
                    y: rect.top,
                },
                &layout,
                &brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
            );
        }
        Ok(())
    }
}

fn resolve_font_family(write: &IDWriteFactory, key: &str) -> Option<Vec<u16>> {
    let candidates: &[&str] = match key {
        "" | "auto" => return None,
        "misans" => &["MiSans"],
        "yahei" => &["Microsoft YaHei UI", "Microsoft YaHei"],
        "segoe" => &["Segoe UI Variable Text", "Segoe UI"],
        other => &[other],
    };
    let mut collection = None;
    if unsafe { write.GetSystemFontCollection(&mut collection, false) }.is_err() {
        return None;
    }
    let collection = collection?;
    for name in candidates {
        let utf16: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut index = 0;
        let mut exists = Default::default();
        if unsafe { collection.FindFamilyName(PCWSTR(utf16.as_ptr()), &mut index, &mut exists) }
            .is_ok()
            && exists.as_bool()
        {
            return Some(utf16);
        }
    }
    None
}

fn default_font_family(write: &IDWriteFactory) -> PCWSTR {
    static FAMILY: OnceLock<DefaultFontFamily> = OnceLock::new();
    match FAMILY.get_or_init(|| {
        let mut collection = None;
        if unsafe { write.GetSystemFontCollection(&mut collection, false) }.is_ok()
            && let Some(collection) = collection
        {
            let installed = |family| {
                let mut index = 0;
                let mut exists = Default::default();
                unsafe { collection.FindFamilyName(family, &mut index, &mut exists) }.is_ok()
                    && exists.as_bool()
            };
            if installed(w!("MiSans")) {
                return DefaultFontFamily::MiSans;
            }
            if installed(w!("Segoe UI Variable Text")) {
                return DefaultFontFamily::SegoeVariable;
            }
        }
        DefaultFontFamily::Segoe
    }) {
        DefaultFontFamily::MiSans => w!("MiSans"),
        DefaultFontFamily::SegoeVariable => w!("Segoe UI Variable Text"),
        DefaultFontFamily::Segoe => w!("Segoe UI"),
    }
}

enum DefaultFontFamily {
    MiSans,
    SegoeVariable,
    Segoe,
}

fn invalid_argument() -> Error {
    Error::from_hresult(HRESULT(0x8007_0057_u32 as i32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cached_artwork_draws_inside_an_opacity_layer() -> Result<()> {
        let device = Device::new()?;
        let canvas = Canvas::new(&device);
        let artwork = Arc::new(ArtworkBitmap {
            width: 2,
            height: 2,
            pixels: [0, 0, 255, 255].repeat(4),
        });
        let bitmap = canvas.artwork_bitmap(&artwork)?;
        assert_eq!(bitmap, canvas.artwork_bitmap(&artwork)?);

        let target = unsafe {
            device.context.CreateBitmap(
                D2D_SIZE_U {
                    width: 64,
                    height: 64,
                },
                None,
                0,
                &D2D1_BITMAP_PROPERTIES1 {
                    pixelFormat: D2D1_PIXEL_FORMAT {
                        format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                    },
                    dpiX: 96.0,
                    dpiY: 96.0,
                    bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET,
                    ..Default::default()
                },
            )?
        };
        let bounds = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: 46.0,
            bottom: 46.0,
        };
        unsafe {
            device.context.SetTarget(&target);
            device.context.BeginDraw();
            device.context.Clear(None);
        }
        let drawn = canvas.with_clip(bounds, || {
            canvas.with_opacity(bounds, 0.5, || {
                canvas.with_translation(5.0, 5.0, || {
                    canvas.rounded_bitmap(&bitmap, bounds, 11.0, 1.0)
                })
            })
        });
        let ended = unsafe {
            let result = device.context.EndDraw(None, None);
            device.context.SetTarget(None::<&ID2D1Image>);
            result
        };
        drawn?;
        ended
    }
}
