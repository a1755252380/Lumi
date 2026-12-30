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

#[derive(Clone, Copy)]
pub(crate) struct TextShadow {
    pub far_y: f32,
    pub near_color: D2D1_COLOR_F,
    pub near_y: f32,
    pub spread: f32,
    pub strong_drop_shadow: bool,
}

impl TextShadow {
    pub(crate) fn from_backdrop(b: crate::surface::SurfaceTextBackdrop) -> Self {
        Self {
            far_y: if b.strong_drop_shadow {
                if b.rgb[0] > 128 { 2.0 } else { 2.6 }
            } else {
                b.offset_y + b.spread
            },
            near_color: crate::surface::rgba(b.rgb, b.opacity),
            near_y: b.offset_y,
            spread: b.spread,
            strong_drop_shadow: b.strong_drop_shadow,
        }
    }
}

// 镜湖依次交替使用 11 组透明度。缓存跟随设备重建，限制动态配色占用。
pub(crate) type HaloCache =
    std::collections::VecDeque<([D2D1_GRADIENT_STOP; 2], ID2D1RadialGradientBrush)>;
const HALO_LIMIT: usize = 16;
// 64 柱的柱身与倒影最多使用 128 组渐变。动态颜色只保留最近创建的资源。
const LINEAR_LIMIT: usize = 128;

#[derive(Default)]
pub(crate) struct PathResources {
    light: Option<bool>,
    linear: std::collections::VecDeque<([D2D1_GRADIENT_STOP; 2], ID2D1LinearGradientBrush)>,
    style: Option<ID2D1StrokeStyle>,
    points: Vec<D2D_POINT_2F>,
    stroke: Option<ID2D1PathGeometry>,
}

#[derive(Clone, PartialEq, Eq)]
enum FontChoice {
    System(Vec<u16>),
    Sans,
    Mono,
    Editorial,
    Caption,
    DisplayNum,
}

/// 按设备限制排版缓存，颜色、位置和进度不参与缓存。
pub(crate) struct SweptLayout {
    text: String,
    family: Option<FontChoice>,
    dimensions: [f32; 3],
    weight: DWRITE_FONT_WEIGHT,
    alignment: DWRITE_TEXT_ALIGNMENT,
    scrolling: bool,
    units: usize,
    layout: IDWriteTextLayout,
}

pub struct Canvas<'a> {
    pub(crate) device: &'a Device,
    pub(crate) context: &'a ID2D1DeviceContext,
    write: &'a IDWriteFactory,
    font_family: RefCell<Option<FontChoice>>,
    text_shadow: std::cell::Cell<Option<TextShadow>>,
    color_filter: std::cell::Cell<(f32, f32)>,
}

impl<'a> Canvas<'a> {
    pub(crate) fn device_wallpaper_cache(
        &self,
    ) -> &RefCell<Option<crate::wallpaper::DeviceWallpaperCache>> {
        &self.device.wallpaper
    }

    // 无界悬浮的文字只在本次组件绘制中加双层柔光投影，离开作用域恢复，避免影响同帧其他卡片。
    pub(crate) fn with_text_shadow(
        &self,
        shadow: Option<TextShadow>,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let previous = self.text_shadow.replace(shadow);
        let result = draw();
        self.text_shadow.set(previous);
        result
    }

    /// 在当前绘制作用域内套用 CSS `filter: saturate(s) brightness(b)` 色彩滤镜（用于静默环境态平滑复苏）。
    pub fn with_color_filter<T>(
        &self,
        saturation: f32,
        brightness: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let previous = self.color_filter.replace((saturation, brightness));
        let result = draw();
        self.color_filter.set(previous);
        result
    }

    #[inline]
    pub(crate) fn filter_color(&self, c: D2D1_COLOR_F) -> D2D1_COLOR_F {
        let (sat, bri) = self.color_filter.get();
        if (sat - 1.0).abs() < 0.001 && (bri - 1.0).abs() < 0.001 {
            return c;
        }
        let luma = 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let map = |ch: f32| ((luma + (ch - luma) * sat) * bri).clamp(0.0, 1.0);
        D2D1_COLOR_F {
            r: map(c.r),
            g: map(c.g),
            b: map(c.b),
            a: c.a,
        }
    }

    pub(crate) fn new(device: &'a Device) -> Self {
        Self {
            device,
            context: &device.context,
            write: &device.write,
            font_family: RefCell::new(None),
            text_shadow: Default::default(),
            color_filter: std::cell::Cell::new((1.0, 1.0)),
        }
    }

    /// 在当前绘制作用域内临时覆盖字体族；传入 `None`、`"auto"` 或未安装字体时回退到系统默认字体。
    pub fn with_font_family<T>(
        &self,
        family: Option<&str>,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        // 私有字体只在组件绘制作用域内解析，缓存键也包含角色。
        let widget = !matches!(*self.font_family.borrow(), None | Some(FontChoice::System(_)));
        let next = match family {
            Some("widget_sans") => Some(FontChoice::Sans),
            Some("mono_num") if widget => Some(FontChoice::Mono),
            Some("serif_clock" | "editorial_serif") if widget => Some(FontChoice::Editorial),
            Some("photo_caption") if widget => Some(FontChoice::Caption),
            Some("display_num") if widget => Some(FontChoice::DisplayNum),
            _ => family.and_then(|name| resolve_font_family(self.write, name)).map(FontChoice::System),
        };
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

    /// 垂直渐隐透明遮罩层（供 AMLL 流体滚动歌词上下柔和淡出使用）。
    pub fn with_vertical_fade_mask<T>(
        &self,
        bounds: D2D_RECT_F,
        fade_top_ratio: f32,
        fade_bottom_ratio: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        let top = fade_top_ratio.clamp(0.0, 0.48);
        let bottom = (1.0 - fade_bottom_ratio.clamp(0.0, 0.48)).max(top + 0.01);
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                },
            },
            D2D1_GRADIENT_STOP {
                position: top,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            },
            D2D1_GRADIENT_STOP {
                position: bottom,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 1.0,
                },
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: D2D1_COLOR_F {
                    r: 1.0,
                    g: 1.0,
                    b: 1.0,
                    a: 0.0,
                },
            },
        ];
        let opacity_brush: ID2D1Brush = unsafe {
            let stop_collection = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context,
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            self.context
                .CreateLinearGradientBrush(
                    &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: D2D_POINT_2F {
                            x: bounds.left,
                            y: bounds.top,
                        },
                        endPoint: D2D_POINT_2F {
                            x: bounds.left,
                            y: bounds.bottom,
                        },
                    },
                    None,
                    &stop_collection,
                )?
                .cast()?
        };
        let parameters = D2D1_LAYER_PARAMETERS1 {
            contentBounds: bounds,
            geometricMask: ManuallyDrop::new(None),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: IDENTITY,
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(Some(opacity_brush)),
            ..Default::default()
        };
        unsafe { self.context.PushLayer(&parameters, None::<&ID2D1Layer>) };
        let result = draw();
        unsafe { self.context.PopLayer() };
        drop(ManuallyDrop::into_inner(parameters.opacityBrush));
        result
    }

    /// 柔边水平扫色文本绘制（供桌面歌词逐字/逐词 KTV 扫色与双层反差阴影使用）。
    #[allow(clippy::too_many_arguments)]
    pub fn draw_swept_text(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        weight: DWRITE_FONT_WEIGHT,
        alignment: DWRITE_TEXT_ALIGNMENT,
        sweep_progress: Option<f32>,
        lit: D2D1_COLOR_F,
        dim: D2D1_COLOR_F,
        shadow: Option<D2D1_COLOR_F>,
    ) -> Result<()> {
        let lit = self.filter_color(lit);
        let dim = self.filter_color(dim);
        let dimensions = [font_size, rect.right - rect.left, rect.bottom - rect.top];
        let scrolling = sweep_progress.is_some();
        let family = self.font_family.borrow();
        let mut cache = self.device.swept_layouts.borrow_mut();
        let cached = cache.iter().rev().find(|entry| {
            entry.dimensions == dimensions
                && entry.weight == weight
                && entry.alignment == alignment
                && entry.scrolling == scrolling
                && entry.family == *family
                && entry.text == text
        });
        // SAFETY: 布局仅在当前设备的绘制线程使用，输入缓冲在创建期间有效。
        unsafe {
            let (layout, units) = if let Some(entry) = cached {
                (entry.layout.clone(), entry.units)
            } else {
                let format = self.text_format(font_size, weight)?;
                format.SetTextAlignment(alignment)?;
                if sweep_progress.is_none() {
                    let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
                    format.SetTrimming(
                        &DWRITE_TRIMMING {
                            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                            ..Default::default()
                        },
                        &ellipsis,
                    )?;
                }
                let utf16: Vec<u16> = text.encode_utf16().collect();
                let layout = self.write.CreateTextLayout(
                    &utf16,
                    &format,
                    (rect.right - rect.left).max(0.0),
                    (rect.bottom - rect.top).max(0.0),
                )?;
                if scrolling {
                    let mut metrics = DWRITE_TEXT_METRICS::default();
                    layout.GetMetrics(&mut metrics)?;
                    if metrics.widthIncludingTrailingWhitespace > dimensions[1] {
                        layout.SetMaxWidth(metrics.widthIncludingTrailingWhitespace + 1.0)?;
                        layout.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
                    }
                }
                if text.len() <= 2048 {
                    if cache.len() >= 64 {
                        cache.pop_front();
                    }
                    cache.push_back(SweptLayout {
                        text: text.to_owned(),
                        family: family.clone(),
                        dimensions,
                        weight,
                        alignment,
                        scrolling,
                        units: utf16.len(),
                        layout: layout.clone(),
                    });
                }
                (layout, utf16.len())
            };
            drop(cache);
            drop(family);
            let mut origin = rect.left;
            let mut sweep = None;
            if let Some(progress) = sweep_progress {
                let mut metrics = DWRITE_TEXT_METRICS::default();
                layout.GetMetrics(&mut metrics)?;
                let width = metrics.widthIncludingTrailingWhitespace.max(1.0);
                let available = (rect.right - rect.left).max(1.0);
                // HitTest 给出整个字形簇，代理对和组合字符只沿同一个边界推进。
                let p = if progress.is_finite() {
                    progress.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let index = p * units as f32;
                let mut hit = DWRITE_HIT_TEST_METRICS::default();
                let (mut x, mut y) = (0.0, 0.0);
                let edge = if p > 0.0
                    && p < 1.0
                    && layout
                        .HitTestTextPosition(index as u32, false, &mut x, &mut y, &mut hit)
                        .is_ok()
                {
                    let f = (index - hit.textPosition as f32) / hit.length.max(1) as f32;
                    (hit.left - metrics.left + hit.width * f).clamp(0.0, width)
                } else {
                    p * width
                };
                origin -= (edge - available * 0.46).clamp(0.0, (width - available).max(0.0));
                sweep = Some((origin + metrics.left, width, edge / width));
            }
            self.with_clip(rect, || {
                if let Some(sh) = shadow {
                    let sh = self.filter_color(sh);
                    for (dy, alpha_scale) in [(1.5_f32, 0.72_f32), (0.6_f32, 0.42_f32)] {
                        let mut col = sh;
                        col.a = (col.a * alpha_scale * lit.a.max(dim.a)).clamp(0.0, 1.0);
                        if col.a > 0.004 {
                            let sh_brush = self.context.CreateSolidColorBrush(&col, None)?;
                            ID2D1RenderTarget::DrawTextLayout(
                                self.context,
                                D2D_POINT_2F {
                                    x: origin,
                                    y: rect.top + dy,
                                },
                                &layout,
                                &sh_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                        }
                    }
                }
                let main_brush: ID2D1Brush =
                    if let Some((x0, width, p)) = sweep.filter(|_| lit != dim) {
                        let x1 = x0 + width;
                        let feather = (font_size * 0.48 / width).min(0.12);
                        let mid_lo = (p - feather * 0.5).clamp(0.0, 1.0);
                        let mid_hi = (p + feather * 0.5).clamp(mid_lo, 1.0);
                        let stops = [
                            D2D1_GRADIENT_STOP {
                                position: 0.0,
                                color: lit,
                            },
                            D2D1_GRADIENT_STOP {
                                position: mid_lo,
                                color: lit,
                            },
                            D2D1_GRADIENT_STOP {
                                position: mid_hi,
                                color: dim,
                            },
                            D2D1_GRADIENT_STOP {
                                position: 1.0,
                                color: dim,
                            },
                        ];
                        let stop_collection = ID2D1RenderTarget::CreateGradientStopCollection(
                            self.context,
                            &stops,
                            D2D1_GAMMA_2_2,
                            D2D1_EXTEND_MODE_CLAMP,
                        )?;
                        self.context
                            .CreateLinearGradientBrush(
                                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                                    startPoint: D2D_POINT_2F { x: x0, y: rect.top },
                                    endPoint: D2D_POINT_2F { x: x1, y: rect.top },
                                },
                                None,
                                &stop_collection,
                            )?
                            .cast()?
                    } else {
                        self.context.CreateSolidColorBrush(&lit, None)?.cast()?
                    };
                ID2D1RenderTarget::DrawTextLayout(
                    self.context,
                    D2D_POINT_2F {
                        x: origin,
                        y: rect.top,
                    },
                    &layout,
                    &main_brush,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT,
                );
                Ok(())
            })
        }
    }

    /// 绘制自定义虚线圆角矩形边框（用于解锁布局与 Alt 临时解锁编辑提示框）。
    pub fn stroke_dashed_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        color: D2D1_COLOR_F,
        stroke_width: f32,
        dash: f32,
        gap: f32,
    ) -> Result<()> {
        let color = self.filter_color(color);
        unsafe {
            let factory = self.context.GetFactory()?;
            let style = factory.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES {
                    dashStyle: D2D1_DASH_STYLE_CUSTOM,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    ..Default::default()
                },
                Some(&[dash.max(1.0), gap.max(1.0)]),
            )?;
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context
                .DrawRoundedRectangle(&rect, &brush, stroke_width, &style);
        }
        Ok(())
    }

    pub fn rounded_rect_geometry(&self, shape: D2D1_ROUNDED_RECT) -> Result<ID2D1Geometry> {
        unsafe {
            self.context
                .GetFactory()?
                .CreateRoundedRectangleGeometry(&shape)?
                .cast()
        }
    }

    /// 获取或缓存精确 G2 连续曲率超椭圆路径几何。
    pub fn squircle_geometry(
        &self,
        bounds: D2D_RECT_F,
        radius: f32,
        smoothing: f32,
    ) -> Result<ID2D1PathGeometry> {
        let key = crate::surface::geometry::SquircleCacheKey::new(bounds, radius, smoothing);
        if let Some(cached) = self.device.squircles.borrow().get(key) {
            return Ok(cached);
        }
        let factory = unsafe { self.context.GetFactory()? };
        let geo = crate::surface::geometry::build_squircle_geometry(&factory, bounds, radius, smoothing)?;
        self.device.squircles.borrow_mut().insert(key, geo.clone());
        Ok(geo)
    }

    /// 排除任意路径几何内部区域，使卡片外阴影严格限制在超椭圆边界之外。
    pub fn with_excluded_geometry(
        &self,
        outer: D2D_RECT_F,
        excluded: &ID2D1Geometry,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        unsafe {
            let factory = self.context.GetFactory()?;
            let outer_geo = factory.CreateRectangleGeometry(&outer)?;
            let mask_path = factory.CreatePathGeometry()?;
            let sink = mask_path.Open()?;
            outer_geo.CombineWithGeometry(
                excluded,
                D2D1_COMBINE_MODE_EXCLUDE,
                None,
                0.25,
                &sink,
            )?;
            sink.Close()?;
            let mask: ID2D1Geometry = mask_path.cast()?;
            self.with_masked_opacity(outer, 1.0, Some(mask), draw)
        }
    }

    /// 排除圆角矩形内部区域，使卡片外阴影严格限制在圆角边界之外，绝不渗入半透明玻璃内部。
    pub fn with_excluded_round_rect(
        &self,
        outer: D2D_RECT_F,
        excluded: D2D1_ROUNDED_RECT,
        draw: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let inner_geo = self.rounded_rect_geometry(excluded)?;
        self.with_excluded_geometry(outer, &inner_geo, draw)
    }

    pub fn device_generation(&self) -> u64 {
        self.device.generation
    }

    /// 暴露底层 D2D DeviceContext，供子模块在绘制帧内创建离屏位图缓存。
    pub fn d2d_context(&self) -> &ID2D1DeviceContext {
        self.context
    }

    /// 暴露底层 DirectWrite Factory，供子模块创建定制文本布局与逐词测量。
    pub fn dwrite_factory(&self) -> &IDWriteFactory {
        self.write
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

    /// 解码内存中的图片字节（PNG/JPEG/WebP/BMP）为预乘 BGRA8 位图，按 `key` 缓存避免每帧重复解码。
    pub(crate) fn decoded_artwork_bitmap(
        &self,
        key: Option<&str>,
        bytes: &[u8],
    ) -> Result<ID2D1Bitmap1> {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        let feed = |state: &mut u64, slice: &[u8]| {
            for &b in slice {
                *state ^= u64::from(b);
                *state = state.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        if let Some(k) = key {
            feed(&mut h, k.as_bytes());
        } else {
            feed(&mut h, &(bytes.len() as u64).to_le_bytes());
            let sample = bytes.len().min(256);
            feed(&mut h, &bytes[..sample]);
            if bytes.len() > sample {
                feed(&mut h, &bytes[bytes.len() - sample..]);
            }
        }
        if let Some((cached_hash, ref bitmap)) = *self.device.decoded_artwork.borrow()
            && cached_hash == h
        {
            return Ok(bitmap.clone());
        }
        let img = image::load_from_memory(bytes).map_err(|_| invalid_argument())?;
        let mut pixels = img.into_rgba8();
        let (width, height) = pixels.dimensions();
        if width == 0 || height == 0 {
            return Err(invalid_argument());
        }
        // 原位预乘并交换红蓝通道。只缓存最后一张上传后的位图，释放 CPU 解码副本。
        for px in pixels.pixels_mut() {
            let [r, g, b, a] = px.0;
            let af = f32::from(a) / 255.0;
            px.0 = [b, g, r, a];
            for channel in &mut px.0[..3] {
                *channel = (f32::from(*channel) * af).round() as u8;
            }
        }
        let bitmap = self.bitmap(D2D_SIZE_U { width, height }, pixels.as_raw())?;
        *self.device.decoded_artwork.borrow_mut() = Some((h, bitmap.clone()));
        Ok(bitmap)
    }

    pub(crate) fn grain_geometry(
        &self,
        geo: &ID2D1Geometry,
        opacity: f32,
        paper: bool,
    ) -> Result<()> {
        if opacity <= 0.001 {
            return Ok(());
        }
        let idx = usize::from(paper);
        let mut cache = self.device.grain.borrow_mut();
        if cache[idx].is_none() {
            let pixels = generate_fractal_grain_bgra(256, paper);
            cache[idx] = Some(self.bitmap(
                D2D_SIZE_U {
                    width: 256,
                    height: 256,
                },
                &pixels,
            )?);
        }
        if let Some(bitmap) = cache[idx].as_ref() {
            unsafe {
                let brush = self.context.CreateBitmapBrush(
                    bitmap,
                    Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                        extendModeX: D2D1_EXTEND_MODE_WRAP,
                        extendModeY: D2D1_EXTEND_MODE_WRAP,
                        interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                    }),
                    Some(&D2D1_BRUSH_PROPERTIES {
                        opacity,
                        transform: IDENTITY,
                    }),
                )?;
                self.context.FillGeometry(geo, &brush, None::<&ID2D1Brush>);
            }
        }
        Ok(())
    }

    pub(crate) fn draw_wallpaper_brush_geometry(
        &self,
        bitmap: &ID2D1Bitmap1,
        geo: &ID2D1Geometry,
        viewport: crate::wallpaper::WallpaperViewport,
        opacity: f32,
    ) -> Result<()> {
        let opacity = opacity.clamp(0.0, 1.0);
        if opacity <= 0.001 {
            return Ok(());
        }
        let scale = viewport.card_scale.max(0.05);
        unsafe {
            let size = bitmap.GetSize();
            let brush = self.context.CreateBitmapBrush(
                bitmap,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES1 {
                    extendModeX: D2D1_EXTEND_MODE_CLAMP,
                    extendModeY: D2D1_EXTEND_MODE_CLAMP,
                    interpolationMode: D2D1_INTERPOLATION_MODE_LINEAR,
                }),
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity,
                    transform: Matrix3x2 {
                        M11: viewport.monitor_size[0] / (size.width.max(1.0) * scale),
                        M12: 0.0,
                        M21: 0.0,
                        M22: viewport.monitor_size[1] / (size.height.max(1.0) * scale),
                        M31: -viewport.card_origin[0] / scale,
                        M32: -viewport.card_origin[1] / scale,
                    },
                }),
            )?;
            self.context.FillGeometry(geo, &brush, None::<&ID2D1Brush>);
            let (_, bri) = self.color_filter.get();
            if bri < 0.995 {
                let darken = D2D1_COLOR_F {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: ((1.0 - bri) * opacity).clamp(0.0, 0.4),
                };
                let dark_brush = self.context.CreateSolidColorBrush(&darken, None)?;
                self.context.FillGeometry(geo, &dark_brush, None::<&ID2D1Brush>);
            }
        }
        Ok(())
    }

    pub fn fill_geometry_solid(&self, geo: &ID2D1Geometry, color: D2D1_COLOR_F) -> Result<()> {
        let color = self.filter_color(color);
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.FillGeometry(geo, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn fill_geometry_linear(
        &self,
        geo: &ID2D1Geometry,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        let brush = self.filtered_linear_brush(direction, stops)?;
        unsafe {
            self.context.FillGeometry(geo, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn fill_geometry_radial(
        &self,
        geo: &ID2D1Geometry,
        gradient: D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        let filtered: Vec<_> = stops
            .iter()
            .map(|s| D2D1_GRADIENT_STOP {
                position: s.position,
                color: self.filter_color(s.color),
            })
            .collect();
        unsafe {
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context,
                &filtered,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self
                .context
                .CreateRadialGradientBrush(&gradient, None, &colors)?;
            self.context.FillGeometry(geo, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn stroke_geometry_solid(
        &self,
        geo: &ID2D1Geometry,
        color: D2D1_COLOR_F,
        width: f32,
    ) -> Result<()> {
        let color = self.filter_color(color);
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawGeometry(geo, &brush, width, None);
        }
        Ok(())
    }

    pub fn stroke_geometry_linear(
        &self,
        geo: &ID2D1Geometry,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
        width: f32,
    ) -> Result<()> {
        let brush = self.filtered_linear_brush(direction, stops)?;
        unsafe {
            self.context.DrawGeometry(geo, &brush, width, None);
        }
        Ok(())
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
        let color = self.filter_color(color);
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            for rect in rects {
                self.context.FillRoundedRectangle(&rect, &brush);
            }
        }
        Ok(())
    }

    pub fn notch_with_ears_geometry(
        &self,
        width: f32,
        height: f32,
        ear: f32,
        radius: f32,
    ) -> Result<ID2D1PathGeometry> {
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
            Ok(path)
        }
    }

    pub fn fill_notch_with_ears(
        &self,
        width: f32,
        height: f32,
        ear: f32,
        radius: f32,
        fill: D2D1_COLOR_F,
    ) -> Result<()> {
        let path = self.notch_with_ears_geometry(width, height, ear, radius)?;
        unsafe {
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
        let color = self.filter_color(color);
        unsafe {
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context
                .DrawRoundedRectangle(&rect, &brush, width, None);
        }
        Ok(())
    }

    /// 频谱绘制入口同步明暗主题。设备重建时设备持有的缓存一并释放。
    #[doc(hidden)]
    pub fn sync_spectrum_theme(&self, light: bool) {
        let mut resources = self.device.paths.borrow_mut();
        if resources.light.replace(light) != Some(light) {
            resources.linear.clear();
            self.device.halos.borrow_mut().clear();
        }
    }

    fn linear_brush(
        &self,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<ID2D1LinearGradientBrush> {
        let mut resources = self.device.paths.borrow_mut();
        let cache = &mut resources.linear;
        let pair = <[D2D1_GRADIENT_STOP; 2]>::try_from(stops).ok();
        // SAFETY: 画刷只在所属设备的渲染线程使用，每次命中都重设起止点。
        unsafe {
            if let Some(key) = pair
                && let Some((_, brush)) = cache.iter().rev().find(|(s, _)| *s == key)
            {
                brush.SetStartPoint(direction.startPoint);
                brush.SetEndPoint(direction.endPoint);
                return Ok(brush.clone());
            }
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateLinearGradientBrush(&direction, None, &colors)?;
            if let Some(key) = pair {
                if cache.len() == LINEAR_LIMIT {
                    cache.pop_front();
                }
                cache.push_back((key, brush.clone()));
            }
            Ok(brush)
        }
    }

    fn filtered_linear_brush(
        &self,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<ID2D1LinearGradientBrush> {
        let filter = |s: &D2D1_GRADIENT_STOP| D2D1_GRADIENT_STOP {
            position: s.position,
            color: self.filter_color(s.color),
        };
        if let [a, b] = stops {
            return self.linear_brush(direction, &[filter(a), filter(b)]);
        }
        self.linear_brush(direction, &stops.iter().map(filter).collect::<Vec<_>>())
    }

    pub fn linear_round_rect(
        &self,
        rect: D2D1_ROUNDED_RECT,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        if stops.len() != 2 {
            // 保留原有多停止点路径的两次颜色过滤。
            let filtered: Vec<_> = stops.iter().map(|s| D2D1_GRADIENT_STOP {
                position: s.position,
                color: self.filter_color(s.color),
            }).collect();
            return self.linear_round_rects([rect], direction, &filtered);
        }
        self.linear_round_rects([rect], direction, stops)
    }

    pub fn linear_round_rects(
        &self,
        rects: impl IntoIterator<Item = D2D1_ROUNDED_RECT>,
        direction: D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES,
        stops: &[D2D1_GRADIENT_STOP],
    ) -> Result<()> {
        let brush = self.filtered_linear_brush(direction, stops)?;
        unsafe {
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
        let brush = self.filtered_linear_brush(direction, stops)?;
        unsafe {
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
        let mut halos = self.device.halos.borrow_mut();
        unsafe {
            if let Some((_, brush)) = halos.iter().rev().find(|(key, _)| *key == stops) {
                brush.SetCenter(center);
                brush.SetRadiusX(rx);
                brush.SetRadiusY(ry);
                self.context.FillEllipse(&D2D1_ELLIPSE { point: center, radiusX: rx, radiusY: ry }, brush);
                return Ok(());
            }
            let colors = ID2D1RenderTarget::CreateGradientStopCollection(
                self.context, &stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP,
            )?;
            let brush = self.context.CreateRadialGradientBrush(
                &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center, gradientOriginOffset: D2D_POINT_2F::default(), radiusX: rx, radiusY: ry,
                }, None, &colors,
            )?;
            self.context.FillEllipse(&D2D1_ELLIPSE { point: center, radiusX: rx, radiusY: ry }, &brush);
            if halos.len() == HALO_LIMIT {
                halos.pop_front();
            }
            halos.push_back((stops, brush));
        }
        Ok(())
    }

    // 同一块采样内存会被下一层覆盖，只有坐标逐点相同才能复用上一条描边路径。
    fn wave_path(&self, points: &[(f32, f32)], baseline: Option<f32>) -> Result<ID2D1PathGeometry> {
        let mut resources = self.device.paths.borrow_mut();
        let convert = |&(x, y): &(f32, f32)| D2D_POINT_2F { x, y };
        if baseline.is_none()
            && let Some(path) = &resources.stroke
            && resources.points.iter().copied().eq(points.iter().map(convert))
        {
            return Ok(path.clone());
        }
        resources.stroke = None;
        let batch = &mut resources.points;
        batch.clear();
        batch.reserve(points.len() + 2);
        batch.extend(points.iter().map(convert));
        let (begin, end) = if let Some(y) = baseline {
            batch.push(D2D_POINT_2F { x: points[points.len() - 1].0, y });
            batch.push(D2D_POINT_2F { x: points[0].0, y });
            (D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED)
        } else {
            (D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN)
        };
        // SAFETY: 调用方已检查至少两个点，AddLines 同步读取设备持有的坐标。
        let path = unsafe {
            let path = self.context.GetFactory()?.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(batch[0], begin);
            sink.AddLines(&batch[1..]);
            sink.EndFigure(end);
            sink.Close()?;
            path
        };
        if baseline.is_none() {
            resources.stroke = Some(path.clone());
        }
        Ok(path)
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
        let path = self.wave_path(points, Some(bottom_y))?;
        let brush = self.linear_brush(
            D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                startPoint: point((0.0, top_y)),
                endPoint: point((0.0, bottom_y)),
            },
            &stops,
        )?;
        unsafe {
            self.context.FillGeometry(&path, &brush, None::<&ID2D1Brush>);
        }
        Ok(())
    }

    pub fn stroke_polyline(&self, points: &[(f32, f32)], width: f32, color: D2D1_COLOR_F) -> Result<()> {
        if points.len() < 2 || width <= 0.0 {
            return Ok(());
        }
        let color = self.filter_color(color);
        let path = self.wave_path(points, None)?;
        let mut resources = self.device.paths.borrow_mut();
        unsafe {
            if resources.style.is_none() {
                let props = D2D1_STROKE_STYLE_PROPERTIES {
                    startCap: D2D1_CAP_STYLE_ROUND,
                    endCap: D2D1_CAP_STYLE_ROUND,
                    dashCap: D2D1_CAP_STYLE_ROUND,
                    lineJoin: D2D1_LINE_JOIN_ROUND,
                    miterLimit: 1.0,
                    dashStyle: D2D1_DASH_STYLE_SOLID,
                    dashOffset: 0.0,
                };
                resources.style = Some(self.context.GetFactory()?.CreateStrokeStyle(&props, None)?);
            }
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawGeometry(&path, &brush, width, resources.style.as_ref());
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
        let color = self.filter_color(color);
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
        let color = self.filter_color(color);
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
        let color = self.filter_color(color);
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

    /// 绘制圆角端点的顺时针圆弧（`start_deg` 以 3 点钟为 0°，`-90.0` 为 12 点钟；`sweep_deg` 为顺时针扫描角）。
    pub fn stroke_arc(
        &self,
        center: D2D_POINT_2F,
        radius: f32,
        start_deg: f32,
        sweep_deg: f32,
        thickness: f32,
        color: D2D1_COLOR_F,
    ) -> Result<()> {
        if radius <= 0.5 || thickness <= 0.0 || sweep_deg.abs() <= 0.05 {
            return Ok(());
        }
        if sweep_deg.abs() >= 359.5 {
            return self.stroke_circle(center, radius, thickness, color);
        }
        let color = self.filter_color(color);
        let start_rad = start_deg.to_radians();
        let end_rad = (start_deg + sweep_deg).to_radians();
        let start_pt = D2D_POINT_2F {
            x: center.x + radius * start_rad.cos(),
            y: center.y + radius * start_rad.sin(),
        };
        let end_pt = D2D_POINT_2F {
            x: center.x + radius * end_rad.cos(),
            y: center.y + radius * end_rad.sin(),
        };
        let sweep_dir = if sweep_deg >= 0.0 {
            D2D1_SWEEP_DIRECTION_CLOCKWISE
        } else {
            D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE
        };
        let arc_size = if sweep_deg.abs() > 180.0 {
            D2D1_ARC_SIZE_LARGE
        } else {
            D2D1_ARC_SIZE_SMALL
        };
        unsafe {
            let factory = self.context.GetFactory()?;
            let path = factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            sink.BeginFigure(start_pt, D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: end_pt,
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: sweep_dir,
                arcSize: arc_size,
            });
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
            let brush = self.context.CreateSolidColorBrush(&color, None)?;
            self.context.DrawGeometry(&path, &brush, thickness, &style);
        }
        Ok(())
    }

    /// 使用圆形裁剪区绘制子内容（用于黑胶唱片与圆形封面裁切）。
    pub fn with_circle_clip<T>(
        &self,
        center: D2D_POINT_2F,
        radius: f32,
        draw: impl FnOnce() -> Result<T>,
    ) -> Result<T> {
        unsafe {
            let factory = self.context.GetFactory()?;
            let ellipse = factory.CreateEllipseGeometry(&D2D1_ELLIPSE {
                point: center,
                radiusX: radius.max(0.5),
                radiusY: radius.max(0.5),
            })?;
            let mask: ID2D1Geometry = ellipse.cast()?;
            let layer = self.context.CreateLayer(None)?;
            let params = D2D1_LAYER_PARAMETERS1 {
                contentBounds: D2D_RECT_F {
                    left: center.x - radius - 2.0,
                    top: center.y - radius - 2.0,
                    right: center.x + radius + 2.0,
                    bottom: center.y + radius + 2.0,
                },
                geometricMask: ManuallyDrop::new(Some(mask)),
                maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                maskTransform: IDENTITY,
                opacity: 1.0,
                opacityBrush: ManuallyDrop::new(None),
                layerOptions: D2D1_LAYER_OPTIONS1_NONE,
            };
            self.context.PushLayer(&params, &layer);
            let result = draw();
            self.context.PopLayer();
            let mut params = params;
            ManuallyDrop::drop(&mut params.geometricMask);
            ManuallyDrop::drop(&mut params.opacityBrush);
            result
        }
    }

    /// 在给定矩形内使用 DirectWrite 自动换行并在超出 `max_lines` 或高度时做真实省略号裁切。
    pub(crate) fn draw_smart_text(
        &self,
        text: &str,
        rect: D2D_RECT_F,
        font_size: f32,
        bold: bool,
        max_lines: usize,
        ink: D2D1_COLOR_F,
    ) -> Result<()> {
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        if max_lines == 0 || text.is_empty() || width <= 1.0 || height <= 1.0 {
            return Ok(());
        }
        let weight = if bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let format = self.text_format(font_size, weight)?;
        unsafe {
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_LEADING)?;
            if max_lines <= 1 {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                return self.draw_text_layout(text, rect, ink, &format);
            }
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_NEAR)?;
            let ellipsis = self.write.CreateEllipsisTrimmingSign(&format)?;
            format.SetTrimming(
                &DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                },
                &ellipsis,
            )?;

            let utf16: Vec<u16> = text.encode_utf16().collect();
            let probe = self
                .write
                .CreateTextLayout(&utf16, &format, width, height.max(font_size * 2.0))?;
            let mut actual_lines = 0u32;
            let _ = probe.GetLineMetrics(None, &mut actual_lines);
            if actual_lines == 0 {
                return self.draw_text_layout(text, rect, ink, &format);
            }
            let mut metrics = vec![DWRITE_LINE_METRICS::default(); actual_lines as usize];
            probe.GetLineMetrics(Some(&mut metrics), &mut actual_lines)?;

            // 计算矩形高度与 max_lines 共同允许的最大行数
            let mut fit_lines = 0usize;
            let mut acc_h = 0.0f32;
            for m in metrics.iter().take(max_lines) {
                if fit_lines > 0 && acc_h + m.height > height + 1.0 {
                    break;
                }
                acc_h += m.height;
                fit_lines += 1;
            }
            let allowed = fit_lines.max(1);
            if metrics.len() <= allowed {
                return self.draw_text_layout(text, rect, ink, &format);
            }

            // 超出允许行数时，截断到第 allowed 行尾部并补齐单字符省略号，避免切裂 UTF-16 代理对。
            let mut cut: usize = metrics[..allowed]
                .iter()
                .map(|m| m.length as usize)
                .sum();
            let last_newline = metrics[allowed - 1].newlineLength as usize;
            cut = cut.saturating_sub(last_newline).min(utf16.len());
            if cut > 1 {
                cut -= 1;
                // 若正好落在低代理项（0xDC00..=0xDFFF），再退一步避免孤立高代理项。
                while cut > 0 && (0xDC00..=0xDFFF).contains(&utf16[cut]) {
                    cut -= 1;
                }
            }
            while cut > 0 && matches!(utf16[cut - 1], 0x20 | 0x09 | 0x0A | 0x0D) {
                cut -= 1;
            }
            let mut truncated = String::from_utf16_lossy(&utf16[..cut]);
            truncated.push('…');
            self.draw_text_layout(&truncated, rect, ink, &format)
        }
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

    /// 对任意 `ID2D1Bitmap`（如 `CreateCompatibleRenderTarget` 生成的缓存位图）施加高斯模糊绘制。
    pub fn blur_bitmap(&self, bitmap: &ID2D1Bitmap, origin: D2D_POINT_2F, std_dev: f32) -> Result<()> {
        unsafe {
            let effect = self.context.CreateEffect(&CLSID_D2D1GaussianBlur)?;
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

    pub fn label_left_bold(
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
            DWRITE_FONT_WEIGHT_BOLD,
        )
    }

    pub fn label_width_bold(&self, text: &str, font_size: f32) -> Result<f32> {
        self.measure_label(text, font_size, DWRITE_FONT_WEIGHT_BOLD)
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
        let (family, collection) = if let Some(FontChoice::System(utf16)) = custom.as_ref() {
            (PCWSTR(utf16.as_ptr()), None)
        } else if let Some(role) = custom.as_ref() {
            let (name, fallback) = match role {
                FontChoice::Mono if font_size < 24.0 => (w!("Source Code Pro"), w!("Consolas")),
                FontChoice::Editorial | FontChoice::Caption => (w!("Playfair Display"), w!("Georgia")),
                FontChoice::Mono | FontChoice::DisplayNum => (w!("Alata"), w!("Segoe UI")),
                _ => (w!("Instrument Sans"), w!("Microsoft YaHei UI")),
            };
            match widget_fonts(self.write) {
                Some(fonts) => (name, Some(fonts)),
                None => (fallback, None),
            }
        } else if let Some(collection) = bundled_font_collection(self.write) {
            (w!("ChillRoundM"), Some(collection))
        } else {
            (default_sans_font_family(self.write), None)
        };
        unsafe {
            let format = self.write.CreateTextFormat(
                family,
                collection.as_ref(),
                weight,
                if matches!(*custom, Some(FontChoice::Caption)) {
                    DWRITE_FONT_STYLE_ITALIC
                } else {
                    DWRITE_FONT_STYLE_NORMAL
                },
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
        let ink = self.filter_color(ink);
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
            if let Some(shadow) = self.text_shadow.get() {
                if shadow.strong_drop_shadow {
                    // 无界悬浮标准 5 层微偏移文字阴影（避免大半径离散拷贝在超大号时钟数字上出现重影台阶）。
                    let layers: &[(f32, f32, f32)] = &[
                        (0.0, shadow.near_y, 0.34),
                        (0.0, shadow.near_y + 1.0, 0.22),
                        (-0.6, shadow.near_y + 0.8, 0.14),
                        (0.6, shadow.near_y + 0.8, 0.14),
                        (0.0, shadow.far_y.min(2.6), 0.12),
                    ];
                    for &(dx, dy, weight) in layers {
                        let mut col = shadow.near_color;
                        col.a = (col.a * ink.a * weight).clamp(0.0, 1.0);
                        if col.a > 0.002 {
                            let brush = self.context.CreateSolidColorBrush(&col, None)?;
                            ID2D1RenderTarget::DrawTextLayout(
                                self.context,
                                D2D_POINT_2F {
                                    x: rect.left + dx,
                                    y: rect.top + dy,
                                },
                                &layout,
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                        }
                    }
                } else {
                    // 高干扰玻璃/亚克力轻量对称微外发光：大字号自动衰减，确保小号辅助文字锐利不发虚。
                    let font_size = format.GetFontSize();
                    let size_scale = if font_size > 26.0 {
                        0.55
                    } else if font_size > 18.0 {
                        0.80
                    } else {
                        1.0
                    };
                    let s = shadow.spread.clamp(0.4, 1.0);
                    let ny = shadow.near_y;
                    let layers: &[(f32, f32, f32)] = &[
                        (-s, ny, 0.24),
                        (s, ny, 0.24),
                        (0.0, ny - s * 0.7, 0.22),
                        (0.0, ny + s * 0.9, 0.30),
                    ];
                    for &(dx, dy, weight) in layers {
                        let mut col = shadow.near_color;
                        col.a = (col.a * ink.a * weight * size_scale).clamp(0.0, 1.0);
                        if col.a > 0.002 {
                            let brush = self.context.CreateSolidColorBrush(&col, None)?;
                            ID2D1RenderTarget::DrawTextLayout(
                                self.context,
                                D2D_POINT_2F {
                                    x: rect.left + dx,
                                    y: rect.top + dy,
                                },
                                &layout,
                                &brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                            );
                        }
                    }
                }
            }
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

/// 生成 256×256 周期无缝平铺（Tileable）分形噪声预乘 BGRA8 像素：
/// - `paper == false`: 3-octave 高频细腻微砂分形噪声（对应原型 `--noise-svg` `baseFrequency=0.88`）
/// - `paper == true`:  4-octave 低中频双线性插值暖纸纸浆纤维纹理（对应原型 `--paper-svg` `baseFrequency=0.55`）
fn generate_fractal_grain_bgra(size: usize, paper: bool) -> Vec<u8> {
    let hash = |x: usize, y: usize, salt: u32| -> f32 {
        let mut h = (x as u32).wrapping_mul(374_761_393)
            ^ (y as u32).wrapping_mul(668_265_263)
            ^ salt.wrapping_mul(2_246_822_519);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        ((h ^ (h >> 16)) & 0xFFFF) as f32 / 65535.0
    };
    let sample_periodic = |fx: f32, fy: f32, period_x: usize, period_y: usize, salt: u32| -> f32 {
        let px = fx.rem_euclid(period_x as f32);
        let py = fy.rem_euclid(period_y as f32);
        let x0 = (px.floor() as usize) % period_x;
        let y0 = (py.floor() as usize) % period_y;
        let x1 = (x0 + 1) % period_x;
        let y1 = (y0 + 1) % period_y;
        let tx = px.fract();
        let ty = py.fract();
        let ux = tx * tx * (3.0 - 2.0 * tx);
        let uy = ty * ty * (3.0 - 2.0 * ty);
        let v00 = hash(x0, y0, salt);
        let v10 = hash(x1, y0, salt);
        let v01 = hash(x0, y1, salt);
        let v11 = hash(x1, y1, salt);
        let top = v00 + (v10 - v00) * ux;
        let bot = v01 + (v11 - v01) * ux;
        top + (bot - top) * uy
    };

    let mut out = Vec::with_capacity(size * size * 4);
    for y in 0..size {
        let u = x_norm(y, size);
        for x in 0..size {
            let v = x_norm(x, size);
            let val = if paper {
                // 4 层纸浆纤维八度叠加（横向略微延展模拟真实暖纸纤维肌理）
                let o1 = sample_periodic(v * 32.0, u * 40.0, 32, 40, 11);
                let o2 = sample_periodic(v * 64.0, u * 80.0, 64, 80, 23);
                let o3 = sample_periodic(v * 128.0, u * 128.0, 128, 128, 37);
                let o4 = hash(x, y, 53);
                (o1 * 0.36 + o2 * 0.30 + o3 * 0.20 + o4 * 0.14).clamp(0.0, 1.0)
            } else {
                // 3 层高频微砂八度叠加
                let o1 = sample_periodic(v * 96.0, u * 96.0, 96, 96, 71);
                let o2 = sample_periodic(v * 192.0, u * 192.0, 192, 192, 89);
                let o3 = hash(x, y, 107);
                (o1 * 0.25 + o2 * 0.35 + o3 * 0.40).clamp(0.0, 1.0)
            };
            let byte = (val * 255.0).round() as u8;
            out.extend_from_slice(&[byte, byte, byte, 255]);
        }
    }
    out
}

#[inline]
fn x_norm(i: usize, size: usize) -> f32 {
    i as f32 / size as f32
}

fn resolve_font_family(write: &IDWriteFactory, key: &str) -> Option<Vec<u16>> {
    let candidates: &[&str] = match key {
        "" | "auto" => return None,
        "misans" => &["MiSans"],
        "yahei" => &["Microsoft YaHei UI", "Microsoft YaHei"],
        "segoe" => &["Segoe UI Variable Text", "Segoe UI"],
        "mono_num" => &[
            "JetBrains Mono",
            "Cascadia Mono",
            "Inter",
            "Segoe UI Variable Display",
            "Consolas",
        ],
        "serif_clock" | "editorial_serif" => &[
            "Noto Serif SC",
            "Source Han Serif SC",
            "Songti SC",
            "Georgia",
            "SimSun",
        ],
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

/// 使用 DirectWrite 5 从本地 `assets/fonts/ChillRoundM.otf` 构建私有字体集合。
/// 按线程缓存避免重复解析字库，加载失败时返回 `None` 自动回退系统无衬线字体。
fn bundled_font_collection(write: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    thread_local! {
        static BUNDLED_COLLECTION: RefCell<Option<Option<IDWriteFontCollection>>> =
            const { RefCell::new(None) };
    }
    BUNDLED_COLLECTION.with(|slot| {
        if let Some(cached) = slot.borrow().as_ref() {
            return cached.clone();
        }
        let loaded = load_bundled_font_collection(write);
        *slot.borrow_mut() = Some(loaded.clone());
        loaded
    })
}

fn load_bundled_font_collection(write: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    let path = lumi_core::fonts::bundled_font_path()?;
    let factory5 = write.cast::<IDWriteFactory5>().ok()?;
    let utf16: Vec<u16> = path
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let font_file = factory5
            .CreateFontFileReference(PCWSTR(utf16.as_ptr()), None)
            .ok()?;
        let builder = factory5.CreateFontSetBuilder().ok()?;
        builder.AddFontFile(&font_file).ok()?;
        let font_set = builder.CreateFontSet().ok()?;
        let collection1 = factory5
            .CreateFontCollectionFromFontSet(&font_set)
            .ok()?;
        collection1.cast::<IDWriteFontCollection>().ok()
    }
}

fn widget_fonts(write: &IDWriteFactory) -> Option<IDWriteFontCollection> {
    thread_local! {
        static FONTS: std::cell::OnceCell<Option<IDWriteFontCollection>> = const { std::cell::OnceCell::new() };
    }
    FONTS.with(|slot| slot.get_or_init(|| {
        let dir = lumi_core::fonts::widget_font_dir()?;
        let factory = write.cast::<IDWriteFactory5>().ok()?;
        // 只加载随包附带的文件，DirectWrite 在集合创建后持有字体引用。
        unsafe {
            let builder = factory.CreateFontSetBuilder().ok()?;
            for file in ["Alata-Regular.ttf", "InstrumentSans-VF.ttf", "SourceCodePro-VF.ttf",
                         "PlayfairDisplay-VF.ttf", "PlayfairDisplay-Italic-VF.ttf"] {
                let path = windows::core::HSTRING::from(dir.join(file).as_os_str());
                let font = factory.CreateFontFileReference(&path, None).ok()?;
                builder.AddFontFile(&font).ok()?;
            }
            factory.CreateFontCollectionFromFontSet(&builder.CreateFontSet().ok()?).ok()?.cast().ok()
        }
    }).clone())
}

fn default_sans_font_family(write: &IDWriteFactory) -> PCWSTR {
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
    fn decoded_cover_keeps_premultiplied_pixels_and_reuses_bitmap() -> Result<()> {
        use image::ImageEncoder;
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[200, 80, 40, 128], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let surface = crate::offscreen::OffscreenSurface::new(1, 1)?;
        let mut pixels = [0; 4];
        surface.draw_rgba(96, &mut pixels, |canvas| {
            let bitmap = canvas.decoded_artwork_bitmap(Some("cover"), &png)?;
            assert_eq!(bitmap, canvas.decoded_artwork_bitmap(Some("cover"), &png)?);
            canvas.draw_bitmap(&bitmap, D2D_RECT_F {
                left: 0., top: 0., right: 1., bottom: 1.,
            });
            Ok(())
        })?;
        assert_eq!(pixels, [100, 40, 20, 128]);
        Ok(())
    }

    #[test]
    fn spectrum_resources_follow_theme_and_device() -> Result<()> {
        use windows::Win32::Graphics::Dxgi::DXGI_ERROR_DEVICE_RESET;

        let mut device = Device::new()?;
        let canvas = Canvas::new(&device);
        canvas.sync_spectrum_theme(false);
        let mut points = [(0., 1.), (2., 3.)];
        let path = canvas.wave_path(&points, None)?;
        assert_eq!(path, canvas.wave_path(&points, None)?);
        points[1].1 = 4.;
        assert_ne!(path, canvas.wave_path(&points, None)?);

        let direction = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: D2D_POINT_2F::default(),
            endPoint: D2D_POINT_2F { x: 0., y: 1. },
        };
        for i in 0..=LINEAR_LIMIT {
            let mut stops = [D2D1_GRADIENT_STOP::default(); 2];
            stops[0].color.a = i as f32 / LINEAR_LIMIT as f32;
            stops[1].position = 1.;
            let brush = canvas.linear_brush(direction, &stops)?;
            assert_eq!(brush, canvas.linear_brush(direction, &stops)?);
        }
        canvas.sync_spectrum_theme(false);
        assert_eq!(device.paths.borrow().linear.len(), LINEAR_LIMIT);
        canvas.sync_spectrum_theme(true);
        assert!(device.paths.borrow().linear.is_empty());
        assert!(device.recreate_if_lost(DXGI_ERROR_DEVICE_RESET)?);
        assert!(device.paths.borrow().stroke.is_none());
        Ok(())
    }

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

    #[test]
    fn lyrics_primitives_render_offscreen() -> Result<()> {
        let device = Device::new()?;
        let canvas = Canvas::new(&device);
        let target = unsafe {
            device.context.CreateBitmap(
                D2D_SIZE_U {
                    width: 240,
                    height: 80,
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
            right: 240.0,
            bottom: 80.0,
        };
        unsafe {
            device.context.SetTarget(&target);
            device.context.BeginDraw();
            device.context.Clear(None);
        }
        let drawn = canvas.with_vertical_fade_mask(bounds, 0.2, 0.2, || {
            canvas.draw_swept_text(
                "星轨微光 Starlight",
                bounds,
                22.0,
                DWRITE_FONT_WEIGHT_BOLD,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                Some(0.55),
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 1.0 },
                D2D1_COLOR_F { r: 1.0, g: 1.0, b: 1.0, a: 0.45 },
                Some(D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 0.6 }),
            )?;
            canvas.stroke_dashed_round_rect(
                D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: 4.0,
                        top: 4.0,
                        right: 236.0,
                        bottom: 76.0,
                    },
                    radiusX: 12.0,
                    radiusY: 12.0,
                },
                D2D1_COLOR_F { r: 0.49, g: 0.83, b: 0.99, a: 0.9 },
                1.5,
                6.0,
                4.0,
            )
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
