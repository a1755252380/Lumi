//! 桌面卡片专用材质。颜色和光照取自 stitch_lumi_windows_desktop_widgets/code.html。
//! 尺寸以 DIP 表示，透明度在所有材质层合成之后统一施加。
use super::*;
use windows::Win32::Graphics::Direct2D::{
    CLSID_D2D1GaussianBlur,
    Common::{D2D_SIZE_F, D2D1_COMPOSITE_MODE_SOURCE_OVER},
    D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE, D2D1_INTERPOLATION_MODE_LINEAR,
    D2D1_PROPERTY_TYPE_FLOAT, D2D1_ROUNDED_RECT, ID2D1Bitmap1, ID2D1DeviceContext,
};

const WHITE: [u8; 3] = [255; 3];
const BLACK: [u8; 3] = [0; 3];
const INK: [u8; 3] = [25, 27, 35];

pub(crate) fn muted(t: &SurfaceTheme) -> D2D1_COLOR_F {
    rgba(
        match (t.material, t.is_light) {
            ("paper", true) => [92, 83, 71],
            ("paper", false) => [194, 184, 168],
            ("obsidian", _) => [194, 199, 214],
            ("acrylic", _) => return rgba(t.ink_rgb, t.muted_alpha),
            (_, true) => [52, 56, 70],
            (_, false) => [200, 204, 220],
        },
        1.0,
    )
}

pub(crate) fn hairline(t: &SurfaceTheme) -> D2D1_COLOR_F {
    let rgb = match (t.material, t.is_light) {
        ("paper" | "acrylic", _) => t.ink_rgb,
        (_, true) => INK,
        (_, false) => WHITE,
    };
    rgba(rgb, t.hairline_alpha)
}

fn palette(t: &mut SurfaceTheme) {
    let light = t.is_light;
    let paper = t.material == "paper";
    t.ink_rgb = match (t.material, light) {
        ("paper", true) => [38, 33, 27],
        ("paper", false) => [239, 231, 218],
        ("obsidian", _) => [243, 245, 252],
        (_, true) => [20, 22, 29],
        (_, false) => [240, 241, 248],
    };
    t.hairline_alpha = if light && !paper { 0.10 } else { 0.12 };
    t.sub_surface_rgb = if light { INK } else { WHITE };
    t.sub_surface_alpha = if light { 0.06 } else { 0.10 };
    t.sub_surface_border_alpha = 0.0;
    t.accent.warn = if light { [158, 56, 0] } else { [255, 158, 109] };
    t.accent.primary = if paper {
        t.accent.warn
    } else if light {
        [0, 74, 198]
    } else {
        [140, 168, 255]
    };
    t.accent.ok = if light { [19, 107, 63] } else { [74, 222, 128] };
    if matches!(t.material, "borderless" | "liquid_glass") {
        t.text_backdrop = Some(SurfaceTextBackdrop {
            rgb: if light { WHITE } else { BLACK },
            opacity: if light && t.material == "liquid_glass" {
                0.8
            } else {
                0.72
            },
            offset_y: 1.0,
            spread: 1.0,
            strong_drop_shadow: t.material == "borderless",
        });
    }
}

// CSS box-shadow 的偏移、模糊直径与颜色。透明度在绘制缓存时应用。
#[derive(Clone, Copy, PartialEq)]
struct Shadow {
    dy: f32,
    blur: f32,
    rgb: [u8; 3],
    opacity: f32,
}

fn shadow(t: &SurfaceTheme, calendar: bool) -> Shadow {
    let navy = [17, 19, 27];
    // 克制、柔和的环境阴影：大幅降低不透明度与扩散浓度，消除发黑、发脏的厚重感。
    let (dy, blur, rgb, opacity) = match (t.material, t.is_light) {
        ("glass", true) => (6., 20., navy, 0.045),
        ("glass", false) => (8., 24., BLACK, 0.12),
        ("mica", true) => (6., 18., navy, 0.035),
        ("mica", false) => (7., 20., BLACK, 0.11),
        ("solid", true) => (5., 16., navy, 0.035),
        ("solid", false) => (7., 18., BLACK, 0.11),
        ("liquid_glass", true) => (7., 22., [17, 24, 39], 0.05),
        ("liquid_glass", false) => (8., 24., BLACK, 0.13),
        ("metal", true) => (6., 18., [12, 16, 24], 0.08),
        ("metal", false) => (8., 22., BLACK, 0.18),
        ("paper", true) => (5., 16., [45, 34, 20], 0.04),
        ("paper", false) => (7., 18., BLACK, 0.13),
        ("obsidian", _) => (9., 26., BLACK, 0.17),
        ("borderless", true) if calendar => (6., 20., navy, 0.035),
        ("borderless", false) if calendar => (8., 22., BLACK, 0.11),
        (_, true) => (5., 18., navy, 0.03),
        (_, false) => (6., 20., BLACK, 0.09),
    };
    Shadow {
        dy,
        blur,
        rgb,
        opacity,
    }
}

#[derive(Default)]
pub(crate) struct ShadowCache(std::collections::VecDeque<(([u32; 4], [u8; 3]), ID2D1Bitmap1)>);

fn shape(b: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: b,
        radiusX: r,
        radiusY: r,
    }
}

// 阴影只含低频细节。固定 96 DPI 烘焙，缩放和跨屏复用，随设备销毁。
// 独立渲染目标避免打断卡片命令列表或宿主正在绘制的透明图层。
fn blurred_mask(c: &Canvas, w: f32, h: f32, r: f32, s: Shadow, pad: f32) -> Result<ID2D1Bitmap1> {
    let key = (
        [w.to_bits(), h.to_bits(), r.to_bits(), s.blur.to_bits()],
        s.rgb,
    );
    let mut cache = c.device.widget_shadows.borrow_mut();
    if let Some((_, bmp)) = cache.0.iter().find(|(k, _)| *k == key) {
        return Ok(bmp.clone());
    }
    let size = D2D_SIZE_F {
        width: w + 2. * pad,
        height: h + 2. * pad,
    };
    let px = windows::Win32::Graphics::Direct2D::Common::D2D_SIZE_U {
        width: size.width.ceil() as u32,
        height: size.height.ceil() as u32,
    };
    unsafe {
        let make = || {
            c.context.CreateCompatibleRenderTarget(
                Some(&size),
                Some(&px),
                None,
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )
        };
        let mask = make()?;
        let brush = mask.CreateSolidColorBrush(&rgba(s.rgb, 1.), None)?;
        mask.BeginDraw();
        mask.Clear(None);
        mask.FillRoundedRectangle(
            &shape(
                D2D_RECT_F {
                    left: pad,
                    top: pad,
                    right: pad + w,
                    bottom: pad + h,
                },
                r,
            ),
            &brush,
        );
        mask.EndDraw(None, None)?;
        let target = make()?;
        let context: ID2D1DeviceContext = target.cast()?;
        let blur = context.CreateEffect(&CLSID_D2D1GaussianBlur)?;
        blur.SetValue(0, D2D1_PROPERTY_TYPE_FLOAT, &(s.blur * 0.5).to_ne_bytes())?;
        blur.SetInput(0, &mask.GetBitmap()?, true);
        let output = blur.GetOutput()?;
        target.BeginDraw();
        target.Clear(None);
        context.DrawImage(
            &output,
            None,
            None,
            D2D1_INTERPOLATION_MODE_LINEAR,
            D2D1_COMPOSITE_MODE_SOURCE_OVER,
        );
        target.EndDraw(None, None)?;
        let bmp: ID2D1Bitmap1 = target.GetBitmap()?.cast()?;
        if cache.0.len() >= 8 {
            cache.0.pop_front();
        }
        cache.0.push_back((key, bmp.clone()));
        Ok(bmp)
    }
}

fn outer_shadow(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    geo: &ID2D1Geometry,
    s: Shadow,
    alpha: f32,
) -> Result<()> {
    let pad = (s.blur * 1.5).ceil();
    let mut bounds = inset_rect(b, -pad);
    bounds.top += s.dy;
    bounds.bottom += s.dy;
    c.with_excluded_geometry(bounds, geo, || {
        match blurred_mask(c, b.right - b.left, b.bottom - b.top, r, s, pad) {
            Ok(bitmap) => {
                c.draw_bitmap_alpha(&bitmap, bounds, s.opacity * alpha);
                Ok(())
            }
            Err(_) => draw_shadow_band(
                c,
                b,
                r,
                0.,
                s.rgb,
                s.opacity * alpha,
                s.dy,
                s.blur * 0.5,
                10,
            ),
        }
    })
}

fn stop(position: f32, rgb: [u8; 3], a: f32) -> D2D1_GRADIENT_STOP {
    D2D1_GRADIENT_STOP {
        position,
        color: rgba(rgb, a),
    }
}

// CSS 边框向下对齐物理像素。拉丝从边框内侧起算，避免在 96 DPI 时明暗条纹倒置。
fn border_width(c: &Canvas, dip: f32) -> f32 {
    let (mut dpi, mut y) = (96., 96.);
    unsafe { c.context.GetDpi(&mut dpi, &mut y) };
    let scale = (dpi / 96.).max(1.);
    (dip * scale).floor() / scale
}

fn rim(c: &Canvas, b: D2D_RECT_F, r: f32, t: &SurfaceTheme) -> Result<()> {
    let (width, rgb, a, top, bottom) = match (t.material, t.is_light) {
        // 去边框化：取消显式外描边，仅保留极微弱的顶缘高光建立层次感。
        ("glass", true) => (1., WHITE, 0.0, 0.34, 0.),
        ("glass", false) => (1., WHITE, 0.0, 0.14, 0.),
        ("mica", true) => (1., INK, 0.0, 0.28, 0.),
        ("mica", false) => (1., WHITE, 0.0, 0.06, 0.),
        ("solid", true) => (1., WHITE, 0.0, 0.16, 0.),
        ("solid", false) => (1., WHITE, 0.0, 0.05, 0.),
        ("liquid_glass", true) => (1., WHITE, 0.0, 0.48, 0.14),
        ("liquid_glass", false) => (1., WHITE, 0.0, 0.22, 0.12),
        ("metal", true) => (1., [248, 250, 253], 0.0, 0.45, 0.12),
        ("metal", false) => (1., WHITE, 0.0, 0.16, 0.22),
        ("paper", true) => (1., [168, 152, 130], 0.06, 0.28, 0.),
        ("paper", false) => (1., [239, 231, 218], 0.05, 0.06, 0.),
        ("obsidian", _) => (1., WHITE, 0.0, 0.14, 0.04),
        _ => return Ok(()),
    };
    let width = border_width(c, width);
    if a > 0.001 {
        c.stroke_round_rect(
            shape(inset_rect(b, width / 2.), r - width / 2.),
            rgba(rgb, a),
            width,
        )?;
    }
    if top == 0. {
        return Ok(());
    }
    let light = t.is_light;
    let liquid = t.material == "liquid_glass";
    let metal = t.material == "metal";
    let high = match (t.material, light) {
        ("paper", true) => [255, 252, 245],
        ("paper", false) => [255, 245, 230],
        _ => WHITE,
    };
    let low = match (t.material, light) {
        ("metal", true) => [110, 120, 138],
        ("metal", false) => BLACK,
        ("liquid_glass", true) => [120, 170, 255],
        ("liquid_glass", false) => [130, 168, 255],
        _ => WHITE,
    };
    let inner = |d: f32| c.rounded_rect_geometry(shape(inset_rect(b, d), r - d));
    if metal {
        c.stroke_geometry_solid(
            &inner(width + 1.5)?,
            rgba(
                if light { WHITE } else { BLACK },
                if light { 0.10 } else { 0.08 },
            ),
            3.,
        )?;
    }
    // 高光沿圆角向两侧衰减，液态玻璃另有左侧反射和下沿蓝光。
    let layers = if liquid {
        5
    } else if metal {
        3
    } else {
        1
    };
    for i in 0..layers {
        let d = width + 0.5 + i as f32;
        let edge = inner(d)?;
        let k = 1. - i as f32 / layers as f32;
        if liquid {
            // CSS 内阴影在垂直于偏移的边上也有反光。按 3px 模糊的半高斯
            // 尾部补齐两侧，避免仅绘制左缘时右侧呈现硬切。
            let falloff = [0.37, 0.16, 0.048, 0.010, 0.001][i];
            let reflection = (top + bottom * 0.5) * falloff;
            c.stroke_geometry_solid(&edge, rgba(WHITE, reflection), 1.)?;
        }
        c.stroke_geometry_linear(
            &edge,
            vertical_axis(b),
            &[
                stop(0., high, top * k * k * if liquid { 0.78 } else { 1. }),
                stop(0.20, high, 0.),
                stop(0.80, low, 0.),
                stop(1., low, bottom * k),
            ],
            1.,
        )?;
        if liquid {
            c.stroke_geometry_linear(
                &edge,
                css_gradient_axis(b, 90.),
                &[
                    stop(0., WHITE, if light { 0.26 } else { 0.11 } * k * k),
                    stop(0.12, WHITE, 0.),
                ],
                1.,
            )?;
        }
    }
    Ok(())
}

fn fill(
    c: &Canvas,
    b: D2D_RECT_F,
    geo: &ID2D1Geometry,
    t: &SurfaceTheme,
    calendar: bool,
) -> Result<()> {
    let w = b.right - b.left;
    let h = b.bottom - b.top;
    let light = t.is_light;
    let radial = |x: f32, y: f32, rx, ry, stops: &[D2D1_GRADIENT_STOP]| {
        c.fill_geometry_radial(
            geo,
            D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F {
                    x: b.left + w * x,
                    y: b.top + h * y,
                },
                gradientOriginOffset: Default::default(),
                radiusX: rx,
                radiusY: ry,
            },
            stops,
        )
    };
    match t.material {
        "borderless" => {
            let rgb = if light {
                WHITE
            } else if calendar {
                [22, 25, 36]
            } else {
                [17, 19, 27]
            };
            let protection = t.borderless_scrim.map_or(0., |(_, a)| a);
            if calendar {
                let r = (w * 0.5).hypot(h * 0.52);
                radial(
                    0.5,
                    0.48,
                    r,
                    r,
                    &[
                        stop(0., rgb, protection.max(if light { 0.72 } else { 0.74 })),
                        stop(0.52, rgb, if light { 0.36 } else { 0.38 }),
                        stop(0.86, rgb, if light { 0.04 } else { 0.05 }),
                        stop(1., rgb, 0.),
                    ],
                )
            } else {
                let a = protection.max(if light { 0.22 } else { 0.28 });
                radial(
                    0.5,
                    0.5,
                    w * std::f32::consts::FRAC_1_SQRT_2,
                    h * std::f32::consts::FRAC_1_SQRT_2,
                    &[
                        stop(0., rgb, a),
                        stop(
                            0.68,
                            rgb,
                            (protection * 0.35).max(if light { 0.05 } else { 0.06 }),
                        ),
                        stop(1., rgb, 0.),
                    ],
                )
            }
        }
        "paper" => {
            let r = (w * 0.8).hypot(h * 0.85);
            let (start, mid, end) = if light {
                ([250, 246, 238], [243, 236, 224], [236, 227, 211])
            } else {
                ([43, 39, 34], [34, 31, 27], [28, 25, 22])
            };
            radial(
                0.2,
                0.15,
                r,
                r,
                &[
                    stop(0., start, 1.),
                    stop(if light { 0.65 } else { 0.70 }, mid, 1.),
                    stop(1., end, 1.),
                ],
            )
        }
        "metal" => {
            let (start, mid, end) = if light {
                ([232, 235, 240], [221, 225, 233], [206, 212, 223])
            } else {
                ([44, 48, 58], [35, 39, 48], [27, 30, 38])
            };
            c.fill_geometry_linear(
                geo,
                vertical_axis(b),
                &[
                    stop(0., start, 1.),
                    stop(if light { 0.48 } else { 0.50 }, mid, 1.),
                    stop(1., end, 1.),
                ],
            )?;
            c.with_masked_opacity(b, 1., Some(geo.clone()), || {
                // 只对拉丝条纹关闭覆盖率混色，外层圆角仍由抗锯齿蒙版裁切。
                // 150% 缩放时每个周期为三个物理像素，避免明暗纹相互叠色。
                let start = b.left + border_width(c, 1.5) - 2.;
                let bright_width = border_width(c, 1.0);
                let previous = unsafe { c.context.GetAntialiasMode() };
                unsafe {
                    c.context.SetAntialiasMode(
                        windows::Win32::Graphics::Direct2D::D2D1_ANTIALIAS_MODE_ALIASED,
                    )
                };
                let result = (|| {
                    for offset in [0, 1] {
                        let color = match (offset, light) {
                            (0, true) => rgba(WHITE, 0.08),
                            (0, false) => rgba(WHITE, 0.025),
                            (_, true) => rgba([120, 128, 145], 0.05),
                            (_, false) => rgba(BLACK, 0.08),
                        };
                        let lines = (0..w.ceil() as usize + 2).step_by(2).map(|i| {
                            let x = start + i as f32;
                            let (left, right) = if offset == 0 {
                                (x, x + bright_width)
                            } else {
                                (x + bright_width, x + 2.)
                            };
                            shape(D2D_RECT_F { left, right, ..b }, 0.)
                        });
                        c.solid_round_rects(lines, color)?;
                    }
                    Ok(())
                })();
                unsafe { c.context.SetAntialiasMode(previous) };
                result
            })
        }
        "obsidian" => c.fill_geometry_linear(
            geo,
            css_gradient_axis(b, 155.),
            &[
                stop(0., [20, 22, 29], 0.92),
                stop(0.60, [10, 11, 16], 0.95),
                stop(1., [18, 21, 30], 0.90),
            ],
        ),
        "liquid_glass" => {
            // 保留玻璃感滑块；默认强度直接使用原型的四个渐变停靠点。
            let k = 1. + (t.glass_intensity as f32 - 62.) / 160.;
            let stops = if light {
                [
                    stop(0., WHITE, 0.36 * k),
                    stop(0.34, WHITE, 0.06 * k),
                    stop(0.66, [220, 236, 255], 0.04 * k),
                    stop(1., WHITE, 0.26 * k),
                ]
            } else {
                [
                    stop(0., WHITE, 0.16 * k),
                    stop(0.34, [22, 28, 42], 0.12 * k),
                    stop(0.68, [12, 16, 26], 0.18 * k),
                    stop(1., [140, 175, 255], 0.12 * k),
                ]
            };
            c.fill_geometry_linear(geo, css_gradient_axis(b, 135.), &stops)
        }
        _ => c.fill_geometry_solid(geo, rgba(t.veil_tint_rgb, t.veil_opacity)),
    }
}

pub(super) fn paint(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    opts: SurfaceOptions<'_>,
    mut t: SurfaceTheme,
    kind: usize,
) -> Result<SurfaceTheme> {
    palette(&mut t);
    let light = t.is_light;
    let calendar = kind == 4;
    let alpha = opts.alpha.clamp(0., 1.);
    let geo = c.rounded_rect_geometry(shape(b, r))?;
    outer_shadow(c, b, r, &geo, shadow(&t, calendar), alpha)?;
    if t.material == "mica" {
        (t.veil_tint_rgb, t.veil_opacity) = if light {
            ([246, 247, 252], 0.88)
        } else {
            ([27, 30, 40], 0.85)
        };
    }
    // `glass` 直接沿用 `theme.rs` 计算的通透雾面层透明度（light 0.40..0.62 / dark 0.38..0.60），
    // 与 `surface/mod.rs` 保持单一参数来源。
    c.with_opacity(b, alpha, || {
        if matches!(t.material, "glass" | "liquid_glass" | "mica" | "obsidian")
            && !opts.live_wallpaper
            && let Some(vp) = opts.wallpaper
        {
            let _ = fill_refracted_wallpaper_geometry(c, &geo, vp, light, t.material, 1.);
        }
        // 高干扰或不可采样的动态桌面保留已有对比度保护。
        if t.material == "liquid_glass"
            && (opts.live_wallpaper
                || t.clutter_score > 0.35
                || contrast_ratio(t.ink_rgb, t.local_tint_rgb) < 4.5)
        {
            c.fill_geometry_solid(&geo, rgba(t.veil_tint_rgb, t.veil_opacity))?;
        }
        fill(c, b, &geo, &t, calendar)?;
        rim(c, b, r, &t)
    })?;
    Ok(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offscreen::OffscreenSurface;
    use crate::widgets::{Data, WidgetFrameState, draw_with_state};
    use lumi_core::{config::DesktopWidgets, desktop_layout::WidgetSizeClass};
    use windows::Win32::{Foundation::SYSTEMTIME, Graphics::Direct2D::Common::D2D_SIZE_U};

    #[test]
    #[ignore = "需要 Direct3D 离屏绘制"]
    fn p7_render_material_matrix() -> Result<()> {
        let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../docs/plans/desktop-widgets/p7-native");
        std::fs::create_dir_all(&out).unwrap();
        let keys = [
            ("glass", "毛玻璃"),
            ("liquid_glass", "液态玻璃"),
            ("mica", "云母"),
            ("solid", "实色"),
            ("metal", "金属"),
            ("paper", "暖纸"),
            ("obsidian", "黑曜"),
            ("borderless", "无界"),
        ];
        let mut cfg = DesktopWidgets {
            clock_show_seconds: false,
            clock_show_date: true,
            ..Default::default()
        };
        cfg.cards[0].style_variant = Some("minimal_poster".into());
        cfg.cards[0].size_class = Some(WidgetSizeClass::Small);
        let data = Data {
            now: Some(SYSTEMTIME {
                wYear: 2026,
                wMonth: 12,
                wDay: 30,
                wDayOfWeek: 3,
                wHour: 9,
                wMinute: 41,
                ..Default::default()
            }),
            ..Default::default()
        };
        let (w, h) = (1000u32, 540u32);
        for light in [true, false] {
            let tone = if light { "light" } else { "dark" };
            // 周期与卡片间距相同，每块材质使用完全相同的背景片段。
            let mut bg = image::RgbImage::new(w, h);
            let mut rgb = Vec::new();
            let mut bgra = Vec::new();
            for (x, y, p) in bg.enumerate_pixels_mut() {
                let u = x as f32 * std::f32::consts::TAU / 250.;
                let v = y as f32 * std::f32::consts::TAU / 270.;
                let wave = v + 0.58 * (u + 0.4).sin();
                let k = (0.5
                    + 0.30 * wave.cos()
                    + 0.12 * (wave * 3. + 0.7).sin()
                    + 0.08 * (wave * 8.).cos())
                .clamp(0., 1.);
                let [r, g, b] = if light {
                    mix_rgb([151, 187, 235], [244, 223, 236], k)
                } else {
                    mix_rgb([17, 30, 59], [83, 85, 131], k)
                };
                *p = image::Rgb([r, g, b]);
                rgb.push([r as f32, g as f32, b as f32]);
                bgra.extend([b, g, r, 255]);
            }
            bg.save(out.join(format!("backdrop-{tone}.png"))).unwrap();
            let _scope = crate::wallpaper::test_background(&rgb, w, h, 100 + u64::from(light));
            for dpi in [96, 144, 192] {
                let (pw, ph) = (w * dpi / 96, h * dpi / 96);
                let surface = OffscreenSurface::new(pw, ph)?;
                let mut pixels = vec![0; (pw * ph * 4) as usize];
                surface.draw_rgba(dpi, &mut pixels, |c| {
                    let bitmap = c.bitmap(
                        D2D_SIZE_U {
                            width: w,
                            height: h,
                        },
                        &bgra,
                    )?;
                    c.draw_bitmap(
                        &bitmap,
                        D2D_RECT_F {
                            right: w as f32,
                            bottom: h as f32,
                            ..Default::default()
                        },
                    );
                    for (i, (key, title)) in keys.iter().enumerate() {
                        cfg.material = key.to_string();
                        let x = 41. + (i % 4) as f32 * 250.;
                        let y = 32. + (i / 4) as f32 * 270.;
                        let state = WidgetFrameState {
                            wallpaper: Some(WallpaperViewport {
                                monitor_size: [w as f32, h as f32],
                                card_origin: [x, y],
                                card_scale: 1.,
                            }),
                            ..Default::default()
                        };
                        c.with_translation(x, y, || {
                            if dpi != 192 {
                                let mut opts = SurfaceOptions::new(key, light);
                                opts.wallpaper = state.wallpaper;
                                opts.glass_intensity = 62;
                                draw_surface_impl(
                                    c,
                                    D2D_RECT_F {
                                        right: 168.,
                                        bottom: 168.,
                                        ..Default::default()
                                    },
                                    22.,
                                    opts,
                                    Some(0),
                                )?;
                            } else {
                                draw_with_state(c, &cfg, 0, light, &data, state)?;
                                c.with_font_family(Some("widget_sans"), || {
                                    c.label(
                                        title,
                                        D2D_RECT_F {
                                            left: 0.,
                                            right: 168.,
                                            top: 184.,
                                            bottom: 212.,
                                        },
                                        14.,
                                        rgba(if light { INK } else { WHITE }, 1.),
                                    )
                                })?;
                            }
                            Ok(())
                        })?;
                    }
                    assert!(
                        !c.device.widget_shadows.borrow().0.is_empty(),
                        "GPU 阴影未进入缓存"
                    );
                    Ok(())
                })?;
                // 两种缩放下实色中心必须完全遮住背景，黑曜不随浅色主题翻转。
                if dpi != 192 {
                    let sample = |x: u32, y: u32| {
                        let i = ((y * dpi / 96 * pw + x * dpi / 96) * 4) as usize;
                        &pixels[i..i + 3]
                    };
                    assert_eq!(sample(875, 116), if light { WHITE } else { INK });
                    assert!(sample(625, 386)[0] < 40);
                    assert_ne!(sample(125, 116), sample(375, 116));
                }
                let name = match dpi {
                    96 => "surfaces",
                    144 => "surfaces-144",
                    _ => "materials",
                };
                image::RgbaImage::from_raw(pw, ph, pixels)
                    .unwrap()
                    .save(out.join(format!("{name}-{tone}.png")))
                    .unwrap();
            }
        }
        Ok(())
    }
}
