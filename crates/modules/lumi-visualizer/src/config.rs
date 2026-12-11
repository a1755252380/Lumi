use lumi_core::config::Visualizer;

/// 5 款专为宽幅桌面底边设计的无界频谱样式
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisualizerStyle {
    /// 极简光柱阵：圆角顶部垂直渐变光柱 + 柔和发光 + 平滑下落横条峰值标
    MinimalBars,
    /// 呼吸光晕带（加深版）：全宽深邃漫射幕 + 5 组交错高浓度光团 + 贴底高光内核带
    BreathingHalo,
    /// 极光雾面潮汐：多层平滑贝塞尔波峰 + 垂直雾面渐变
    AuroraTide,
    /// 浮光沙丘粒子：音频驱动的漂浮散景光粒 + 底部沙丘微光脊线
    DuneParticles,
    /// 双生流线丝带：相位错开的双层流光正弦丝带
    TwinRibbons,
}

/// 4 种色彩氛围预设（自动适配系统明暗主题）
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorPalette {
    /// 冰蓝极光
    IceAurora,
    /// 暖橘暮光
    WarmTwilight,
    /// 薄荷清风
    MintBreeze,
    /// 紫罗兰微光
    VioletMist,
}

impl ColorPalette {
    pub(crate) fn preset(name: &str) -> Option<Self> {
        Some(match name {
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
    pub edge_feather_ratio: f32,
    pub bar_count: usize,
    pub opacity: f32,
    pub idle_breathing: bool,
}

impl VisualizerConfig {
    pub fn from_core(config: &Visualizer) -> Option<Self> {
        let style = match config.style.as_str() {
            "minimal_bars" => VisualizerStyle::MinimalBars,
            "breathing_halo" => VisualizerStyle::BreathingHalo,
            "aurora_tide" => VisualizerStyle::AuroraTide,
            "dune_particles" => VisualizerStyle::DuneParticles,
            "twin_ribbons" => VisualizerStyle::TwinRibbons,
            _ => return None,
        };
        let palette = ColorPalette::preset(&config.palette).unwrap_or(ColorPalette::IceAurora);
        Some(Self {
            enabled: config.enabled, style, palette, color_rgb: config.color_rgb, sensitivity: config.sensitivity,
            edge_feather_ratio: config.edge_feather_ratio, bar_count: config.bar_count as usize,
            opacity: config.opacity, idle_breathing: config.idle_breathing,
        })
    }
}
