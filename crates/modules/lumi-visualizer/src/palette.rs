use crate::config::ColorPalette;

/// 归一化 RGBA 颜色（0.0 ~ 1.0），可直接转为 D2D1_COLOR_F
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn from_rgb_u8(r: u8, g: u8, b: u8, a: f32) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (other.r - self.r) * t,
            g: self.g + (other.g - self.g) * t,
            b: self.b + (other.b - self.b) * t,
            a: self.a + (other.a - self.a) * t,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThemeMode {
    Dark,
    Light,
}

/// 单套渲染调色板
#[derive(Debug, Clone, Copy)]
pub struct VisualizerColors {
    /// 主色（底部高光与光柱主体）
    pub primary: Rgba,
    /// 次色（中段过渡与第二波峰）
    pub secondary: Rgba,
    /// 强调色（高频尖峰、峰值标与底层内核）
    pub accent: Rgba,
    /// 深邃漫射基底（专用于加深版呼吸光晕带）
    pub deep_backdrop: Rgba,
    /// 柔和外发光颜色
    pub glow: Rgba,
}

impl VisualizerColors {
    pub fn custom([r, g, b]: [u8; 3]) -> Self {
        let primary = Rgba::from_rgb_u8(r, g, b, 0.95);
        let white = Rgba::from_rgb_u8(255, 255, 255, 1.0);
        let black = Rgba::from_rgb_u8(0, 0, 0, 1.0);
        Self {
            primary,
            secondary: primary.lerp(white, 0.24).with_alpha(0.85),
            accent: primary.lerp(white, 0.54).with_alpha(1.0),
            deep_backdrop: primary.lerp(black, 0.38).with_alpha(0.58),
            glow: primary.with_alpha(0.43),
        }
    }

    pub fn resolve(palette: ColorPalette, theme: ThemeMode) -> Self {
        match (palette, theme) {
            // 冰蓝极光
            (ColorPalette::IceAurora, ThemeMode::Dark) => Self {
                primary: Rgba::from_rgb_u8(56, 189, 248, 0.95),
                secondary: Rgba::from_rgb_u8(99, 102, 241, 0.88),
                accent: Rgba::from_rgb_u8(186, 230, 253, 1.0),
                deep_backdrop: Rgba::from_rgb_u8(14, 116, 144, 0.62),
                glow: Rgba::from_rgb_u8(56, 189, 248, 0.45),
            },
            (ColorPalette::IceAurora, ThemeMode::Light) => Self {
                primary: Rgba::from_rgb_u8(2, 132, 199, 0.90),
                secondary: Rgba::from_rgb_u8(79, 70, 229, 0.82),
                accent: Rgba::from_rgb_u8(14, 165, 233, 0.96),
                deep_backdrop: Rgba::from_rgb_u8(3, 105, 161, 0.48),
                glow: Rgba::from_rgb_u8(2, 132, 199, 0.32),
            },
            // 暖橘暮光
            (ColorPalette::WarmTwilight, ThemeMode::Dark) => Self {
                primary: Rgba::from_rgb_u8(251, 146, 60, 0.95),
                secondary: Rgba::from_rgb_u8(244, 63, 94, 0.88),
                accent: Rgba::from_rgb_u8(254, 215, 170, 1.0),
                deep_backdrop: Rgba::from_rgb_u8(154, 52, 18, 0.64),
                glow: Rgba::from_rgb_u8(251, 146, 60, 0.45),
            },
            (ColorPalette::WarmTwilight, ThemeMode::Light) => Self {
                primary: Rgba::from_rgb_u8(234, 88, 12, 0.90),
                secondary: Rgba::from_rgb_u8(225, 29, 72, 0.82),
                accent: Rgba::from_rgb_u8(249, 115, 22, 0.96),
                deep_backdrop: Rgba::from_rgb_u8(194, 65, 12, 0.48),
                glow: Rgba::from_rgb_u8(234, 88, 12, 0.30),
            },
            // 薄荷清风
            (ColorPalette::MintBreeze, ThemeMode::Dark) => Self {
                primary: Rgba::from_rgb_u8(52, 211, 153, 0.95),
                secondary: Rgba::from_rgb_u8(45, 212, 191, 0.88),
                accent: Rgba::from_rgb_u8(167, 243, 208, 1.0),
                deep_backdrop: Rgba::from_rgb_u8(6, 95, 70, 0.62),
                glow: Rgba::from_rgb_u8(52, 211, 153, 0.44),
            },
            (ColorPalette::MintBreeze, ThemeMode::Light) => Self {
                primary: Rgba::from_rgb_u8(5, 150, 105, 0.90),
                secondary: Rgba::from_rgb_u8(13, 148, 136, 0.82),
                accent: Rgba::from_rgb_u8(16, 185, 129, 0.96),
                deep_backdrop: Rgba::from_rgb_u8(4, 120, 87, 0.46),
                glow: Rgba::from_rgb_u8(5, 150, 105, 0.30),
            },
            // 紫罗兰微光
            (ColorPalette::VioletMist, ThemeMode::Dark) => Self {
                primary: Rgba::from_rgb_u8(167, 139, 250, 0.95),
                secondary: Rgba::from_rgb_u8(232, 121, 249, 0.88),
                accent: Rgba::from_rgb_u8(221, 214, 254, 1.0),
                deep_backdrop: Rgba::from_rgb_u8(91, 33, 182, 0.64),
                glow: Rgba::from_rgb_u8(167, 139, 250, 0.45),
            },
            (ColorPalette::VioletMist, ThemeMode::Light) => Self {
                primary: Rgba::from_rgb_u8(124, 58, 237, 0.90),
                secondary: Rgba::from_rgb_u8(192, 38, 211, 0.82),
                accent: Rgba::from_rgb_u8(139, 92, 246, 0.96),
                deep_backdrop: Rgba::from_rgb_u8(109, 40, 217, 0.48),
                glow: Rgba::from_rgb_u8(124, 58, 237, 0.30),
            },
        }
    }
}
