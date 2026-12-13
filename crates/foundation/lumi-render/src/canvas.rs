use std::{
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

pub struct Canvas<'a> {
    device: &'a Device,
    context: &'a ID2D1DeviceContext,
    write: &'a IDWriteFactory,
}

impl<'a> Canvas<'a> {
    pub(crate) fn new(device: &'a Device) -> Self {
        Self {
            device,
            context: &device.context,
            write: &device.write,
        }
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
        unsafe {
            let format = self.write.CreateTextFormat(
                default_font_family(self.write),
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
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
            );
        }
        Ok(())
    }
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
