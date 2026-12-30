//! 统一物理表面引擎（桌面小组件与 Dock 同源）。
//!
//! 整合 G2 连续曲率超椭圆、同心圆角、双层物理阴影（接触阴影 + 环境阴影）、
//! 局部壁纸折射/亮度采样、7 套物理材质（含材质-内容契约）、双层 Fresnel 光学描边
//! 及悬停镜面微光（静止 0 FPS）。

pub mod geometry;
pub mod theme;
pub(crate) mod widget;

pub use geometry::{
    DEFAULT_SQUIRCLE_SMOOTHING, SquircleParams, build_squircle_geometry, concentric_inner_radius,
    concentric_radius, inset_rect, sample_squircle_polygon,
};
pub use theme::{
    ChartMode, LocalWallpaperSample, MATERIAL_IDS, SurfaceAccentPalette, SurfaceTextBackdrop,
    SurfaceTheme, ThemePolarity, compute_clutter_score, contrast_ratio, lerp_f32, mix_rgb,
    relative_luminance, resolve_surface_theme, srgb_gray_from_luma,
};

use windows::{
    Win32::Graphics::Direct2D::{
        Common::{D2D_POINT_2F, D2D_RECT_F, D2D1_COLOR_F, D2D1_GRADIENT_STOP},
        D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES, D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES,
        ID2D1Geometry,
    },
    core::{Interface, Result},
};

use crate::{
    canvas::Canvas,
    wallpaper::{
        WallpaperViewport, fill_refracted_wallpaper_geometry, sample_local_wallpaper,
        sample_local_wallpaper_or_bake,
    },
};

#[inline]
pub fn rgba(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: rgb[0] as f32 / 255.0,
        g: rgb[1] as f32 / 255.0,
        b: rgb[2] as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

/// 统一物理表面绘制选项。
#[derive(Clone, Copy, Debug)]
pub struct SurfaceOptions<'a> {
    pub material: &'a str,
    pub light: bool,
    pub alpha: f32,
    pub border: f32,
    /// 玻璃/亚克力通透度调节（0..=100，默认 65，对齐原型 `glassIntensity`）。
    pub glass_intensity: u32,
    pub hover: f32,
    /// 悬停时指针在当前表面局部坐标系中的位置（仅 `hover > 0.01` 时触发镜面微光）。
    pub pointer_local: Option<[f32; 2]>,
    pub wallpaper: Option<WallpaperViewport>,
    /// 当宿主已为当前表面启用 Win32 DWM 实时模糊（如悬浮 Dock）时置为 `true`，
    /// 跳过静态预烘焙壁纸底图填充，保留一致的着色、微砂、Fresnel 描边与阴影。
    pub use_live_backdrop: bool,
    /// G2 超椭圆连续曲率系数（默认 0.6）。
    pub smoothing: f32,
    /// 按局部壁纸亮度自动决定文字与材质极性。
    pub adaptive_ink: bool,
    /// 当前桌面是否挂载了动态壁纸（如 Wallpaper Engine），无法读取静态像素时启用保守双峰磨砂兜底。
    pub live_wallpaper: bool,
    pub accent_rgb: Option<[u8; 3]>,
}

impl<'a> SurfaceOptions<'a> {
    pub fn new(material: &'a str, light: bool) -> Self {
        Self {
            material,
            light,
            alpha: 1.0,
            border: 1.0,
            glass_intensity: 65,
            hover: 0.0,
            pointer_local: None,
            wallpaper: None,
            use_live_backdrop: false,
            smoothing: DEFAULT_SQUIRCLE_SMOOTHING,
            adaptive_ink: false,
            live_wallpaper: false,
            accent_rgb: None,
        }
    }
}

/// 渲染统一 G2 超椭圆物理表面，并返回供内部排版与图表复用的 `SurfaceTheme` 契约。
pub fn draw_surface(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    opts: SurfaceOptions<'_>,
) -> Result<SurfaceTheme> {
    draw_surface_impl(c, b, r, opts, None)
}

// Dock、弹层与卡片共享壁纸采样和对比度判断，仅桌面卡片应用原型材质。
pub(crate) fn draw_surface_impl(
    c: &Canvas, b: D2D_RECT_F, r: f32, opts: SurfaceOptions<'_>, widget_kind: Option<usize>,
) -> Result<SurfaceTheme> {
    let w = (b.right - b.left).max(1.0);
    let h = (b.bottom - b.top).max(1.0);
    let raw_key = lumi_core::config::normalize_surface_material_key(opts.material);
    let wants_static_wallpaper =
        matches!(raw_key, "glass" | "liquid_glass" | "acrylic" | "mica" | "obsidian")
            && !opts.use_live_backdrop;
    let local = opts
        .wallpaper
        .and_then(|vp| {
            if wants_static_wallpaper {
                sample_local_wallpaper_or_bake(vp, [w, h])
            } else {
                sample_local_wallpaper(vp, [w, h])
            }
        })
        .unwrap_or_else(|| {
            if opts.live_wallpaper {
                LocalWallpaperSample::live_unknown(opts.light)
            } else {
                LocalWallpaperSample::fallback(opts.light)
            }
        });
    let polarity = if opts.adaptive_ink {
        ThemePolarity::Auto
    } else if opts.light {
        ThemePolarity::Light
    } else {
        ThemePolarity::Dark
    };
    let theme = resolve_surface_theme(
        opts.material,
        polarity,
        local,
        opts.glass_intensity,
        opts.accent_rgb,
    );

    let alpha = opts.alpha.clamp(0.0, 1.0);
    if opts.material.eq_ignore_ascii_case("clear") || alpha <= 0.001 {
        return Ok(theme);
    }

    if let Some(kind) = widget_kind && theme.material != "acrylic" {
        return widget::paint(c, b, r, opts, theme, kind);
    }

    let key = theme.material;
    let light = theme.is_light;
    let smoothing = opts.smoothing;
    let main_geo = c.squircle_geometry(b, r, smoothing)?;
    let main_geo_ref: ID2D1Geometry = main_geo.cast()?;

    // 7. 无界悬浮：平时透明（低对比花壁纸自动叠轻柔径向底衬保护），悬停时浮现柔和超椭圆轮廓。
    if key == "borderless" {
        if let Some((scrim_rgb, scrim_a)) = theme.borderless_scrim {
            let center = D2D_POINT_2F {
                x: (b.left + b.right) * 0.5,
                y: (b.top + b.bottom) * 0.5,
            };
            c.fill_geometry_radial(
                &main_geo_ref,
                D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                    center,
                    gradientOriginOffset: D2D_POINT_2F::default(),
                    radiusX: w * 0.62,
                    radiusY: h * 0.62,
                },
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba(scrim_rgb, scrim_a * alpha),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 0.74,
                        color: rgba(scrim_rgb, scrim_a * 0.35 * alpha),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba(scrim_rgb, 0.0),
                    },
                ],
            )?;
        }
        let h_val = opts.hover.clamp(0.0, 1.0);
        if opts.border > 0.0 && h_val > 0.01 {
            let rim_b = inset_rect(b, 0.5);
            let rim_r = concentric_radius(r, 0.5, 0.5);
            let rim_geo: ID2D1Geometry = c.squircle_geometry(rim_b, rim_r, smoothing)?.cast()?;
            c.stroke_geometry_solid(
                &rim_geo,
                rgba([148, 163, 184], 0.18 * h_val * alpha),
                opts.border,
            )?;
        }
        return Ok(theme);
    }

    let white = [255, 255, 255];
    let navy = [15, 23, 42];
    let warm_shadow = [32, 26, 18];

    // 1. 双层物理外阴影（严格排除 G2 超椭圆内部，绝不把半透明玻璃染灰）+ 金属 CNC 硬质底座。
    draw_dual_physical_shadow(c, b, r, smoothing, &main_geo_ref, &theme, alpha, navy, warm_shadow)?;

    // 2. 光学壁纸折射底图（仅在未启用 DWM 实时模糊时由静态预烘焙壁纸填充）。
    let clutter_t = ((theme.clutter_score - 0.35) / 0.65).clamp(0.0, 1.0);
    let wants_wallpaper = matches!(key, "liquid_glass" | "acrylic" | "mica" | "obsidian");
    if wants_wallpaper
        && !opts.use_live_backdrop
        && let Some(vp) = opts.wallpaper
    {
        let _ = fill_refracted_wallpaper_geometry(
            c,
            &main_geo_ref,
            vp,
            light,
            key,
            alpha,
        );
        // 方案 C：仅在高干扰壁纸（clutter_t > 0.01）时跨淡已缓存的 42px 广域模糊图，复用同一超椭圆裁剪区；
        // 干净壁纸下零额外绘制调用，完全保留 18px 透亮折射。
        if key == "liquid_glass" && clutter_t > 0.01 {
            let wide_mix = clutter_t * 0.75;
            let _ = fill_refracted_wallpaper_geometry(
                c,
                &main_geo_ref,
                vp,
                light,
                "mica",
                alpha * wide_mix,
            );
        }
    }

    // 3. 主体物理着色层与微纹理。
    let stop = |position: f32, rgb: [u8; 3], a: f32| D2D1_GRADIENT_STOP {
        position,
        color: rgba(rgb, (a * alpha).clamp(0.0, 1.0)),
    };

    match (key, light) {
        ("glass" | "solid", _) => {
            c.fill_geometry_solid(&main_geo_ref, rgba(theme.veil_tint_rgb, theme.veil_opacity * alpha))?;
        }
        ("acrylic", false) => {
            let ac_a = if opts.use_live_backdrop {
                (theme.veil_opacity * lerp_f32(0.72, 0.90, clutter_t)).clamp(0.42, 0.86)
            } else {
                theme.veil_opacity
            };
            c.fill_geometry_solid(&main_geo_ref, rgba(theme.veil_tint_rgb, ac_a * alpha))?;
            c.grain_geometry(&main_geo_ref, 0.032 * alpha, false)?;
        }
        ("acrylic", true) => {
            let ac_a = if opts.use_live_backdrop {
                (theme.veil_opacity * lerp_f32(0.78, 0.90, clutter_t)).clamp(0.48, 0.86)
            } else {
                theme.veil_opacity
            };
            c.fill_geometry_solid(&main_geo_ref, rgba(theme.veil_tint_rgb, ac_a * alpha))?;
            c.grain_geometry(&main_geo_ref, 0.022 * alpha, false)?;
        }
        ("mica", false) => {
            let tinted = mix_rgb([25, 28, 36], theme.local_tint_rgb, 0.12);
            let ma = if opts.use_live_backdrop { 0.82 } else { theme.veil_opacity };
            c.fill_geometry_solid(&main_geo_ref, rgba(tinted, ma * alpha))?;
            c.grain_geometry(&main_geo_ref, 0.018 * alpha, false)?;
        }
        ("mica", true) => {
            let tinted = mix_rgb([245, 246, 249], theme.local_tint_rgb, 0.10);
            let ma = if opts.use_live_backdrop { 0.84 } else { theme.veil_opacity };
            c.fill_geometry_solid(&main_geo_ref, rgba(tinted, ma * alpha))?;
            c.grain_geometry(&main_geo_ref, 0.014 * alpha, false)?;
        }
        ("metal", false) => {
            let axis = css_gradient_axis(b, 155.0);
            c.fill_geometry_linear(
                &main_geo_ref,
                axis,
                &[
                    stop(0.0, [53, 59, 71], 1.0),
                    stop(0.52, [34, 38, 48], 1.0),
                    stop(1.0, [23, 26, 34], 1.0),
                ],
            )?;
            draw_metal_brushing_clipped(c, b, &main_geo_ref, white, 0.016 * alpha)?;
            draw_metal_bottom_bevel(c, b, &main_geo_ref, [0, 0, 0], 0.52 * alpha)?;
            c.grain_geometry(&main_geo_ref, 0.036 * alpha, false)?;
        }
        ("metal", true) => {
            let axis = css_gradient_axis(b, 155.0);
            c.fill_geometry_linear(
                &main_geo_ref,
                axis,
                &[
                    stop(0.0, [231, 235, 240], 1.0),
                    stop(0.54, [207, 213, 223], 1.0),
                    stop(1.0, [190, 197, 209], 1.0),
                ],
            )?;
            draw_metal_brushing_clipped(c, b, &main_geo_ref, navy, 0.016 * alpha)?;
            draw_metal_bottom_bevel(c, b, &main_geo_ref, navy, 0.12 * alpha)?;
            c.grain_geometry(&main_geo_ref, 0.028 * alpha, false)?;
        }
        ("paper", false) => {
            c.fill_geometry_solid(&main_geo_ref, rgba([30, 29, 27], alpha))?;
            c.grain_geometry(&main_geo_ref, 0.050 * alpha, true)?;
        }
        ("paper", true) => {
            c.fill_geometry_solid(&main_geo_ref, rgba([244, 241, 234], alpha))?;
            c.grain_geometry(&main_geo_ref, 0.045 * alpha, true)?;
        }
        ("obsidian", _) => {
            let axis = css_gradient_axis(b, 150.0);
            c.fill_geometry_linear(
                &main_geo_ref,
                axis,
                &[
                    stop(0.0, [28, 32, 46], 0.92),
                    stop(0.60, [12, 14, 21], 0.95),
                    stop(1.0, [8, 10, 16], 0.97),
                ],
            )?;
            // 顶部极克制冷白釉面反射
            let glaze_axis = vertical_axis(b);
            c.fill_geometry_linear(
                &main_geo_ref,
                glaze_axis,
                &[
                    stop(0.0, [226, 238, 255], 0.07),
                    stop(0.26, [226, 238, 255], 0.0),
                    stop(1.0, [0, 0, 0], 0.0),
                ],
            )?;
            c.grain_geometry(&main_geo_ref, 0.022 * alpha, false)?;
        }
        // liquid_glass（默认）
        (_, false) => {
            let base_veil = if opts.use_live_backdrop {
                (theme.veil_opacity * lerp_f32(0.72, 0.92, clutter_t)).clamp(0.12, 0.82)
            } else {
                theme.veil_opacity
            };
            let top_boost = lerp_f32(0.08, 0.03, clutter_t);
            let bot_boost = lerp_f32(0.02, 0.01, clutter_t);
            let a_top = (base_veil + top_boost).clamp(0.12, 0.90);
            let a_mid = (base_veil - theme.veil_mid_dip).clamp(0.08, 0.86);
            let a_bot = (base_veil + bot_boost).clamp(0.10, 0.88);
            let tint_mix = 0.85 * clutter_t;
            let c_top = mix_rgb([16, 26, 46], theme.veil_tint_rgb, tint_mix);
            let c_mid = mix_rgb([8, 14, 26], theme.veil_tint_rgb, tint_mix);
            let c_bot = mix_rgb([12, 22, 42], theme.veil_tint_rgb, tint_mix);
            let axis = css_gradient_axis(b, 138.0);
            c.fill_geometry_linear(
                &main_geo_ref,
                axis,
                &[
                    stop(0.0, c_top, a_top),
                    stop(0.52, c_mid, a_mid),
                    stop(1.0, c_bot, a_bot),
                ],
            )?;
            // 顶部柔和液态高光弧光（受 glass_highlight_opacity 连续调制）
            let hi = theme.glass_highlight_opacity;
            if hi > 0.05 {
                c.fill_geometry_linear(
                    &main_geo_ref,
                    vertical_axis(b),
                    &[
                        stop(0.0, white, 0.12 * hi),
                        stop(0.28, white, 0.0),
                        stop(0.84, [56, 189, 248], 0.0),
                        stop(1.0, [56, 189, 248], 0.06 * hi),
                    ],
                )?;
            }
            c.grain_geometry(&main_geo_ref, 0.026 * alpha, false)?;
        }
        (_, true) => {
            let base_veil = if opts.use_live_backdrop {
                (theme.veil_opacity * lerp_f32(0.76, 0.92, clutter_t)).clamp(0.14, 0.82)
            } else {
                theme.veil_opacity
            };
            let top_boost = lerp_f32(0.08, 0.03, clutter_t);
            let bot_boost = lerp_f32(0.02, 0.01, clutter_t);
            let a_top = (base_veil + top_boost).clamp(0.14, 0.90);
            let a_mid = (base_veil - theme.veil_mid_dip).clamp(0.10, 0.86);
            let a_bot = (base_veil + bot_boost).clamp(0.12, 0.88);
            let tint_mix = 0.85 * clutter_t;
            let c_top = mix_rgb(white, theme.veil_tint_rgb, tint_mix);
            let c_mid = mix_rgb([242, 248, 255], theme.veil_tint_rgb, tint_mix);
            let c_bot = mix_rgb([226, 240, 255], theme.veil_tint_rgb, tint_mix);
            let axis = css_gradient_axis(b, 138.0);
            c.fill_geometry_linear(
                &main_geo_ref,
                axis,
                &[
                    stop(0.0, c_top, a_top),
                    stop(0.48, c_mid, a_mid),
                    stop(1.0, c_bot, a_bot),
                ],
            )?;
            let hi = theme.glass_highlight_opacity;
            if hi > 0.05 {
                c.fill_geometry_linear(
                    &main_geo_ref,
                    vertical_axis(b),
                    &[
                        stop(0.0, white, 0.30 * hi),
                        stop(0.32, white, 0.0),
                        stop(0.82, [125, 211, 252], 0.0),
                        stop(1.0, [125, 211, 252], 0.08 * hi),
                    ],
                )?;
            }
            c.grain_geometry(&main_geo_ref, 0.018 * alpha, false)?;
        }
    }

    // 4. 悬停指针镜面微光（Specular Sheen，仅 glossy 材质且 hover > 0.01 时绘制，静止 0 FPS）。
    let hover = opts.hover.clamp(0.0, 1.0);
    if theme.glossy
        && hover > 0.01
        && let Some([px, py]) = opts.pointer_local
    {
        let sheen_r = w.max(h) * 0.62;
        let peak = if light { 0.24 } else { 0.16 } * hover * alpha;
        c.fill_geometry_radial(
            &main_geo_ref,
            D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: D2D_POINT_2F { x: px, y: py },
                gradientOriginOffset: D2D_POINT_2F::default(),
                radiusX: sheen_r,
                radiusY: sheen_r,
            },
            &[
                D2D1_GRADIENT_STOP {
                    position: 0.0,
                    color: rgba(white, peak),
                },
                D2D1_GRADIENT_STOP {
                    position: 0.55,
                    color: rgba([186, 230, 253], peak * 0.22),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.0,
                    color: rgba(white, 0.0),
                },
            ],
        )?;
    }

    // 5. 同心超椭圆光学边缘描边（外层对比发丝线 + 内缩同心 Fresnel 折射高光环）。
    if opts.border > 0.0 {
        draw_squircle_rim(c, b, r, smoothing, &theme, alpha, opts.border, white, navy)?;
    }

    Ok(theme)
}

/// 在外层圆角卡片内部绘制精确同心圆角的嵌套子卡片（仪表槽、便签框、待办行、胶囊徽标等）。
///
/// 返回计算出的同心内圆角半径，便于进一步嵌套计算。
pub fn draw_nested_sub_surface(
    c: &Canvas,
    outer_bounds: D2D_RECT_F,
    outer_radius: f32,
    inner_bounds: D2D_RECT_F,
    theme: &SurfaceTheme,
    alpha_scale: f32,
) -> Result<f32> {
    let inner_r = concentric_inner_radius(outer_bounds, outer_radius, inner_bounds, 4.0);
    draw_sub_surface_with_radius(c, inner_bounds, inner_r, theme, alpha_scale)?;
    Ok(inner_r)
}

/// 按已计算好的同心圆角半径绘制嵌套次级表面（含阳极金属 CNC 内凹、墨水暖纸细线框、液态玻璃轻雾槽）。
pub fn draw_sub_surface_with_radius(
    c: &Canvas,
    b: D2D_RECT_F,
    radius: f32,
    theme: &SurfaceTheme,
    alpha_scale: f32,
) -> Result<()> {
    let a = alpha_scale.clamp(0.0, 1.0);
    if a <= 0.005 {
        return Ok(());
    }
    let smoothing = DEFAULT_SQUIRCLE_SMOOTHING;
    let geo: ID2D1Geometry = c.squircle_geometry(b, radius, smoothing)?.cast()?;

    match (theme.material, theme.is_light) {
        ("metal", false) => {
            let lip_b = D2D_RECT_F {
                left: b.left,
                top: b.top + 1.0,
                right: b.right,
                bottom: b.bottom + 1.0,
            };
            let lip_geo: ID2D1Geometry = c.squircle_geometry(lip_b, radius, smoothing)?.cast()?;
            c.stroke_geometry_solid(&lip_geo, rgba([255, 255, 255], 0.08 * a), 1.0)?;
            c.fill_geometry_solid(&geo, rgba([8, 10, 15], 0.34 * a))?;
            let h = (b.bottom - b.top).max(10.0);
            let top_band = (5.0 / h).clamp(0.06, 0.40);
            c.fill_geometry_linear(
                &geo,
                vertical_axis(b),
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba([0, 0, 0], 0.52 * a),
                    },
                    D2D1_GRADIENT_STOP {
                        position: top_band,
                        color: rgba([0, 0, 0], 0.0),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba([0, 0, 0], 0.0),
                    },
                ],
            )?;
            let rim_b = inset_rect(b, 0.5);
            let rim_geo: ID2D1Geometry = c
                .squircle_geometry(rim_b, concentric_radius(radius, 0.5, 1.0), smoothing)?
                .cast()?;
            c.stroke_geometry_solid(&rim_geo, rgba([0, 0, 0], 0.44 * a), 1.0)
        }
        ("metal", true) => {
            let lip_b = D2D_RECT_F {
                left: b.left,
                top: b.top + 1.0,
                right: b.right,
                bottom: b.bottom + 1.0,
            };
            let lip_geo: ID2D1Geometry = c.squircle_geometry(lip_b, radius, smoothing)?.cast()?;
            c.stroke_geometry_solid(&lip_geo, rgba([255, 255, 255], 0.80 * a), 1.0)?;
            c.fill_geometry_solid(&geo, rgba([255, 255, 255], 0.44 * a))?;
            let h = (b.bottom - b.top).max(10.0);
            let top_band = (5.0 / h).clamp(0.06, 0.40);
            c.fill_geometry_linear(
                &geo,
                vertical_axis(b),
                &[
                    D2D1_GRADIENT_STOP {
                        position: 0.0,
                        color: rgba([15, 23, 42], 0.14 * a),
                    },
                    D2D1_GRADIENT_STOP {
                        position: top_band,
                        color: rgba([15, 23, 42], 0.0),
                    },
                    D2D1_GRADIENT_STOP {
                        position: 1.0,
                        color: rgba([15, 23, 42], 0.0),
                    },
                ],
            )?;
            let rim_b = inset_rect(b, 0.5);
            let rim_geo: ID2D1Geometry = c
                .squircle_geometry(rim_b, concentric_radius(radius, 0.5, 1.0), smoothing)?
                .cast()?;
            c.stroke_geometry_solid(&rim_geo, rgba([15, 23, 42], 0.14 * a), 1.0)
        }
        ("paper", _) => {
            c.fill_geometry_solid(
                &geo,
                rgba(theme.sub_surface_rgb, theme.sub_surface_alpha * a),
            )?;
            let rim_b = inset_rect(b, 0.4);
            let rim_geo: ID2D1Geometry = c
                .squircle_geometry(rim_b, concentric_radius(radius, 0.4, 1.0), smoothing)?
                .cast()?;
            // 墨水暖纸使用极细 0.75px 印刷发丝边框
            c.stroke_geometry_solid(
                &rim_geo,
                rgba(theme.sub_surface_border_rgb, theme.sub_surface_border_alpha * a),
                0.75,
            )
        }
        ("borderless", _) => c.fill_geometry_solid(
            &geo,
            rgba(theme.sub_surface_rgb, theme.sub_surface_alpha * a),
        ),
        _ => {
            c.fill_geometry_solid(
                &geo,
                rgba(theme.sub_surface_rgb, theme.sub_surface_alpha * a),
            )?;
            if theme.sub_surface_border_alpha > 0.005 {
                let rim_b = inset_rect(b, 0.5);
                let rim_geo: ID2D1Geometry = c
                    .squircle_geometry(rim_b, concentric_radius(radius, 0.5, 1.0), smoothing)?
                    .cast()?;
                c.stroke_geometry_solid(
                    &rim_geo,
                    rgba(theme.sub_surface_border_rgb, theme.sub_surface_border_alpha * a),
                    1.0,
                )?;
            }
            Ok(())
        }
    }
}

#[inline]
fn vertical_axis(b: D2D_RECT_F) -> D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: (b.left + b.right) * 0.5,
            y: b.top,
        },
        endPoint: D2D_POINT_2F {
            x: (b.left + b.right) * 0.5,
            y: b.bottom,
        },
    }
}

/// W3C CSS `linear-gradient(<angle>deg, ...)` 标准渐变轴起止点。
pub fn css_gradient_axis(b: D2D_RECT_F, angle_deg: f32) -> D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
    let rad = angle_deg.to_radians();
    let dx = rad.sin();
    let dy = -rad.cos();
    let cx = (b.left + b.right) * 0.5;
    let cy = (b.top + b.bottom) * 0.5;
    let hw = (b.right - b.left).max(1.0) * 0.5;
    let hh = (b.bottom - b.top).max(1.0) * 0.5;
    let half_len = hw * dx.abs() + hh * dy.abs();
    D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
        startPoint: D2D_POINT_2F {
            x: cx - dx * half_len,
            y: cy - dy * half_len,
        },
        endPoint: D2D_POINT_2F {
            x: cx + dx * half_len,
            y: cy + dy * half_len,
        },
    }
}

/// 在严格裁剪到 G2 超椭圆内部的前提下绘制阳极氧化微细非周期拉丝纹（避免规律条码感）。
fn draw_metal_brushing_clipped(
    c: &Canvas,
    b: D2D_RECT_F,
    clip_geo: &ID2D1Geometry,
    rgb: [u8; 3],
    alpha: f32,
) -> Result<()> {
    let start_x = b.left.ceil() as i32;
    let end_x = b.right.floor() as i32;
    if end_x <= start_x {
        return Ok(());
    }
    c.with_masked_opacity(b, 1.0, Some(clip_geo.clone()), || {
        // 轻度伪随机步进（2~4px 交替）模拟真实阳极铝微拉丝质感
        let mut x = start_x;
        let mut idx = 0u32;
        let mut rects = Vec::new();
        while x < end_x {
            let fx = x as f32;
            if fx + 1.0 <= b.right {
                rects.push(windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT {
                    rect: D2D_RECT_F {
                        left: fx,
                        top: b.top,
                        right: fx + 1.0,
                        bottom: b.bottom,
                    },
                    radiusX: 0.0,
                    radiusY: 0.0,
                });
            }
            let step = match (idx.wrapping_mul(2654435761) >> 30) & 3 {
                0 => 2,
                1 | 2 => 3,
                _ => 4,
            };
            x += step;
            idx = idx.wrapping_add(1);
        }
        c.solid_round_rects(rects, rgba(rgb, alpha))
    })
}

/// 阳极氧化金属底部内凹暗角 `inset 0 -2px 4px`。
fn draw_metal_bottom_bevel(
    c: &Canvas,
    b: D2D_RECT_F,
    geo: &ID2D1Geometry,
    rgb: [u8; 3],
    peak_alpha: f32,
) -> Result<()> {
    let h = (b.bottom - b.top).max(12.0);
    let band = (6.0 / h).clamp(0.02, 0.25);
    c.fill_geometry_linear(
        geo,
        vertical_axis(b),
        &[
            D2D1_GRADIENT_STOP {
                position: 0.0,
                color: rgba(rgb, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0 - band,
                color: rgba(rgb, 0.0),
            },
            D2D1_GRADIENT_STOP {
                position: 1.0,
                color: rgba(rgb, peak_alpha),
            },
        ],
    )
}

/// 同心双层超椭圆光学边缘描边（外层对比发丝线 + 内缩同心 Fresnel 折射高光环）。
#[allow(clippy::too_many_arguments)]
fn draw_squircle_rim(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    smoothing: f32,
    theme: &SurfaceTheme,
    alpha: f32,
    border: f32,
    white: [u8; 3],
    navy: [u8; 3],
) -> Result<()> {
    let outer_b = inset_rect(b, 0.45 * border);
    let outer_r = concentric_radius(r, 0.45 * border, 0.5);
    let outer_geo: ID2D1Geometry = c.squircle_geometry(outer_b, outer_r, smoothing)?.cast()?;

    let inner_b = inset_rect(b, 1.3 * border);
    let inner_r = concentric_radius(r, 1.3 * border, 0.5);
    let inner_geo: ID2D1Geometry = c.squircle_geometry(inner_b, inner_r, smoothing)?.cast()?;

    let stop = |position: f32, rgb: [u8; 3], a: f32| D2D1_GRADIENT_STOP {
        position,
        color: rgba(rgb, (a * alpha).clamp(0.0, 1.0)),
    };
    let diag = css_gradient_axis(b, 135.0);
    let vert = vertical_axis(b);
    let g_norm = theme.glass_intensity as f32 / 100.0;

    match (theme.material, theme.is_light) {
        // 去边框化：仅保留极微弱的顶部高光/发丝反光，依靠轻柔阴影和材质明暗反差建立层次。
        ("glass", light) => c.stroke_geometry_linear(
            &outer_geo,
            vert,
            &[
                stop(0.0, white, if light { 0.34 } else { 0.14 }),
                stop(0.32, white, 0.0),
                stop(1.0, white, 0.0),
            ],
            0.75 * border,
        ),
        ("solid", light) => c.stroke_geometry_linear(
            &outer_geo,
            vert,
            &[
                stop(0.0, if light { white } else { white }, if light { 0.20 } else { 0.06 }),
                stop(0.35, white, 0.0),
                stop(1.0, white, 0.0),
            ],
            0.75 * border,
        ),
        ("paper", false) => c.stroke_geometry_solid(
            &outer_geo,
            rgba([236, 232, 222], 0.06 * alpha),
            0.75 * border,
        ),
        ("paper", true) => c.stroke_geometry_solid(
            &outer_geo,
            rgba([36, 33, 28], 0.06 * alpha),
            0.75 * border,
        ),
        ("mica", false) => c.stroke_geometry_linear(
            &outer_geo,
            vert,
            &[
                stop(0.0, white, 0.08),
                stop(0.35, white, 0.0),
                stop(1.0, white, 0.0),
            ],
            0.75 * border,
        ),
        ("mica", true) => c.stroke_geometry_linear(
            &outer_geo,
            vert,
            &[
                stop(0.0, white, 0.30),
                stop(0.35, white, 0.0),
                stop(1.0, white, 0.0),
            ],
            0.75 * border,
        ),
        ("obsidian", _) => c.stroke_geometry_linear(
            &inner_geo,
            vert,
            &[
                stop(0.0, [226, 238, 255], 0.14),
                stop(0.24, white, 0.0),
                stop(1.0, [0, 0, 0], 0.12),
            ],
            0.75 * border,
        ),
        ("metal", false) => c.stroke_geometry_linear(
            &inner_geo,
            vert,
            &[
                stop(0.0, white, 0.16),
                stop(0.24, white, 0.0),
                stop(1.0, [0, 0, 0], 0.14),
            ],
            0.8 * border,
        ),
        ("metal", true) => c.stroke_geometry_linear(
            &inner_geo,
            vert,
            &[
                stop(0.0, white, 0.45),
                stop(0.26, white, 0.0),
                stop(1.0, navy, 0.04),
            ],
            0.8 * border,
        ),
        ("acrylic", false) => {
            // 去外层黑边，仅保留克制的顶亮内高光
            c.stroke_geometry_linear(
                &inner_geo,
                diag,
                &[
                    stop(0.0, white, 0.12),
                    stop(0.45, white, 0.03),
                    stop(1.0, white, 0.0),
                ],
                0.85 * border,
            )
        }
        ("acrylic", true) => {
            c.stroke_geometry_linear(
                &inner_geo,
                diag,
                &[
                    stop(0.0, white, 0.40),
                    stop(0.40, white, 0.08),
                    stop(1.0, white, 0.0),
                ],
                0.85 * border,
            )
        }
        // liquid_glass：去除显式外发丝硬边，仅保留柔和内层 Fresnel 折光高光
        (_, false) => {
            c.stroke_geometry_linear(
                &inner_geo,
                diag,
                &[
                    stop(0.0, white, lerp_f32(0.18, 0.46, g_norm)),
                    stop(0.32, white, lerp_f32(0.02, 0.06, g_norm)),
                    stop(0.68, [56, 189, 248], lerp_f32(0.05, 0.22, g_norm)),
                    stop(1.0, white, lerp_f32(0.10, 0.26, g_norm)),
                ],
                1.0 * border,
            )
        }
        (_, true) => {
            c.stroke_geometry_linear(
                &inner_geo,
                diag,
                &[
                    stop(0.0, white, lerp_f32(0.36, 0.65, g_norm)),
                    stop(0.32, white, lerp_f32(0.06, 0.14, g_norm)),
                    stop(0.66, [125, 211, 252], lerp_f32(0.06, 0.24, g_norm)),
                    stop(1.0, white, lerp_f32(0.24, 0.48, g_norm)),
                ],
                1.0 * border,
            )
        }
    }
}

/// 双层物理外投影（近距接触阴影 Contact Shadow + 广域柔和环境阴影 Ambient Shadow），
/// 严格在排除 G2 超椭圆内部的遮罩中绘制，保证半透明玻璃通透不发灰。
#[allow(clippy::too_many_arguments)]
fn draw_dual_physical_shadow(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    smoothing: f32,
    excluded_geo: &ID2D1Geometry,
    theme: &SurfaceTheme,
    alpha: f32,
    navy: [u8; 3],
    warm_shadow: [u8; 3],
) -> Result<()> {
    // (rgb, contact_alpha, contact_dy, contact_spread, ambient_alpha, ambient_dy, ambient_spread)
    // 克制、柔和的环境阴影，消除发黑、发脏的厚重感。
    let (rgb, c_a, c_dy, c_sp, a_a, a_dy, a_sp) = match (theme.material, theme.is_light) {
        ("glass", true) => ([17, 19, 27], 0.0, 0.0, 0.0, 0.045, 6.0, 10.0),
        ("glass", false) => ([0; 3], 0.0, 0.0, 0.0, 0.12, 8.0, 12.0),
        ("solid", true) => ([17, 19, 27], 0.0, 0.0, 0.0, 0.04, 6.0, 9.0),
        ("solid", false) => ([0; 3], 0.0, 0.0, 0.0, 0.11, 7.0, 10.0),
        ("acrylic", false) => ([0, 0, 0], 0.06, 1.5, 2.5, 0.11, 8.0, 11.0),
        ("acrylic", true) => ([0, 0, 0], 0.02, 1.0, 2.0, 0.04, 6.0, 9.0),
        ("mica", false) => ([0, 0, 0], 0.05, 1.5, 2.5, 0.10, 7.0, 10.0),
        ("mica", true) => (navy, 0.02, 1.0, 2.0, 0.035, 6.0, 9.0),
        ("metal", false) => ([0, 0, 0], 0.09, 2.0, 3.0, 0.14, 9.0, 12.0),
        ("metal", true) => (navy, 0.04, 1.5, 2.5, 0.055, 7.0, 10.0),
        ("paper", false) => ([0, 0, 0], 0.08, 1.5, 2.5, 0.12, 7.0, 10.0),
        ("paper", true) => (warm_shadow, 0.03, 1.0, 2.0, 0.045, 6.0, 9.0),
        ("obsidian", _) => ([0, 0, 0], 0.10, 2.0, 3.0, 0.16, 10.0, 13.0),
        (_, false) => ([0, 0, 0], 0.06, 1.5, 2.5, 0.12, 8.0, 12.0),
        (_, true) => (navy, 0.025, 1.0, 2.0, 0.05, 7.0, 11.0),
    };

    let outer = D2D_RECT_F {
        left: b.left - a_sp - 4.0,
        top: b.top - a_sp * 0.5 - 2.0,
        right: b.right + a_sp + 4.0,
        bottom: b.bottom + a_dy + a_sp + 4.0,
    };

    c.with_excluded_geometry(outer, excluded_geo, || {
        // 第一层：紧贴底部的近距接触阴影（4 层高斯衰减，增强桌面锚定感）
        draw_shadow_band(c, b, r, smoothing, rgb, c_a * alpha, c_dy, c_sp, 4)?;
        // 第二层：柔和广域环境阴影（10 层高斯衰减，顺滑无阶梯条纹）
        draw_shadow_band(c, b, r, smoothing, rgb, a_a * alpha, a_dy, a_sp, 10)?;

        // 阳极金属专属 CNC 立体硬质底座：`0 2px 0 #0e1015` (dark) / `0 2px 0 #9aa2b0` (light)
        if theme.material == "metal" {
            let lip_rgb = if theme.is_light { [154, 162, 176] } else { [14, 16, 21] };
            let lip_b = D2D_RECT_F {
                left: b.left,
                top: b.top + 2.0,
                right: b.right,
                bottom: b.bottom + 2.0,
            };
            let lip_geo: ID2D1Geometry = c.squircle_geometry(lip_b, r, smoothing)?.cast()?;
            c.fill_geometry_solid(&lip_geo, rgba(lip_rgb, alpha))?;
        }
        Ok(())
    })
}

#[allow(clippy::too_many_arguments)]
fn draw_shadow_band(
    c: &Canvas,
    b: D2D_RECT_F,
    r: f32,
    smoothing: f32,
    rgb: [u8; 3],
    total_alpha: f32,
    max_dy: f32,
    max_spread: f32,
    layers: usize,
) -> Result<()> {
    if total_alpha <= 0.001 || layers == 0 {
        return Ok(());
    }
    let mut sum = 0.0f32;
    let mut weights = [0.0f32; 12];
    let n = layers.min(12);
    for (k, slot) in weights.iter_mut().take(n).enumerate() {
        let t = (k as f32 + 0.5) / n as f32;
        let w = (-3.4 * t * t).exp();
        *slot = w;
        sum += w;
    }
    for (k, &w) in weights.iter().take(n).enumerate() {
        let t = (k as f32 + 1.0) / n as f32;
        let dy = max_dy * t;
        let sp = max_spread * t;
        let layer_b = D2D_RECT_F {
            left: b.left - sp,
            top: b.top + dy - sp * 0.30,
            right: b.right + sp,
            bottom: b.bottom + dy + sp * 0.70,
        };
        let layer_r = r + sp * 0.58;
        let la = (total_alpha * (w / sum)).clamp(0.0, 1.0);
        if la > 0.0008 {
            let geo: ID2D1Geometry = c.squircle_geometry(layer_b, layer_r, smoothing)?.cast()?;
            c.fill_geometry_solid(&geo, rgba(rgb, la))?;
        }
    }
    Ok(())
}
