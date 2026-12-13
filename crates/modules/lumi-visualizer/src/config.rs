use lumi_core::config::Visualizer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualizerStyle {
    AuroraCurtain,
    LiquidTimeline,
    MirrorLake,
    SilkHorizon,
    AcousticContours,
    FrostedPillars,
    AuroraMirror,
    SymphonyWings,
    MirroredStrings,
}

/// 频谱配色预设
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPalette {
    Original,
    Prism,
    /// 晨雾靛蓝
    IceAurora,
    /// 琥珀暖金
    WarmTwilight,
    /// 青瓷翠影
    MintBreeze,
    /// 暮色玫瑰
    VioletMist,
}

impl ColorPalette {
    pub(crate) fn preset(name: &str) -> Option<Self> {
        Some(match name {
            "original" => Self::Original,
            "prism" => Self::Prism,
            "ice_aurora" => Self::IceAurora,
            "warm_twilight" => Self::WarmTwilight,
            "mint_breeze" => Self::MintBreeze,
            "violet_mist" => Self::VioletMist,
            _ => return None,
        })
    }
}

pub(crate) struct VisualizerConfig {
    pub enabled: bool,
    pub style: VisualizerStyle,
    pub palette: ColorPalette,
    pub color_rgb: Option<[u8; 3]>,
    pub sensitivity: f32,
    pub damping_decay: f32,
    pub presence_scale: f32,
    pub edge_feather_ratio: f32,
    pub bar_count: usize,
    pub opacity: f32,
    pub idle_breathing: bool,
}

impl VisualizerConfig {
    pub fn from_core(config: &Visualizer) -> Option<Self> {
        let style = match config.spectrum_style() {
            "aurora_curtain" => VisualizerStyle::AuroraCurtain,
            "liquid_timeline" => VisualizerStyle::LiquidTimeline,
            "mirror_lake" => VisualizerStyle::MirrorLake,
            "silk_horizon" => VisualizerStyle::SilkHorizon,
            "acoustic_contours" => VisualizerStyle::AcousticContours,
            "frosted_pillars" => VisualizerStyle::FrostedPillars,
            "aurora_mirror" => VisualizerStyle::AuroraMirror,
            "symphony_wings" => VisualizerStyle::SymphonyWings,
            "mirrored_strings" => VisualizerStyle::MirroredStrings,
            _ => return None,
        };
        let palette = ColorPalette::preset(&config.palette).unwrap_or(ColorPalette::IceAurora);
        Some(Self {
            enabled: config.enabled,
            style,
            palette,
            color_rgb: config.color_rgb,
            sensitivity: config.sensitivity,
            damping_decay: config.damping_decay,
            presence_scale: config.presence_scale,
            edge_feather_ratio: config.edge_feather_ratio,
            bar_count: config.bar_count as usize,
            opacity: config.opacity,
            idle_breathing: config.idle_breathing,
        })
    }
}
