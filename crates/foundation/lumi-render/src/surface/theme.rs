//! 7 套物理材质与材质-内容联动契约（SurfaceTheme）。
//!
//! 1:1 对齐定稿 `prototype/widgets-studio/materials.js`：
//! 1. `liquid_glass` — 液态玻璃（可调通透度 0..=100、Fresnel 折射描边、顶弧反光、悬停流光）
//! 2. `acrylic` — Win11 Fluent 亚克力（中性磨砂、细腻噪点、顶亮底暗 1px 描边）
//! 3. `mica` — 哑光云母（90% 陶瓷柔雾 + ~10% 局部壁纸环境色温、零反光）
//! 4. `metal` — 阳极氧化金属（155° 三段阳极光泽 + 微拉丝 + CNC 硬质倒角）
//! 5. `paper` — 墨水暖纸（纯单色印刷契约 `MonochromeInk`、零霓虹、纸浆纤维）
//! 6. `obsidian` — 暗夜黑曜（极低反射深邃釉面 + 冷白釉光）
//! 7. `borderless` — 无界悬浮（对比度自动判定 + 不足 4.5:1 时自动柔光底衬 Scrim）

use lumi_core::config::normalize_surface_material_key;

/// 7 套标准物理材质 ID。
pub const MATERIAL_IDS: [&str; 7] = [
    "liquid_glass",
    "acrylic",
    "mica",
    "metal",
    "paper",
    "obsidian",
    "borderless",
];

/// 高干扰背景或无界材质下的轻量文字背影 / 微弱外发光参数。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceTextBackdrop {
    pub rgb: [u8; 3],
    pub opacity: f32,
    pub offset_y: f32,
    pub spread: f32,
    /// `true` 表示无界悬浮的标准双层投影；`false` 表示玻璃/亚克力轻量外发光（大字号自动衰减防重影）。
    pub strong_drop_shadow: bool,
}

/// 逐卡片局部壁纸区域采样结果（亮度分布 + 高频复杂度 + 环境主色）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LocalWallpaperSample {
    /// 局部区域中位数 WCAG 相对亮度（0.0..=1.0）。
    pub luma: f32,
    /// 局部背景是否偏亮（阈值 0.42，与原型一致）。
    pub is_light: bool,
    /// 局部区域平均 sRGB 环境色（用于云母/玻璃/无界底衬合成）。
    pub tint_rgb: [u8; 3],
    /// 局部区域 P10 暗端 WCAG 相对亮度（0.0..=1.0）。
    pub luma_p10: f32,
    /// 局部区域 P90 亮端 WCAG 相对亮度（0.0..=1.0）。
    pub luma_p90: f32,
    /// 局部亮度跨度 `P90 - P10`（识别“亮天+暗叶”等双峰高反差背景）。
    pub luma_spread: f32,
    /// 相邻采样网格点的平均亮度差（识别树叶/建筑等高频杂乱纹理）。
    pub edge_complexity: f32,
    /// 由 `luma_spread` 与 `edge_complexity` 综合归一化的背景干扰度（0.0..=1.0）。
    pub clutter_score: f32,
}

impl LocalWallpaperSample {
    pub fn fallback(light: bool) -> Self {
        if light {
            Self::uniform(0.82, [232, 238, 248])
        } else {
            Self::uniform(0.08, [20, 26, 40])
        }
    }

    /// 构造低干扰均匀背景采样（便于无壁纸回退与单元测试）。
    pub fn uniform(luma: f32, tint_rgb: [u8; 3]) -> Self {
        let luma = luma.clamp(0.0, 1.0);
        Self {
            luma,
            is_light: luma >= 0.42,
            tint_rgb,
            luma_p10: luma,
            luma_p90: luma,
            luma_spread: 0.0,
            edge_complexity: 0.0,
            clutter_score: 0.0,
        }
    }

    /// 动态壁纸（如 Wallpaper Engine）无法采样静态像素时的保守双峰高干扰兜底画像，
    /// 驱动第 3 层抬升磨砂底衬并开启小字微外发光，确保未知高反差动态背景下的文字可读性。
    pub fn live_unknown(light: bool) -> Self {
        let luma = if light { 0.72 } else { 0.18 };
        let tint_rgb = if light { [228, 234, 244] } else { [24, 30, 44] };
        let luma_p10 = 0.05;
        let luma_p90 = 0.75;
        let luma_spread = luma_p90 - luma_p10;
        let edge_complexity = 0.20;
        Self {
            luma,
            is_light: light,
            tint_rgb,
            luma_p10,
            luma_p90,
            luma_spread,
            edge_complexity,
            clutter_score: compute_clutter_score(luma_spread, edge_complexity),
        }
    }
}

/// 由亮度跨度（P90 - P10）与相邻网格平均亮度差综合计算背景干扰度（0.0..=1.0）。
pub fn compute_clutter_score(luma_spread: f32, edge_complexity: f32) -> f32 {
    let spread_norm = ((luma_spread - 0.12) / 0.48).clamp(0.0, 1.0);
    let edge_norm = ((edge_complexity - 0.03) / 0.17).clamp(0.0, 1.0);
    (0.65 * spread_norm + 0.35 * edge_norm)
        .max(spread_norm * 0.85)
        .clamp(0.0, 1.0)
}

/// 将 WCAG 线性相对亮度（0.0..=1.0）转换为等价中性灰 sRGB 三元组。
pub fn srgb_gray_from_luma(luma: f32) -> [u8; 3] {
    let l = luma.clamp(0.0, 1.0);
    let s = if l <= 0.003_130_8 {
        l * 12.92
    } else {
        1.055 * l.powf(1.0 / 2.4) - 0.055
    };
    let v = (s * 255.0).round().clamp(0.0, 255.0) as u8;
    [v, v, v]
}

/// 在第 3 层最薄处（`alpha - mid_dip`）分别与 P10/P90 两端合成，若任一端不足 `target_contrast`
/// 则二分抬高底衬不透明度至刚好满足目标阈值（不超过 `max_veil`）。
#[allow(clippy::too_many_arguments)]
fn ensure_wcag_veil_opacity(
    ink_rgb: [u8; 3],
    veil_rgb: [u8; 3],
    luma_p10: f32,
    luma_p90: f32,
    initial_veil: f32,
    mid_dip: f32,
    target_contrast: f32,
    max_veil: f32,
) -> f32 {
    let bg_dark = srgb_gray_from_luma(luma_p10);
    let bg_bright = srgb_gray_from_luma(luma_p90);
    let min_contrast = |alpha: f32| {
        let eff = (alpha - mid_dip).clamp(0.0, 1.0);
        let c_dark = contrast_ratio(ink_rgb, mix_rgb(bg_dark, veil_rgb, eff));
        let c_bright = contrast_ratio(ink_rgb, mix_rgb(bg_bright, veil_rgb, eff));
        c_dark.min(c_bright)
    };
    let start = initial_veil.clamp(0.0, max_veil);
    if min_contrast(start) >= target_contrast {
        return start;
    }
    let mut lo = start;
    let mut hi = max_veil.max(start);
    for _ in 0..16 {
        let mid = (lo + hi) * 0.5;
        if min_contrast(mid) >= target_contrast {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    hi
}

/// 主题极性输入。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThemePolarity {
    Light,
    Dark,
    Auto,
}

/// 材质对应的图表与装饰风格契约。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChartMode {
    LuminousGlass,
    FluentAcrylic,
    SoftMica,
    CncPrecision,
    MonochromeInk,
    ObsidianGlow,
    EditorialPoster,
}

/// 材质专属语义强调色调色板。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SurfaceAccentPalette {
    pub primary: [u8; 3],
    pub secondary: [u8; 3],
    pub warn: [u8; 3],
    pub ok: [u8; 3],
}

/// 解析后的完整物理表面与内容契约。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceTheme {
    pub material: &'static str,
    pub is_light: bool,
    pub ink_rgb: [u8; 3],
    pub muted_alpha: f32,
    pub hairline_alpha: f32,
    pub effective_bg_rgb: [u8; 3],
    pub sub_surface_rgb: [u8; 3],
    pub sub_surface_alpha: f32,
    pub sub_surface_border_rgb: [u8; 3],
    pub sub_surface_border_alpha: f32,
    pub chart_mode: ChartMode,
    pub allow_neon_gradient: bool,
    /// Dock 悬浮窗使用该材质时是否允许启用 Win32 DWM 超椭圆实时模糊。
    pub use_dwm_blur_on_dock: bool,
    /// 是否启用悬停指针镜面微光（Specular Sheen）。
    pub glossy: bool,
    pub veil_opacity: f32,
    pub glass_intensity: u32,
    pub glass_highlight_opacity: f32,
    /// 无界材质在低对比度花壁纸下是否自动叠加柔和底衬保护。
    pub borderless_scrim: Option<([u8; 3], f32)>,
    pub accent: SurfaceAccentPalette,
    pub local_tint_rgb: [u8; 3],
    /// 局部壁纸综合干扰度（0.0..=1.0），供第 2 层动态宽模糊跨淡与第 3 层保护共享。
    pub clutter_score: f32,
    /// 第 3 层主雾面底衬实际使用的着色基准（高干扰下已微混局部 `tint_rgb`）。
    pub veil_tint_rgb: [u8; 3],
    /// 第 3 层渐变中段相对 `veil_opacity` 的最大减薄量（供最恶劣对比度核算与绘制 1:1 对齐）。
    pub veil_mid_dip: f32,
    /// 轻量文字背影 / 微弱外发光契约（无界悬浮常驻，玻璃/亚克力仅在高干扰时激活）。
    pub text_backdrop: Option<SurfaceTextBackdrop>,
}

#[inline]
pub fn mix_rgb(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    let k = t.clamp(0.0, 1.0);
    [
        (a[0] as f32 + (b[0] as f32 - a[0] as f32) * k).round() as u8,
        (a[1] as f32 + (b[1] as f32 - a[1] as f32) * k).round() as u8,
        (a[2] as f32 + (b[2] as f32 - a[2] as f32) * k).round() as u8,
    ]
}

#[inline]
pub fn lerp_f32(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t.clamp(0.0, 1.0)
}

/// W3C WCAG 2.1 sRGB 相对亮度（0.0..=1.0）。
pub fn relative_luminance(rgb: [u8; 3]) -> f32 {
    let channel = |c: u8| {
        let s = (c as f32 / 255.0).clamp(0.0, 1.0);
        if s <= 0.03928 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2])
}

/// W3C WCAG 2.1 对比度（1.0..=21.0）。
pub fn contrast_ratio(fg: [u8; 3], bg: [u8; 3]) -> f32 {
    let l1 = relative_luminance(fg);
    let l2 = relative_luminance(bg);
    let hi = l1.max(l2);
    let lo = l1.min(l2);
    (hi + 0.05) / (lo + 0.05)
}

/// 1:1 解析 7 套物理材质的表面参数与内容配色契约。
pub fn resolve_surface_theme(
    raw_material: &str,
    polarity: ThemePolarity,
    local: LocalWallpaperSample,
    glass_intensity: u32,
    accent_rgb: Option<[u8; 3]>,
) -> SurfaceTheme {
    let material = normalize_surface_material_key(raw_material);
    let clutter_t = ((local.clutter_score - 0.35) / 0.65).clamp(0.0, 1.0);
    // 双峰高反差（如亮天+暗叶）下不再按中位数硬套浅底深字，仅当整体明确偏亮时才选浅色磨砂。
    let auto_is_light = if local.luma_spread >= 0.40 {
        local.luma >= 0.58 && relative_luminance(local.tint_rgb) >= 0.40
    } else {
        local.is_light
    };
    let is_light = if material == "obsidian" {
        false
    } else {
        match polarity {
            ThemePolarity::Light => true,
            ThemePolarity::Dark => false,
            ThemePolarity::Auto => auto_is_light,
        }
    };
    let glass_intensity = glass_intensity.min(100);
    let g_norm = glass_intensity as f32 / 100.0;
    let accent_base = accent_rgb.unwrap_or(if is_light { [2, 132, 199] } else { [56, 189, 248] });

    match material {
        "acrylic" => {
            let pure_base = if is_light { [252, 252, 252] } else { [40, 42, 46] };
            let veil_tint_rgb = mix_rgb(pure_base, local.tint_rgb, 0.08 * clutter_t);
            let ink_rgb = if is_light { [24, 24, 27] } else { [244, 244, 246] };
            let base_alpha = lerp_f32(
                if is_light { 0.80 } else { 0.82 },
                if is_light { 0.64 } else { 0.66 },
                g_norm,
            );
            let raw_alpha = (base_alpha + 0.08 * clutter_t).clamp(0.64, 0.86);
            let ac_alpha = ensure_wcag_veil_opacity(
                ink_rgb,
                veil_tint_rgb,
                local.luma_p10,
                local.luma_p90,
                raw_alpha,
                0.0,
                4.65,
                0.88,
            );
            let text_backdrop = (clutter_t > 0.01).then(|| SurfaceTextBackdrop {
                rgb: if is_light { [255, 255, 255] } else { [0, 0, 0] },
                opacity: lerp_f32(0.12, 0.28, clutter_t),
                offset_y: if is_light { 0.25 } else { 0.60 },
                spread: if is_light { 0.70 } else { 0.65 },
                strong_drop_shadow: false,
            });
            let effective_bg_rgb = mix_rgb(local.tint_rgb, veil_tint_rgb, ac_alpha);
            SurfaceTheme {
                material,
                is_light,
                ink_rgb,
                muted_alpha: lerp_f32(0.68, 0.78, clutter_t),
                hairline_alpha: if is_light { 0.08 } else { 0.09 },
                effective_bg_rgb,
                sub_surface_rgb: [255, 255, 255],
                sub_surface_alpha: if is_light { 0.68 } else { 0.055 },
                sub_surface_border_rgb: if is_light { [0, 0, 0] } else { [255, 255, 255] },
                sub_surface_border_alpha: if is_light { 0.03 } else { 0.04 },
                chart_mode: ChartMode::FluentAcrylic,
                allow_neon_gradient: true,
                use_dwm_blur_on_dock: true,
                glossy: false,
                veil_opacity: ac_alpha,
                glass_intensity,
                glass_highlight_opacity: 0.0,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: if is_light { [0, 103, 192] } else { [96, 205, 255] },
                    secondary: if is_light { [79, 70, 229] } else { [167, 139, 250] },
                    warn: if is_light { [194, 65, 12] } else { [252, 225, 0] },
                    ok: if is_light { [15, 123, 15] } else { [108, 203, 95] },
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb,
                veil_mid_dip: 0.0,
                text_backdrop,
            }
        }
        "paper" => {
            let effective_bg_rgb = if is_light { [244, 241, 234] } else { [30, 29, 27] };
            let ink_rgb = if is_light { [26, 25, 22] } else { [236, 232, 222] };
            let ink_accent = if is_light { [44, 41, 36] } else { [224, 219, 208] };
            let ink_secondary = if is_light { [120, 113, 102] } else { [168, 162, 150] };
            SurfaceTheme {
                material,
                is_light,
                ink_rgb,
                muted_alpha: 0.64,
                hairline_alpha: 0.14,
                effective_bg_rgb,
                sub_surface_rgb: ink_rgb,
                sub_surface_alpha: if is_light { 0.045 } else { 0.055 },
                sub_surface_border_rgb: ink_rgb,
                sub_surface_border_alpha: if is_light { 0.08 } else { 0.09 },
                chart_mode: ChartMode::MonochromeInk,
                allow_neon_gradient: false,
                use_dwm_blur_on_dock: false,
                glossy: false,
                veil_opacity: 1.0,
                glass_intensity,
                glass_highlight_opacity: 0.0,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: ink_accent,
                    secondary: ink_secondary,
                    warn: if is_light { [138, 62, 34] } else { [214, 152, 112] },
                    ok: ink_accent,
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb: effective_bg_rgb,
                veil_mid_dip: 0.0,
                text_backdrop: None,
            }
        }
        "metal" => {
            let effective_bg_rgb = if is_light { [210, 215, 223] } else { [33, 37, 46] };
            let ink_rgb = if is_light { [18, 24, 38] } else { [234, 240, 248] };
            SurfaceTheme {
                material,
                is_light,
                ink_rgb,
                muted_alpha: 0.68,
                hairline_alpha: 0.14,
                effective_bg_rgb,
                sub_surface_rgb: if is_light { [255, 255, 255] } else { [8, 10, 15] },
                sub_surface_alpha: if is_light { 0.44 } else { 0.34 },
                sub_surface_border_rgb: if is_light { [15, 23, 42] } else { [0, 0, 0] },
                sub_surface_border_alpha: if is_light { 0.08 } else { 0.24 },
                chart_mode: ChartMode::CncPrecision,
                allow_neon_gradient: false,
                use_dwm_blur_on_dock: false,
                glossy: false,
                veil_opacity: 1.0,
                glass_intensity,
                glass_highlight_opacity: 0.0,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: if is_light { [15, 118, 110] } else { [52, 211, 153] },
                    secondary: if is_light { [3, 105, 161] } else { [56, 189, 248] },
                    warn: if is_light { [180, 83, 9] } else { [251, 146, 60] },
                    ok: if is_light { [4, 120, 87] } else { [52, 211, 153] },
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb: effective_bg_rgb,
                veil_mid_dip: 0.0,
                text_backdrop: None,
            }
        }
        "obsidian" => {
            let effective_bg_rgb = mix_rgb(local.tint_rgb, [12, 14, 21], 0.88);
            SurfaceTheme {
                material,
                is_light: false,
                ink_rgb: [246, 248, 252],
                muted_alpha: 0.64,
                hairline_alpha: 0.10,
                effective_bg_rgb,
                sub_surface_rgb: [255, 255, 255],
                sub_surface_alpha: 0.055,
                sub_surface_border_rgb: [255, 255, 255],
                sub_surface_border_alpha: 0.04,
                chart_mode: ChartMode::ObsidianGlow,
                allow_neon_gradient: true,
                use_dwm_blur_on_dock: false,
                glossy: true,
                veil_opacity: 0.94,
                glass_intensity,
                glass_highlight_opacity: 0.35,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: mix_rgb(accent_base, [125, 211, 252], 0.35),
                    secondary: [167, 139, 250],
                    warn: [251, 191, 36],
                    ok: [52, 211, 153],
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb: [12, 14, 21],
                veil_mid_dip: 0.0,
                text_backdrop: None,
            }
        }
        "glass" | "solid" | "mica" => {
            // 哑光云母：90% 高浓哑光雾面陶瓷质感，温和染入 ~10% 局部壁纸环境色温；零镜面高光
            let mica_base = if is_light { [245, 246, 249] } else { [25, 28, 36] };
            let mica_tinted = mix_rgb(mica_base, local.tint_rgb, if is_light { 0.10 } else { 0.12 });
            let mica_alpha = if is_light { 0.92 } else { 0.90 };
            let (mica_tinted, mica_alpha) = match (material, is_light) {
                ("solid", true) => ([255; 3], 1.0),
                ("solid", false) => ([25, 27, 35], 1.0),
                ("glass", true) => ([255; 3], 0.40 + 0.22 * g_norm),
                ("glass", false) => ([22, 25, 34], 0.38 + 0.22 * g_norm),
                _ => (mica_tinted, mica_alpha),
            };
            let effective_bg_rgb = mix_rgb(local.tint_rgb, mica_tinted, mica_alpha);
            SurfaceTheme {
                material,
                is_light,
                ink_rgb: if is_light { [20, 22, 29] } else { [240, 241, 248] },
                muted_alpha: 0.82,
                hairline_alpha: 0.10,
                effective_bg_rgb,
                sub_surface_rgb: if is_light { [15, 23, 42] } else { [255, 255, 255] },
                sub_surface_alpha: if is_light { 0.045 } else { 0.06 },
                sub_surface_border_rgb: if is_light { [15, 23, 42] } else { [255, 255, 255] },
                sub_surface_border_alpha: 0.0,
                chart_mode: ChartMode::SoftMica,
                allow_neon_gradient: true,
                use_dwm_blur_on_dock: material != "solid",
                glossy: false,
                veil_opacity: mica_alpha,
                glass_intensity,
                glass_highlight_opacity: 0.0,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: accent_base,
                    secondary: if is_light { [99, 102, 241] } else { [167, 139, 250] },
                    warn: if is_light { [217, 119, 6] } else { [251, 191, 36] },
                    ok: if is_light { [5, 150, 105] } else { [52, 211, 153] },
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb: mica_tinted,
                veil_mid_dip: 0.0,
                text_backdrop: None,
            }
        }
        "borderless" => {
            let light_ink = [252, 253, 255];
            let dark_ink = [12, 18, 30];
            let c_light = contrast_ratio(light_ink, local.tint_rgb);
            let c_dark = contrast_ratio(dark_ink, local.tint_rgb);
            let use_dark_ink = match polarity {
                ThemePolarity::Auto => {
                    if local.luma_spread >= 0.40 {
                        auto_is_light
                    } else {
                        c_dark >= c_light
                    }
                }
                ThemePolarity::Light => true,
                ThemePolarity::Dark => false,
            };
            let ink_rgb = if use_dark_ink { dark_ink } else { light_ink };
            let bg_p10 = srgb_gray_from_luma(local.luma_p10);
            let bg_p90 = srgb_gray_from_luma(local.luma_p90);
            let raw_contrast = contrast_ratio(ink_rgb, local.tint_rgb)
                .min(contrast_ratio(ink_rgb, bg_p10))
                .min(contrast_ratio(ink_rgb, bg_p90));
            let (effective_bg_rgb, scrim) = if raw_contrast < 4.5 || local.clutter_score > 0.35 {
                let scrim_rgb = if use_dark_ink { [250, 252, 255] } else { [10, 14, 24] };
                let scrim_a = ensure_wcag_veil_opacity(
                    ink_rgb,
                    scrim_rgb,
                    local.luma_p10,
                    local.luma_p90,
                    lerp_f32(0.46, 0.64, clutter_t),
                    0.0,
                    4.65,
                    0.78,
                );
                (mix_rgb(local.tint_rgb, scrim_rgb, scrim_a), Some((scrim_rgb, scrim_a)))
            } else {
                (local.tint_rgb, None)
            };
            let veil_tint_rgb = scrim.map_or(local.tint_rgb, |(rgb, _)| rgb);
            SurfaceTheme {
                material,
                is_light: use_dark_ink,
                ink_rgb,
                muted_alpha: 0.78,
                hairline_alpha: 0.20,
                effective_bg_rgb,
                sub_surface_rgb: if use_dark_ink { [15, 23, 42] } else { [255, 255, 255] },
                sub_surface_alpha: if use_dark_ink { 0.08 } else { 0.13 },
                sub_surface_border_rgb: [0, 0, 0],
                sub_surface_border_alpha: 0.0,
                chart_mode: ChartMode::EditorialPoster,
                allow_neon_gradient: true,
                use_dwm_blur_on_dock: false,
                glossy: false,
                veil_opacity: 0.0,
                glass_intensity,
                glass_highlight_opacity: 0.0,
                borderless_scrim: scrim,
                accent: SurfaceAccentPalette {
                    primary: if use_dark_ink { [3, 105, 161] } else { [125, 211, 252] },
                    secondary: if use_dark_ink { [79, 70, 229] } else { [196, 181, 253] },
                    warn: if use_dark_ink { [180, 83, 9] } else { [252, 211, 77] },
                    ok: if use_dark_ink { [4, 120, 87] } else { [110, 231, 183] },
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb,
                veil_mid_dip: 0.0,
                text_backdrop: Some(SurfaceTextBackdrop {
                    rgb: if use_dark_ink { [255, 255, 255] } else { [0, 0, 0] },
                    opacity: if use_dark_ink { 0.90 } else { 0.58 },
                    offset_y: 1.0,
                    spread: 0.6,
                    strong_drop_shadow: true,
                }),
            }
        }
        // liquid_glass（默认）
        _ => {
            let opposite_polarity = local.is_light != is_light;
            let ink_rgb = if is_light { [10, 18, 34] } else { [250, 252, 255] };
            let pure_veil = if is_light { [250, 252, 255] } else { [12, 18, 32] };
            let veil_tint_rgb = mix_rgb(pure_veil, local.tint_rgb, 0.10 * clutter_t);
            let same_pol_veil = lerp_f32(
                if is_light { 0.56 } else { 0.58 },
                if is_light { 0.14 } else { 0.16 },
                g_norm,
            );
            let opp_pol_veil = lerp_f32(
                if is_light { 0.76 } else { 0.78 },
                if is_light { 0.62 } else { 0.64 },
                g_norm,
            );
            let base_veil = if opposite_polarity { opp_pol_veil } else { same_pol_veil };
            // 解除极性限制：高干扰下平滑抬高第 3 层雾面底衬，同时保留 glass_intensity 调节权重。
            let clutter_target = lerp_f32(
                if is_light { 0.72 } else { 0.74 },
                if is_light { 0.56 } else { 0.58 },
                g_norm,
            );
            let raw_veil = lerp_f32(base_veil, base_veil.max(clutter_target), clutter_t);
            let veil_mid_dip = lerp_f32(0.06, 0.015, clutter_t);
            let veil_opacity = ensure_wcag_veil_opacity(
                ink_rgb,
                veil_tint_rgb,
                local.luma_p10,
                local.luma_p90,
                raw_veil,
                veil_mid_dip,
                4.65,
                0.86,
            );
            let glass_highlight_opacity =
                lerp_f32(0.22, 1.0, g_norm) * lerp_f32(1.0, 0.55, clutter_t);
            let effective_bg_rgb = mix_rgb(local.tint_rgb, veil_tint_rgb, veil_opacity);
            let text_backdrop = (clutter_t > 0.01).then(|| SurfaceTextBackdrop {
                rgb: if is_light { [255, 255, 255] } else { [0, 0, 0] },
                opacity: if is_light {
                    lerp_f32(0.18, 0.42, clutter_t)
                } else {
                    lerp_f32(0.16, 0.38, clutter_t)
                },
                offset_y: if is_light { 0.25 } else { 0.60 },
                spread: if is_light { 0.70 } else { 0.65 },
                strong_drop_shadow: false,
            });
            SurfaceTheme {
                material: "liquid_glass",
                is_light,
                ink_rgb,
                muted_alpha: lerp_f32(0.74, 0.84, clutter_t),
                hairline_alpha: 0.14,
                effective_bg_rgb,
                sub_surface_rgb: [255, 255, 255],
                sub_surface_alpha: if is_light {
                    lerp_f32(0.50, 0.28, g_norm)
                } else {
                    lerp_f32(0.11, 0.07, g_norm)
                },
                sub_surface_border_rgb: [255, 255, 255],
                sub_surface_border_alpha: if is_light { 0.22 } else { 0.08 },
                chart_mode: ChartMode::LuminousGlass,
                allow_neon_gradient: true,
                use_dwm_blur_on_dock: true,
                glossy: true,
                veil_opacity,
                glass_intensity,
                glass_highlight_opacity,
                borderless_scrim: None,
                accent: SurfaceAccentPalette {
                    primary: accent_base,
                    secondary: if is_light { [99, 102, 241] } else { [167, 139, 250] },
                    warn: if is_light { [217, 119, 6] } else { [251, 191, 36] },
                    ok: if is_light { [5, 150, 105] } else { [52, 211, 153] },
                },
                local_tint_rgb: local.tint_rgb,
                clutter_score: local.clutter_score,
                veil_tint_rgb,
                veil_mid_dip,
                text_backdrop,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_seven_materials_meet_wcag_aa_on_bright_and_dark_wallpapers() {
        let bright = LocalWallpaperSample::uniform(0.88, [242, 246, 252]);
        let dark = LocalWallpaperSample::uniform(0.04, [14, 18, 32]);
        let vivid_mid = LocalWallpaperSample::uniform(0.35, [168, 128, 146]);
        for mat in MATERIAL_IDS {
            for sample in [bright, dark, vivid_mid] {
                let theme = resolve_surface_theme(mat, ThemePolarity::Auto, sample, 65, None);
                let cr = contrast_ratio(theme.ink_rgb, theme.effective_bg_rgb);
                assert!(
                    cr >= 4.5,
                    "material {mat} failed WCAG AA contrast ({cr:.2}) on sample {sample:?}"
                );
            }
        }
    }

    #[test]
    fn bimodal_high_contrast_wallpaper_meets_wcag_aa_on_both_p10_and_p90() {
        let samples = [
            LocalWallpaperSample {
                luma: 0.45,
                is_light: true,
                tint_rgb: [120, 118, 128],
                luma_p10: 0.05,
                luma_p90: 0.75,
                luma_spread: 0.70,
                edge_complexity: 0.20,
                clutter_score: compute_clutter_score(0.70, 0.20),
            },
            LocalWallpaperSample {
                luma: 0.64,
                is_light: true,
                tint_rgb: [195, 208, 222],
                luma_p10: 0.05,
                luma_p90: 0.85,
                luma_spread: 0.80,
                edge_complexity: 0.18,
                clutter_score: compute_clutter_score(0.80, 0.18),
            },
            LocalWallpaperSample {
                luma: 0.38,
                is_light: false,
                tint_rgb: [98, 92, 108],
                luma_p10: 0.02,
                luma_p90: 0.88,
                luma_spread: 0.86,
                edge_complexity: 0.24,
                clutter_score: compute_clutter_score(0.86, 0.24),
            },
        ];

        for sample in samples {
            assert!(sample.clutter_score > 0.75, "clutter={}", sample.clutter_score);
            let bg_p10 = srgb_gray_from_luma(sample.luma_p10);
            let bg_p90 = srgb_gray_from_luma(sample.luma_p90);
            for mat in MATERIAL_IDS {
                for polarity in [ThemePolarity::Auto, ThemePolarity::Light, ThemePolarity::Dark] {
                    for glass_intensity in [0, 35, 65, 100] {
                        let theme = resolve_surface_theme(
                            mat,
                            polarity,
                            sample,
                            glass_intensity,
                            None,
                        );
                        let (veil_rgb, veil_a) = if mat == "borderless" {
                            theme.borderless_scrim.expect("borderless must add scrim on bimodal")
                        } else {
                            (
                                theme.veil_tint_rgb,
                                (theme.veil_opacity - theme.veil_mid_dip).clamp(0.0, 1.0),
                            )
                        };
                        let comp_p10 = mix_rgb(bg_p10, veil_rgb, veil_a);
                        let comp_p90 = mix_rgb(bg_p90, veil_rgb, veil_a);
                        let cr_p10 = contrast_ratio(theme.ink_rgb, comp_p10);
                        let cr_p90 = contrast_ratio(theme.ink_rgb, comp_p90);
                        assert!(
                            cr_p10 >= 4.5 && cr_p90 >= 4.5,
                            "mat={mat} polarity={polarity:?} g={glass_intensity} \
                             veil_a={veil_a:.3} failed bimodal WCAG AA: \
                             p10={cr_p10:.2}, p90={cr_p90:.2}, sample={sample:?}"
                        );
                    }
                }
            }
        }

        // 双峰偏暗/中间壁纸在 Auto 极性下优先切入深色磨砂，避免深字撞暗叶。
        let maple = samples[0];
        let lg_auto = resolve_surface_theme("liquid_glass", ThemePolarity::Auto, maple, 65, None);
        assert!(!lg_auto.is_light);
        assert!(lg_auto.text_backdrop.is_some());
        let ac_auto = resolve_surface_theme("acrylic", ThemePolarity::Auto, maple, 65, None);
        assert!(ac_auto.text_backdrop.is_some());

        // 保留 glass_intensity 调节权重。
        let lg_low = resolve_surface_theme("liquid_glass", ThemePolarity::Auto, maple, 0, None);
        let lg_high = resolve_surface_theme("liquid_glass", ThemePolarity::Auto, maple, 100, None);
        assert!(lg_low.veil_opacity >= lg_high.veil_opacity);

        // 干净壁纸保持通透且零文字背影额外开销。
        let clean = LocalWallpaperSample::uniform(0.84, [235, 240, 248]);
        let lg_clean = resolve_surface_theme("liquid_glass", ThemePolarity::Auto, clean, 65, None);
        assert!(lg_clean.text_backdrop.is_none());
        assert!(lg_clean.veil_opacity < 0.35, "clean veil={}", lg_clean.veil_opacity);
    }

    #[test]
    fn paper_enforces_monochrome_contract_and_opaque_materials_disable_dock_dwm_blur() {
        let sample = LocalWallpaperSample::fallback(true);
        let paper = resolve_surface_theme("paper", ThemePolarity::Light, sample, 65, None);
        assert_eq!(paper.chart_mode, ChartMode::MonochromeInk);
        assert!(!paper.allow_neon_gradient);
        assert!(!paper.use_dwm_blur_on_dock);

        assert!(!resolve_surface_theme("metal", ThemePolarity::Dark, sample, 65, None).use_dwm_blur_on_dock);
        assert!(!resolve_surface_theme("obsidian", ThemePolarity::Dark, sample, 65, None).use_dwm_blur_on_dock);
        assert!(resolve_surface_theme("liquid_glass", ThemePolarity::Dark, sample, 65, None).use_dwm_blur_on_dock);
        assert!(resolve_surface_theme("acrylic", ThemePolarity::Dark, sample, 65, None).use_dwm_blur_on_dock);
        assert!(resolve_surface_theme("mica", ThemePolarity::Dark, sample, 65, None).use_dwm_blur_on_dock);
    }

    #[test]
    fn live_wallpaper_unknown_backdrop_activates_clutter_protection_and_meets_wcag_aa() {
        for light in [false, true] {
            let sample = LocalWallpaperSample::live_unknown(light);
            assert!(sample.clutter_score > 0.75, "clutter={}", sample.clutter_score);
            let bg_p10 = srgb_gray_from_luma(sample.luma_p10);
            let bg_p90 = srgb_gray_from_luma(sample.luma_p90);
            for mat in ["liquid_glass", "acrylic", "borderless"] {
                for glass_intensity in [0, 35, 65, 100] {
                    let polarity = if light {
                        ThemePolarity::Light
                    } else {
                        ThemePolarity::Dark
                    };
                    let theme =
                        resolve_surface_theme(mat, polarity, sample, glass_intensity, None);
                    assert!(
                        theme.text_backdrop.is_some(),
                        "live unknown must enable text_backdrop for {mat}"
                    );
                    let (veil_rgb, veil_a) = if mat == "borderless" {
                        theme
                            .borderless_scrim
                            .expect("live unknown borderless must add scrim")
                    } else {
                        if mat == "liquid_glass" {
                            assert!(
                                theme.veil_opacity >= 0.55,
                                "liquid_glass live veil too thin: {:.3}",
                                theme.veil_opacity
                            );
                        }
                        (
                            theme.veil_tint_rgb,
                            (theme.veil_opacity - theme.veil_mid_dip).clamp(0.0, 1.0),
                        )
                    };
                    let cr_p10 = contrast_ratio(theme.ink_rgb, mix_rgb(bg_p10, veil_rgb, veil_a));
                    let cr_p90 = contrast_ratio(theme.ink_rgb, mix_rgb(bg_p90, veil_rgb, veil_a));
                    assert!(
                        cr_p10 >= 4.5 && cr_p90 >= 4.5,
                        "live unknown {mat} light={light} g={glass_intensity} failed WCAG AA: \
                         p10={cr_p10:.2}, p90={cr_p90:.2}, veil_a={veil_a:.3}"
                    );
                }
            }
        }
    }
}
