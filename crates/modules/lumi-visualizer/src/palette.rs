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
        // 保留已有配置键，主色、次色和轮廓色逐项对应 v4 的深浅主题。
        let [primary, secondary, accent] = match (palette, theme) {
            (ColorPalette::Original, _) => [[136, 186, 232], [132, 148, 212], [208, 232, 252]],
            (ColorPalette::Prism, ThemeMode::Dark) => {
                [[83, 235, 218], [174, 118, 255], [255, 199, 231]]
            }
            (ColorPalette::Prism, ThemeMode::Light) => {
                [[0, 127, 129], [111, 58, 187], [171, 50, 117]]
            }
            (ColorPalette::IceAurora, ThemeMode::Dark) => {
                [[136, 186, 232], [132, 148, 212], [208, 232, 252]]
            }
            (ColorPalette::IceAurora, ThemeMode::Light) => {
                [[52, 98, 148], [76, 92, 146], [30, 68, 112]]
            }
            (ColorPalette::WarmTwilight, ThemeMode::Dark) => {
                [[232, 194, 142], [202, 148, 108], [252, 232, 196]]
            }
            (ColorPalette::WarmTwilight, ThemeMode::Light) => {
                [[152, 104, 58], [176, 128, 86], [118, 76, 38]]
            }
            (ColorPalette::MintBreeze, ThemeMode::Dark) => {
                [[138, 208, 188], [108, 172, 174], [208, 242, 232]]
            }
            (ColorPalette::MintBreeze, ThemeMode::Light) => {
                [[48, 122, 106], [68, 128, 132], [28, 92, 78]]
            }
            (ColorPalette::VioletMist, ThemeMode::Dark) => {
                [[222, 162, 184], [176, 152, 212], [248, 218, 230]]
            }
            (ColorPalette::VioletMist, ThemeMode::Light) => {
                [[148, 82, 108], [112, 88, 142], [118, 56, 82]]
            }
        };
        let rgb = |[r, g, b]: [u8; 3]| Rgba::from_rgb_u8(r, g, b, 1.);
        Self {
            secondary: rgb(secondary),
            accent: rgb(accent),
            ..Self::custom(primary)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_uses_mist_indigo_in_both_themes() {
        let config = lumi_core::config::Visualizer::default();
        let preset = ColorPalette::preset(&config.palette).unwrap();
        for (mode, [r, g, b]) in [
            (ThemeMode::Dark, [136, 186, 232]),
            (ThemeMode::Light, [136, 186, 232]),
        ] {
            assert_eq!(
                VisualizerColors::resolve(preset, mode).primary,
                Rgba::from_rgb_u8(r, g, b, 0.95)
            );
        }
    }
}
