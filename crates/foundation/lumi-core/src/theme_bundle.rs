use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::{
    config::{
        AppConfig, CustomThemeDockBar, CustomThemeDockStyle, CustomThemeSnapshot,
        DesktopAesthetics, DesktopWidgets, DockEdge, DockMaterial,
    },
    desktop_layout::{COUNT, Card, WidgetSizeClass},
};

/// 自定义主题（老版本默认配置 / 用户自定义风格）的预设 ID。
pub const CUSTOM_THEME_ID: &str = "custom";

/// 主题包中针对桌面组件的样式覆写（不携带私人待办或用户内容）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeWidgetStyle {
    pub material: String,
    pub clock_variant: String,
    pub music_variant: String,
    pub ambient: bool,
    pub adaptive_ink: bool,
}

/// 官方推荐桌面组件构图槽位（仅用于 `apply_layout = true` 时一键摆放，不含个人数据）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RecommendedWidgetSlot {
    pub kind: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_class: Option<WidgetSizeClass>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_variant: Option<String>,
    pub center: [i32; 2],
    pub scale: u32,
}

impl Default for RecommendedWidgetSlot {
    fn default() -> Self {
        Self {
            kind: 0,
            size_class: None,
            style_variant: None,
            center: [5000, 2200],
            scale: 100,
        }
    }
}

/// `.lumitheme` 一键桌面美学方案包（Schema v2，完全兼容旧版 v1）。
///
/// 仅包含视觉与排版相关配置，导入/套用时不会覆盖用户的邮箱账号、API Key、
/// 快捷应用列表、私人待办或私人聊天记忆。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeBundle {
    pub schema_version: u32,
    pub id: String,
    pub name: String,
    pub description: String,
    pub theme_mode: String,
    pub accent_index: usize,
    pub aesthetics: DesktopAesthetics,
    pub widgets: DesktopWidgets,
    pub island_material_skin: String,
    pub island_face_skin: String,
    pub island_style: String,
    pub dock_material: DockMaterial,
    pub dock_corner_radius: f32,
    pub dock_icon_glass_badge: bool,
    pub dock_edge: Option<DockEdge>,
    pub taskbar_enabled: bool,
    pub taskbar_desktop_mode: String,
    pub taskbar_layout: String,
    pub taskbar_corner_radius: u32,
    pub taskbar_accent_tint: bool,
    pub taskbar_accent_color: String,
    pub visualizer_style: String,
    pub visualizer_color_mode: String,
    /// Schema v2：全桌统一物理材质 ID（与 Dock Follow 及桌面组件共享）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unified_material: Option<String>,
    /// Schema v2：桌面组件默认样式与静默/反差参数。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub widget_overrides: Option<ThemeWidgetStyle>,
    /// Schema v2：官方推荐桌面组件构图（仅在用户显式勾选 `apply_layout` 时应用）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub recommended_layout: Vec<RecommendedWidgetSlot>,
}

impl ThemeBundle {
    /// 解析本方案对应的全桌统一材质 ID，兼容未写 `unified_material` 的 v1 方案包。
    pub fn resolved_unified_material(&self) -> &str {
        if let Some(mat) = self.unified_material.as_deref()
            && !mat.trim().is_empty()
        {
            return mat;
        }
        if !self.aesthetics.unified_material.trim().is_empty() {
            return self.aesthetics.unified_material.as_str();
        }
        if !self.widgets.material.trim().is_empty() {
            return self.widgets.material.as_str();
        }
        "liquid_glass"
    }
}

impl Default for ThemeBundle {
    fn default() -> Self {
        Self {
            schema_version: 2,
            id: "custom".into(),
            name: "自定义方案".into(),
            description: "当前桌面美学配置快照".into(),
            theme_mode: "auto".into(),
            accent_index: 0,
            aesthetics: DesktopAesthetics::default(),
            widgets: DesktopWidgets::default(),
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 22.0,
            dock_icon_glass_badge: false,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 12,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#38BDF8".into(),
            visualizer_style: "bars".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("liquid_glass".into()),
            widget_overrides: None,
            recommended_layout: Vec::new(),
        }
    }
}

fn legacy_clock_style_for_variant(variant: &str) -> &'static str {
    match variant {
        "editorial_serif" => "serif",
        "mechanical_flip" => "flip_card",
        "swiss_analog" => "modern",
        _ => "minimal_typo",
    }
}

/// 官方内置 8 套旗舰一键桌面美学方案（保留重制 5 套旧预设 + 新增 3 套材质代表作）。
pub fn builtin_presets() -> Vec<ThemeBundle> {
    vec![
        ThemeBundle {
            schema_version: 2,
            id: "liquid_glass_light".into(),
            name: "液态极简白".into(),
            description: "浅色液态玻璃 + 巨幕极简时钟 + 磨砂音乐 + 同步玻璃 Dock + 轻透任务栏"
                .into(),
            theme_mode: "light".into(),
            accent_index: 1,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: true,
                glass_refraction: true,
                glass_blur_strength: 68,
                ambient_color_sync: true,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "off".into(),
                active_theme_preset: "liquid_glass_light".into(),
                unified_material: "liquid_glass".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "minimal_typo".into(),
                clock_x_pct: 50,
                clock_y_pct: 20,
                clock_scale: 108,
                clock_show_seconds: false,
                clock_show_date: true,
                lyric_card_enabled: true,
                system_ring_enabled: false,
                countdown_enabled: false,
                material: "liquid_glass".into(),
                adaptive_ink: true,
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "dots".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 24.0,
            dock_icon_glass_badge: true,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 14,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#38BDF8".into(),
            visualizer_style: "neon_glow".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("liquid_glass".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "liquid_glass".into(),
                clock_variant: "minimal_poster".into(),
                music_variant: "frosted_album".into(),
                ambient: false,
                adaptive_ink: true,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("minimal_poster".into()),
                    center: [5000, 2000],
                    scale: 108,
                },
                RecommendedWidgetSlot {
                    kind: 1,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("frosted_album".into()),
                    center: [1800, 7800],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 5,
                    size_class: Some(WidgetSizeClass::Small),
                    style_variant: Some("solar_arc".into()),
                    center: [8400, 2000],
                    scale: 100,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "obsidian_midnight".into(),
            name: "黑曜暗夜".into(),
            description: "暗夜黑曜釉面 + 机械翻页时钟 + 硬件微趋势 + 同步黑曜 Dock + 萤火虫微氛围"
                .into(),
            theme_mode: "dark".into(),
            accent_index: 0,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: false,
                glass_refraction: true,
                glass_blur_strength: 72,
                ambient_color_sync: true,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "fireflies".into(),
                active_theme_preset: "obsidian_midnight".into(),
                unified_material: "obsidian".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "flip_card".into(),
                clock_x_pct: 50,
                clock_y_pct: 22,
                clock_scale: 100,
                clock_show_seconds: true,
                clock_show_date: true,
                lyric_card_enabled: true,
                system_ring_enabled: true,
                countdown_enabled: false,
                material: "obsidian".into(),
                ..DesktopWidgets::default()
            },
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 22.0,
            dock_icon_glass_badge: false,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "acrylic".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 12,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#8B5CF6".into(),
            visualizer_style: "wave".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("obsidian".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "obsidian".into(),
                clock_variant: "mechanical_flip".into(),
                music_variant: "vinyl".into(),
                ambient: false,
                adaptive_ink: false,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("mechanical_flip".into()),
                    center: [5000, 2200],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 1,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("vinyl".into()),
                    center: [1800, 7800],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 2,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("sparkline".into()),
                    center: [8200, 7800],
                    scale: 100,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "cyber_neon".into(),
            name: "赛博霓虹".into(),
            description: "棱镜玻璃 Dock + 流光灵动岛 + 像素表情 + 细雨微氛围 + 霓虹着色任务栏"
                .into(),
            theme_mode: "dark".into(),
            accent_index: 0,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: true,
                glass_refraction: true,
                glass_blur_strength: 58,
                ambient_color_sync: false,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "rain".into(),
                active_theme_preset: "cyber_neon".into(),
                unified_material: "liquid_glass".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "glass_pill".into(),
                clock_x_pct: 50,
                clock_y_pct: 18,
                clock_scale: 105,
                clock_show_seconds: true,
                clock_show_date: true,
                lyric_card_enabled: true,
                system_ring_enabled: true,
                countdown_enabled: true,
                material: "liquid_glass".into(),
                ..DesktopWidgets::default()
            },
            island_material_skin: "aurora_bar".into(),
            island_face_skin: "pixel".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::PrismGlass,
            dock_corner_radius: 18.0,
            dock_icon_glass_badge: true,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 16,
            taskbar_accent_tint: true,
            taskbar_accent_color: "#22D3EE".into(),
            visualizer_style: "mirror_bars".into(),
            visualizer_color_mode: "prism".into(),
            unified_material: Some("liquid_glass".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "liquid_glass".into(),
                clock_variant: "minimal_poster".into(),
                music_variant: "lyric_focus".into(),
                ambient: false,
                adaptive_ink: false,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Banner),
                    style_variant: Some("minimal_poster".into()),
                    center: [5000, 1800],
                    scale: 105,
                },
                RecommendedWidgetSlot {
                    kind: 1,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("lyric_focus".into()),
                    center: [1800, 7800],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 2,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("sparkline".into()),
                    center: [8200, 7800],
                    scale: 100,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "forest_cream".into(),
            name: "奶油森系".into(),
            description: "昼夜自动切换 + 哑光云母 + 柔和樱花粒子 + 天气与倒数日 + 柔雾任务栏"
                .into(),
            theme_mode: "auto".into(),
            accent_index: 2,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: true,
                glass_refraction: true,
                glass_blur_strength: 64,
                ambient_color_sync: true,
                auto_day_night_theme: true,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "sakura".into(),
                active_theme_preset: "forest_cream".into(),
                unified_material: "mica".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "minimal_typo".into(),
                clock_x_pct: 50,
                clock_y_pct: 24,
                clock_scale: 100,
                clock_show_seconds: false,
                clock_show_date: true,
                lyric_card_enabled: false,
                system_ring_enabled: false,
                countdown_enabled: true,
                countdown_title: "温柔以待每一天".into(),
                material: "mica".into(),
                adaptive_ink: true,
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "minimal_line".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 24.0,
            dock_icon_glass_badge: true,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "blur".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 12,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#34D399".into(),
            visualizer_style: "bars".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("mica".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "mica".into(),
                clock_variant: "minimal_poster".into(),
                music_variant: "frosted_album".into(),
                ambient: false,
                adaptive_ink: true,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("minimal_poster".into()),
                    center: [5000, 2200],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 5,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("solar_arc".into()),
                    center: [1800, 2200],
                    scale: 96,
                },
                RecommendedWidgetSlot {
                    kind: 3,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("milestone".into()),
                    center: [8200, 2400],
                    scale: 96,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "macos_studio".into(),
            name: "macOS Studio".into(),
            description: "底部悬浮液态玻璃 Dock + 顶部刘海岛 + 紧凑时钟与音乐 + 全透明任务栏"
                .into(),
            theme_mode: "auto".into(),
            accent_index: 1,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: true,
                glass_refraction: true,
                glass_blur_strength: 70,
                ambient_color_sync: true,
                auto_day_night_theme: false,
                hide_desktop_icons: true,
                osd_takeover_volume_brightness: true,
                ambient_particles: "off".into(),
                active_theme_preset: "macos_studio".into(),
                unified_material: "liquid_glass".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "glass_pill".into(),
                clock_x_pct: 16,
                clock_y_pct: 18,
                clock_scale: 94,
                clock_show_seconds: false,
                clock_show_date: true,
                lyric_card_enabled: true,
                system_ring_enabled: false,
                countdown_enabled: false,
                material: "liquid_glass".into(),
                adaptive_ink: true,
                ..DesktopWidgets::default()
            },
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 22.0,
            dock_icon_glass_badge: false,
            dock_edge: Some(DockEdge::Bottom),
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 10,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#3B82F6".into(),
            visualizer_style: "neon_glow".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("liquid_glass".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "liquid_glass".into(),
                clock_variant: "minimal_poster".into(),
                music_variant: "frosted_album".into(),
                ambient: false,
                adaptive_ink: true,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Banner),
                    style_variant: Some("minimal_poster".into()),
                    center: [1700, 1800],
                    scale: 96,
                },
                RecommendedWidgetSlot {
                    kind: 1,
                    size_class: Some(WidgetSizeClass::Banner),
                    style_variant: Some("frosted_album".into()),
                    center: [1700, 3600],
                    scale: 96,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "warm_paper".into(),
            name: "暖纸书房".into(),
            description: "浅暖墨水纸张 + 杂志衬线时钟 + 今日撕页日历 + 极简待办 + 暖纸 Dock"
                .into(),
            theme_mode: "light".into(),
            accent_index: 3,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: false,
                glass_refraction: false,
                glass_blur_strength: 40,
                ambient_color_sync: false,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "off".into(),
                active_theme_preset: "warm_paper".into(),
                unified_material: "paper".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "serif".into(),
                clock_x_pct: 20,
                clock_y_pct: 22,
                clock_scale: 100,
                clock_show_seconds: false,
                clock_show_date: true,
                calendar_enabled: true,
                todo_enabled: true,
                material: "paper".into(),
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "minimal_line".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 18.0,
            dock_icon_glass_badge: false,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "blur".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 10,
            taskbar_accent_tint: true,
            taskbar_accent_color: "#D97706".into(),
            visualizer_style: "bars".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("paper".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "paper".into(),
                clock_variant: "editorial_serif".into(),
                music_variant: "frosted_album".into(),
                ambient: false,
                adaptive_ink: false,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("editorial_serif".into()),
                    center: [2200, 2200],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 4,
                    size_class: Some(WidgetSizeClass::Small),
                    style_variant: Some("tear_page".into()),
                    center: [8400, 2200],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 7,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("clean_list".into()),
                    center: [8200, 6200],
                    scale: 100,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "anodized_studio".into(),
            name: "精密工坊".into(),
            description: "阳极氧化金属 + 瑞士轨道表盘 + CNC 硬件仪表 + 外设电量 + 金属拉丝 Dock"
                .into(),
            theme_mode: "dark".into(),
            accent_index: 1,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: false,
                glass_refraction: false,
                glass_blur_strength: 48,
                ambient_color_sync: false,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "off".into(),
                active_theme_preset: "anodized_studio".into(),
                unified_material: "metal".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "modern".into(),
                clock_x_pct: 18,
                clock_y_pct: 22,
                clock_scale: 100,
                clock_show_seconds: true,
                clock_show_date: true,
                system_ring_enabled: true,
                battery_enabled: true,
                material: "metal".into(),
                ..DesktopWidgets::default()
            },
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 18.0,
            dock_icon_glass_badge: false,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "acrylic".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 10,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#38BDF8".into(),
            visualizer_style: "bars".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("metal".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "metal".into(),
                clock_variant: "swiss_analog".into(),
                music_variant: "vinyl".into(),
                ambient: false,
                adaptive_ink: false,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Small),
                    style_variant: Some("swiss_analog".into()),
                    center: [1600, 2200],
                    scale: 104,
                },
                RecommendedWidgetSlot {
                    kind: 2,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("sparkline".into()),
                    center: [8200, 2200],
                    scale: 100,
                },
                RecommendedWidgetSlot {
                    kind: 6,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("device_rack".into()),
                    center: [8200, 5600],
                    scale: 100,
                },
            ],
        },
        ThemeBundle {
            schema_version: 2,
            id: "editorial_borderless".into(),
            name: "极境无界".into(),
            description: "自适应壁纸反差 + 无界大字报时钟与歌词 + 极净悬浮 Dock + 全透明任务栏"
                .into(),
            theme_mode: "auto".into(),
            accent_index: 0,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: false,
                glass_refraction: false,
                glass_blur_strength: 0,
                ambient_color_sync: true,
                auto_day_night_theme: false,
                hide_desktop_icons: true,
                osd_takeover_volume_brightness: true,
                ambient_particles: "off".into(),
                active_theme_preset: "editorial_borderless".into(),
                unified_material: "borderless".into(),
                custom_theme: None,
            },
            widgets: DesktopWidgets {
                enabled: true,
                clock_enabled: true,
                clock_style: "minimal_typo".into(),
                clock_x_pct: 50,
                clock_y_pct: 24,
                clock_scale: 112,
                clock_show_seconds: false,
                clock_show_date: true,
                lyric_card_enabled: true,
                material: "borderless".into(),
                adaptive_ink: true,
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "minimal_line".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::Follow,
            dock_corner_radius: 24.0,
            dock_icon_glass_badge: false,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "native".into(),
            taskbar_corner_radius: 12,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#8B5CF6".into(),
            visualizer_style: "wave".into(),
            visualizer_color_mode: "auto".into(),
            unified_material: Some("borderless".into()),
            widget_overrides: Some(ThemeWidgetStyle {
                material: "borderless".into(),
                clock_variant: "minimal_poster".into(),
                music_variant: "lyric_focus".into(),
                ambient: false,
                adaptive_ink: true,
            }),
            recommended_layout: vec![
                RecommendedWidgetSlot {
                    kind: 0,
                    size_class: Some(WidgetSizeClass::Wide),
                    style_variant: Some("minimal_poster".into()),
                    center: [5000, 2400],
                    scale: 112,
                },
                RecommendedWidgetSlot {
                    kind: 1,
                    size_class: Some(WidgetSizeClass::Medium),
                    style_variant: Some("lyric_focus".into()),
                    center: [5000, 7400],
                    scale: 100,
                },
            ],
        },
    ]
}

/// 主题中心分范围应用选项。
///
/// 默认同步六项纯视觉外观（设置配色 / 灵动岛 / Dock / 桌面组件材质与样式 / 微氛围粒子 / 任务栏外观），
/// 而「套用官方推荐桌面组件布局」与「同步隐藏桌面图标」默认关闭，仅在用户显式勾选时生效。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeApplyScope {
    pub app: bool,
    pub island: bool,
    pub dock: bool,
    pub widget: bool,
    pub atmosphere: bool,
    pub taskbar_appearance: bool,
    pub apply_layout: bool,
    pub apply_hide_desktop_icons: bool,
}

impl ThemeApplyScope {
    pub const fn any(self) -> bool {
        self.app
            || self.island
            || self.dock
            || self.widget
            || self.atmosphere
            || self.taskbar_appearance
            || self.apply_layout
            || self.apply_hide_desktop_icons
    }
}

impl Default for ThemeApplyScope {
    fn default() -> Self {
        Self {
            app: true,
            island: true,
            dock: true,
            widget: true,
            atmosphere: true,
            taskbar_appearance: true,
            apply_layout: false,
            apply_hide_desktop_icons: false,
        }
    }
}

/// 单步撤销主题应用所需的完整视觉与布局快照（绝不包含私人待办正文）。
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeUndoSnapshot {
    pub settings_theme: String,
    pub settings_accent: String,
    pub island_theme_mode: String,
    pub island_material_skin: String,
    pub island_face_skin: String,
    pub active_theme_preset: String,
    pub unified_material: String,
    pub glass_refraction: bool,
    pub glass_blur_strength: u32,
    pub real_backdrop_blur: bool,
    pub ambient_particles: String,
    pub hide_desktop_icons: bool,
    pub taskbar_desktop_mode: String,
    pub taskbar_radius: u32,
    pub taskbar_custom_tint: bool,
    pub taskbar_tint_hex: String,
    pub taskbar_wallpaper_tint: bool,
    pub widgets_enabled: bool,
    pub widgets_switches: [bool; COUNT],
    pub widgets_material: String,
    pub widgets_ambient: bool,
    pub widgets_adaptive_ink: bool,
    pub clock_style: String,
    pub clock_scale: u32,
    pub clock_show_seconds: bool,
    pub clock_show_date: bool,
    pub widget_cards: [Card; COUNT],
    pub instance_materials: Vec<String>,
    pub dock_containers: Vec<DockBarUndoSnapshot>,
}

type DockContainerUndoSnapshot = (DockMaterial, f32, bool, bool, f32, f32, f32);
type DockBarUndoSnapshot = (String, Vec<DockContainerUndoSnapshot>);

/// 捕获当前视觉与布局状态快照，用于「撤销上次应用」。
pub fn capture_theme_snapshot(config: &AppConfig) -> ThemeUndoSnapshot {
    ThemeUndoSnapshot {
        settings_theme: config.general.settings_theme.clone(),
        settings_accent: config.general.settings_accent.clone(),
        island_theme_mode: config.island.theme_mode.clone(),
        island_material_skin: config.island.material_skin.clone(),
        island_face_skin: config.island.face_skin.clone(),
        active_theme_preset: config.aesthetics.active_theme_preset.clone(),
        unified_material: config.aesthetics.unified_material.clone(),
        glass_refraction: config.aesthetics.glass_refraction,
        glass_blur_strength: config.aesthetics.glass_blur_strength,
        real_backdrop_blur: config.aesthetics.real_backdrop_blur,
        ambient_particles: config.aesthetics.ambient_particles.clone(),
        hide_desktop_icons: config.aesthetics.hide_desktop_icons,
        taskbar_desktop_mode: config.taskbar.desktop_mode.clone(),
        taskbar_radius: config.taskbar.radius,
        taskbar_custom_tint: config.taskbar.custom_tint,
        taskbar_tint_hex: config.taskbar.tint_hex.clone(),
        taskbar_wallpaper_tint: config.taskbar.wallpaper_tint,
        widgets_enabled: config.widgets.enabled,
        widgets_switches: config.widgets.switches(),
        widgets_material: config.widgets.material.clone(),
        widgets_ambient: config.widgets.ambient,
        widgets_adaptive_ink: config.widgets.adaptive_ink,
        clock_style: config.widgets.clock_style.clone(),
        clock_scale: config.widgets.clock_scale,
        clock_show_seconds: config.widgets.clock_show_seconds,
        clock_show_date: config.widgets.clock_show_date,
        widget_cards: config.widgets.cards.clone(),
        instance_materials: config
            .widgets
            .instances
            .iter()
            .map(|inst| inst.card.material.clone())
            .collect(),
        dock_containers: config
            .dock
            .bars
            .iter()
            .map(|bar| {
                let styles = bar
                    .containers
                    .iter()
                    .map(|c| {
                        (
                            c.material,
                            c.corner_radius,
                            c.icon_glass_badge,
                            c.real_backdrop_blur,
                            c.opacity,
                            c.glass,
                            c.border,
                        )
                    })
                    .collect();
                (bar.id.clone(), styles)
            })
            .collect(),
    }
}

/// 还原单步主题应用前的视觉与布局状态（保留用户在期间修改的私人待办正文）。
pub fn restore_theme_snapshot(config: &mut AppConfig, snapshot: &ThemeUndoSnapshot) {
    config.general.settings_theme = snapshot.settings_theme.clone();
    config.general.settings_accent = snapshot.settings_accent.clone();
    config.island.theme_mode = snapshot.island_theme_mode.clone();
    config.island.material_skin = snapshot.island_material_skin.clone();
    config.island.face_skin = snapshot.island_face_skin.clone();
    config.aesthetics.active_theme_preset = snapshot.active_theme_preset.clone();
    config.aesthetics.unified_material = snapshot.unified_material.clone();
    config.aesthetics.glass_refraction = snapshot.glass_refraction;
    config.aesthetics.glass_blur_strength = snapshot.glass_blur_strength;
    config.aesthetics.real_backdrop_blur = snapshot.real_backdrop_blur;
    config.aesthetics.ambient_particles = snapshot.ambient_particles.clone();
    config.aesthetics.hide_desktop_icons = snapshot.hide_desktop_icons;

    config.taskbar.desktop_mode = snapshot.taskbar_desktop_mode.clone();
    config.taskbar.radius = snapshot.taskbar_radius;
    config.taskbar.custom_tint = snapshot.taskbar_custom_tint;
    config.taskbar.tint_hex = snapshot.taskbar_tint_hex.clone();
    config.taskbar.wallpaper_tint = snapshot.taskbar_wallpaper_tint;

    config.widgets.enabled = snapshot.widgets_enabled;
    for (idx, &on) in snapshot.widgets_switches.iter().enumerate() {
        config.widgets.toggle(idx, on);
    }
    config.widgets.material = snapshot.widgets_material.clone();
    config.widgets.ambient = snapshot.widgets_ambient;
    config.widgets.adaptive_ink = snapshot.widgets_adaptive_ink;
    config.widgets.clock_style = snapshot.clock_style.clone();
    config.widgets.clock_scale = snapshot.clock_scale;
    config.widgets.clock_show_seconds = snapshot.clock_show_seconds;
    config.widgets.clock_show_date = snapshot.clock_show_date;
    config.widgets.cards = snapshot.widget_cards.clone();
    for (inst, mat) in config
        .widgets
        .instances
        .iter_mut()
        .zip(snapshot.instance_materials.iter())
    {
        inst.card.material = mat.clone();
    }

    for (bar_id, styles) in &snapshot.dock_containers {
        if let Some(bar) = config.dock.bars.iter_mut().find(|b| &b.id == bar_id) {
            for (
                container,
                &(material, corner_radius, icon_glass_badge, real_backdrop_blur, opacity, glass, border),
            ) in bar.containers.iter_mut().zip(styles.iter())
            {
                container.material = material;
                container.corner_radius = corner_radius;
                container.icon_glass_badge = icon_glass_badge;
                container.real_backdrop_blur = real_backdrop_blur;
                container.opacity = opacity;
                container.glass = glass;
                container.border = border;
            }
        }
    }
}

fn settings_theme_from_bundle(theme_mode: &str) -> String {
    match theme_mode {
        "light" | "dark" => theme_mode.into(),
        _ => "system".into(),
    }
}

fn island_theme_from_bundle(theme_mode: &str) -> String {
    match theme_mode {
        "light" | "dark" => theme_mode.into(),
        _ => "auto".into(),
    }
}

fn settings_accent_from_index(accent_index: usize) -> String {
    match accent_index {
        1 => "blue".into(),
        2 => "green".into(),
        3 => "amber".into(),
        _ => "violet".into(),
    }
}

fn visualizer_style_from_bundle(style: &str) -> String {
    match style {
        "classic" => "bars".into(),
        "glow" => "neon_glow".into(),
        "mirror" => "mirror_bars".into(),
        other => other.into(),
    }
}

fn visualizer_palette_from_bundle(mode: &str) -> String {
    match mode {
        "album" => "auto".into(),
        "rainbow" => "prism".into(),
        other => other.into(),
    }
}

/// 捕获当前配置作为用户自定义主题快照。
pub fn capture_custom_theme(config: &AppConfig) -> CustomThemeSnapshot {
    CustomThemeSnapshot {
        settings_theme: config.general.settings_theme.clone(),
        settings_accent: config.general.settings_accent.clone(),
        island_theme_mode: config.island.theme_mode.clone(),
        island_material_skin: config.island.material_skin.clone(),
        island_face_skin: config.island.face_skin.clone(),
        glass_refraction: config.aesthetics.glass_refraction,
        glass_blur_strength: config.aesthetics.glass_blur_strength,
        real_backdrop_blur: config.aesthetics.real_backdrop_blur,
        unified_material: config.aesthetics.unified_material.clone(),
        ambient_particles: config.aesthetics.ambient_particles.clone(),
        widgets_material: config.widgets.material.clone(),
        widgets_ambient: config.widgets.ambient,
        widgets_adaptive_ink: config.widgets.adaptive_ink,
        taskbar_desktop_mode: config.taskbar.desktop_mode.clone(),
        taskbar_corner_radius: config.taskbar.radius,
        taskbar_accent_tint: config.taskbar.custom_tint,
        taskbar_accent_color: config.taskbar.tint_hex.clone(),
        dock_bars: config
            .dock
            .bars
            .iter()
            .map(|bar| CustomThemeDockBar {
                bar_id: bar.id.clone(),
                containers: bar
                    .containers
                    .iter()
                    .map(|c| CustomThemeDockStyle {
                        material: c.material,
                        corner_radius: c.corner_radius.round().clamp(0.0, 64.0) as u32,
                        icon_glass_badge: c.icon_glass_badge,
                        real_backdrop_blur: c.real_backdrop_blur,
                    })
                    .collect(),
            })
            .collect(),
    }
}

/// 将当前桌面视觉配置保存为「自定义主题」，并切换激活预设为 `custom`。
pub fn save_custom_theme(config: &mut AppConfig) {
    config.aesthetics.custom_theme = Some(capture_custom_theme(config));
    config.aesthetics.active_theme_preset = CUSTOM_THEME_ID.into();
}

/// 返回「自定义主题」的元信息包。
pub fn custom_theme_bundle() -> ThemeBundle {
    ThemeBundle {
        id: CUSTOM_THEME_ID.into(),
        name: "自定义主题".into(),
        description: "老版本默认配置与用户自定义的专属主题风格".into(),
        ..ThemeBundle::default()
    }
}

fn apply_custom_theme_scoped(config: &mut AppConfig, scope: ThemeApplyScope) -> ThemeBundle {
    let custom = config.aesthetics.custom_theme.clone().unwrap_or_default();
    let fallback_dock = CustomThemeDockStyle::default();
    if scope.app {
        config.general.settings_theme = settings_theme_from_bundle(&custom.settings_theme);
        config.general.settings_accent = match custom.settings_accent.as_str() {
            "violet" | "blue" | "green" | "amber" => custom.settings_accent.clone(),
            "sky" => "blue".into(),
            "mint" => "green".into(),
            _ => "violet".into(),
        };
    }
    if scope.island {
        config.island.theme_mode = island_theme_from_bundle(&custom.island_theme_mode);
        config.island.material_skin = custom.island_material_skin.clone();
        config.island.face_skin = custom.island_face_skin.clone();
    }
    if scope.dock {
        config.aesthetics.real_backdrop_blur = custom.real_backdrop_blur;
        config.aesthetics.unified_material = custom.unified_material.clone();
        for bar in &mut config.dock.bars {
            let saved_bar = custom.dock_bars.iter().find(|b| b.bar_id == bar.id);
            for (index, container) in bar.containers.iter_mut().enumerate() {
                let style = saved_bar
                    .and_then(|b| b.containers.get(index))
                    .unwrap_or(&fallback_dock);
                container.material = style.material;
                container.corner_radius = style.corner_radius as f32;
                container.icon_glass_badge = style.icon_glass_badge;
                container.real_backdrop_blur = style.real_backdrop_blur;
            }
        }
    }
    if scope.widget {
        config.aesthetics.unified_material = custom.unified_material.clone();
        config.aesthetics.glass_refraction = custom.glass_refraction;
        config.aesthetics.glass_blur_strength = custom.glass_blur_strength;
        config.widgets.material = custom.widgets_material.clone();
        config.widgets.ambient = custom.widgets_ambient;
        config.widgets.adaptive_ink = custom.widgets_adaptive_ink;
    }
    if scope.atmosphere {
        config.aesthetics.ambient_particles = custom.ambient_particles.clone();
    }
    if scope.taskbar_appearance {
        config.taskbar.desktop_mode = custom.taskbar_desktop_mode.clone();
        config.taskbar.radius = custom.taskbar_corner_radius;
        config.taskbar.custom_tint = custom.taskbar_accent_tint;
        config.taskbar.tint_hex = custom.taskbar_accent_color.clone();
    }
    if scope.any() {
        config.aesthetics.active_theme_preset = CUSTOM_THEME_ID.into();
    }
    custom_theme_bundle()
}

fn default_dock_surface(material: DockMaterial) -> (f32, f32) {
    match material {
        DockMaterial::Transparent | DockMaterial::Borderless | DockMaterial::AmbientAura => {
            (0.0, 0.0)
        }
        DockMaterial::Follow
        | DockMaterial::AppleGlass
        | DockMaterial::ModularPills
        | DockMaterial::FrostedIsland
        | DockMaterial::PrismGlass
        | DockMaterial::LiquidGlass
        | DockMaterial::Acrylic
        | DockMaterial::Metal
        | DockMaterial::Paper
        | DockMaterial::Mica
        | DockMaterial::Obsidian
        | DockMaterial::MultiGrid => (0.7, 1.0),
    }
}

/// 检查当前激活的官方内置主题是否已被用户二次修改（即进入「<主题名> · 自定义」模式）。
/// 仅当激活的为官方内置主题（非 `custom`）且视觉参数偏离官方默认模板时返回 `true`。
pub fn is_active_preset_modified(config: &AppConfig) -> bool {
    let id = config.aesthetics.active_theme_preset.as_str();
    if id.is_empty() || id == CUSTOM_THEME_ID {
        return false;
    }
    let Some(bundle) = builtin_presets().into_iter().find(|p| p.id == id) else {
        return false;
    };
    let expected_unified = bundle.resolved_unified_material();
    if config.general.settings_theme != settings_theme_from_bundle(&bundle.theme_mode)
        || config.island.theme_mode != island_theme_from_bundle(&bundle.theme_mode)
        || config.island.material_skin != bundle.island_material_skin
        || config.island.face_skin != bundle.island_face_skin
        || config.aesthetics.real_backdrop_blur != bundle.aesthetics.real_backdrop_blur
        || config.aesthetics.unified_material != expected_unified
        || config.aesthetics.ambient_particles != bundle.aesthetics.ambient_particles
    {
        return true;
    }
    if config.taskbar.desktop_mode != bundle.taskbar_desktop_mode
        || config.taskbar.radius != bundle.taskbar_corner_radius
        || config.taskbar.custom_tint != bundle.taskbar_accent_tint
        || (bundle.taskbar_accent_tint
            && !config
                .taskbar
                .tint_hex
                .eq_ignore_ascii_case(&bundle.taskbar_accent_color))
    {
        return true;
    }
    if config.widgets.material != expected_unified
        || (!config.widgets.theme_mode.is_empty()
            && !config.widgets.theme_mode.eq_ignore_ascii_case("follow"))
    {
        return true;
    }
    if let Some(ref overrides) = bundle.widget_overrides
        && (config.widgets.ambient != overrides.ambient
            || config.widgets.adaptive_ink != overrides.adaptive_ink)
    {
        return true;
    }
    if config
        .widgets
        .cards
        .iter()
        .any(|card| {
            card.material != "follow"
                || card.glass_intensity.is_some()
                || card
                    .theme_mode
                    .as_deref()
                    .is_some_and(|m| !m.is_empty() && !m.eq_ignore_ascii_case("follow"))
        })
        || config.widgets.instances.iter().any(|inst| {
            inst.card.material != "follow"
                || inst.card.glass_intensity.is_some()
                || inst
                    .card
                    .theme_mode
                    .as_deref()
                    .is_some_and(|m| !m.is_empty() && !m.eq_ignore_ascii_case("follow"))
        })
    {
        return true;
    }
    let (default_glass, default_border) = default_dock_surface(bundle.dock_material);
    for bar in &config.dock.bars {
        for container in &bar.containers {
            if container.material != bundle.dock_material
                || (container.corner_radius - bundle.dock_corner_radius).abs() > 0.5
                || container.icon_glass_badge != bundle.dock_icon_glass_badge
                || container.real_backdrop_blur != bundle.aesthetics.real_backdrop_blur
                || container.opacity.abs() > 0.005
                || (container.glass - default_glass).abs() > 0.01
                || (container.border - default_border).abs() > 0.01
            {
                return true;
            }
        }
    }
    false
}

/// 按 ID 与勾选范围套用内置桌面方案。
///
/// - 勾选 `widget` 时同步全桌统一材质与默认样式，并将全部卡片单项材质重置为 `"follow"`；
/// - 勾选 `taskbar_appearance` 时仅调整透明/模糊/圆角/着色外观，绝不篡改系统布局或破坏原生交互；
/// - 仅在用户显式勾选 `apply_layout` 时启用并摆放官方推荐构图，始终保留私人待办与倒数日内容。
pub fn apply_preset_scoped(
    config: &mut AppConfig,
    preset_id: &str,
    scope: ThemeApplyScope,
) -> Option<ThemeBundle> {
    if preset_id == CUSTOM_THEME_ID {
        return Some(apply_custom_theme_scoped(config, scope));
    }
    let bundle = builtin_presets().into_iter().find(|p| p.id == preset_id)?;
    apply_bundle_scoped(config, &bundle, scope);
    Some(bundle)
}

/// 从文件预览和官方预设共用范围计算，避免导入时越过用户关闭的模块。
pub fn apply_bundle_scoped(config: &mut AppConfig, bundle: &ThemeBundle, scope: ThemeApplyScope) {
    if config.aesthetics.active_theme_preset.is_empty()
        || config.aesthetics.active_theme_preset == CUSTOM_THEME_ID
    {
        config.aesthetics.custom_theme = Some(capture_custom_theme(config));
    }
    let unified = bundle.resolved_unified_material().to_owned();

    if scope.app {
        config.general.settings_theme = settings_theme_from_bundle(&bundle.theme_mode);
        config.general.settings_accent = settings_accent_from_index(bundle.accent_index);
    }
    if scope.island {
        config.island.theme_mode = island_theme_from_bundle(&bundle.theme_mode);
        config.island.material_skin = bundle.island_material_skin.clone();
        config.island.face_skin = bundle.island_face_skin.clone();
    }
    if scope.dock {
        config.aesthetics.unified_material = unified.clone();
        config.aesthetics.real_backdrop_blur = bundle.aesthetics.real_backdrop_blur;
        let (default_glass, default_border) = default_dock_surface(bundle.dock_material);
        for bar in &mut config.dock.bars {
            for container in &mut bar.containers {
                container.material = bundle.dock_material;
                container.corner_radius = bundle.dock_corner_radius;
                container.icon_glass_badge = bundle.dock_icon_glass_badge;
                container.real_backdrop_blur = bundle.aesthetics.real_backdrop_blur;
                container.opacity = 0.0;
                container.glass = default_glass;
                container.border = default_border;
                if bundle.dock_material != DockMaterial::MultiGrid {
                    container.rows = 1;
                }
            }
        }
    }
    if scope.widget {
        config.aesthetics.unified_material = unified.clone();
        config.aesthetics.glass_refraction = bundle.aesthetics.glass_refraction;
        config.aesthetics.glass_blur_strength = bundle.aesthetics.glass_blur_strength;
        config.widgets.material = unified;
        if let Some(ref overrides) = bundle.widget_overrides {
            config.widgets.ambient = overrides.ambient;
            config.widgets.adaptive_ink = overrides.adaptive_ink;
            if !overrides.clock_variant.is_empty() {
                config.widgets.cards[0].style_variant = Some(overrides.clock_variant.clone());
                config.widgets.clock_style =
                    legacy_clock_style_for_variant(&overrides.clock_variant).into();
            }
            if !overrides.music_variant.is_empty() {
                config.widgets.cards[1].style_variant = Some(overrides.music_variant.clone());
            }
        } else {
            config.widgets.ambient = bundle.widgets.ambient;
            config.widgets.adaptive_ink = bundle.widgets.adaptive_ink;
        }
        // 单项材质、玻璃感与明暗色调统一重置为跟随新主题，确保整桌一键切换一致。
        config.widgets.theme_mode.clear();
        for card in &mut config.widgets.cards {
            card.material = "follow".into();
            card.glass_intensity = None;
            card.theme_mode = None;
        }
        for inst in &mut config.widgets.instances {
            inst.card.material = "follow".into();
            inst.card.glass_intensity = None;
            inst.card.theme_mode = None;
        }
    }
    if scope.atmosphere {
        config.aesthetics.ambient_particles = bundle.aesthetics.ambient_particles.clone();
    }
    if scope.taskbar_appearance {
        // 严格遵循原生优先原则：只同步透明/模糊/圆角/着色外观，不改变原生任务栏布局与交互。
        config.taskbar.desktop_mode = bundle.taskbar_desktop_mode.clone();
        config.taskbar.radius = bundle.taskbar_corner_radius;
        config.taskbar.custom_tint = bundle.taskbar_accent_tint;
        config.taskbar.tint_hex = bundle.taskbar_accent_color.clone();
        config.taskbar.wallpaper_tint = bundle.aesthetics.ambient_color_sync;
    }
    if scope.apply_layout && !bundle.recommended_layout.is_empty() {
        config.widgets.enabled = true;
        for kind in 0..COUNT {
            config.widgets.toggle(kind, false);
        }
        for slot in &bundle.recommended_layout {
            if slot.kind >= COUNT {
                continue;
            }
            config.widgets.toggle(slot.kind, true);
            let card = &mut config.widgets.cards[slot.kind];
            if scope.widget {
                card.material = "follow".into();
                card.glass_intensity = None;
                card.theme_mode = None;
                if let Some(ref variant) = slot.style_variant {
                    card.style_variant = Some(variant.clone());
                    if slot.kind == 0 {
                        config.widgets.clock_style = legacy_clock_style_for_variant(variant).into();
                    }
                }
            }
            card.size_class = slot.size_class;
            card.center = Some(slot.center);
            let clamped_scale = slot.scale.clamp(60, 180);
            card.scale = clamped_scale;
            if slot.kind == 0 {
                config.widgets.clock_scale = clamped_scale;
            }
        }
    }
    if scope.apply_hide_desktop_icons {
        config.aesthetics.hide_desktop_icons = bundle.aesthetics.hide_desktop_icons;
    }
    if scope.any() {
        config.aesthetics.active_theme_preset = bundle.id.clone();
    }
}

/// 按 ID 套用内置桌面方案（完整包合并）。
pub fn apply_preset_by_id(config: &mut AppConfig, preset_id: &str) -> Option<ThemeBundle> {
    let bundle = builtin_presets().into_iter().find(|p| p.id == preset_id)?;
    apply_bundle(config, &bundle);
    Some(bundle)
}

/// 将桌面美学方案包安全合并进当前配置，保留用户个人数据与快捷应用列表。
pub fn apply_bundle(config: &mut AppConfig, bundle: &ThemeBundle) {
    config.general.settings_theme = settings_theme_from_bundle(&bundle.theme_mode);
    config.general.settings_accent = settings_accent_from_index(bundle.accent_index);
    config.island.theme_mode = island_theme_from_bundle(&bundle.theme_mode);
    config.island.material_skin = bundle.island_material_skin.clone();
    config.island.face_skin = bundle.island_face_skin.clone();
    config.island.style = bundle.island_style.clone();

    let saved_custom = if config.aesthetics.active_theme_preset.is_empty()
        || config.aesthetics.active_theme_preset == CUSTOM_THEME_ID
    {
        Some(capture_custom_theme(config))
    } else {
        config.aesthetics.custom_theme.clone()
    };
    config.aesthetics = bundle.aesthetics.clone();
    config.aesthetics.unified_material = bundle.resolved_unified_material().to_owned();
    config.aesthetics.custom_theme = saved_custom;
    if config.aesthetics.active_theme_preset.is_empty() {
        config.aesthetics.active_theme_preset = bundle.id.clone();
    }

    // 保留用户已填写的倒数日标题、日期、记录列表与私人待办
    let prev_title = config.widgets.countdown_title.clone();
    let prev_date = config.widgets.countdown_target_date.clone();
    let prev_countdown_items = std::mem::take(&mut config.widgets.countdown_items);
    let prev_countdown_active = config.widgets.countdown_active_index;
    let todos = std::mem::take(&mut config.widgets.todos);
    config.widgets = bundle.widgets.clone();
    config.widgets.material = bundle.resolved_unified_material().to_owned();
    config.widgets.todos = todos;
    config.widgets.countdown_items = prev_countdown_items;
    config.widgets.countdown_active_index = prev_countdown_active;
    if !config.widgets.countdown_items.is_empty() {
        config.widgets.sync_active_countdown_fields();
    } else {
        if config.widgets.countdown_title.is_empty() && !prev_title.is_empty() {
            config.widgets.countdown_title = prev_title;
        }
        if config.widgets.countdown_target_date.is_empty() && !prev_date.is_empty() {
            config.widgets.countdown_target_date = prev_date;
        }
    }

    for bar in &mut config.dock.bars {
        if let Some(edge) = bundle.dock_edge {
            bar.edge = edge;
        }
        for container in &mut bar.containers {
            container.material = bundle.dock_material;
            container.corner_radius = bundle.dock_corner_radius;
            container.icon_glass_badge = bundle.dock_icon_glass_badge;
            container.real_backdrop_blur = bundle.aesthetics.real_backdrop_blur;
        }
    }

    config.taskbar.enabled = bundle.taskbar_enabled;
    config.taskbar.desktop_mode = bundle.taskbar_desktop_mode.clone();
    config.taskbar.layout = bundle.taskbar_layout.clone();
    config.taskbar.floating = bundle.taskbar_layout == "floating";
    config.taskbar.radius = bundle.taskbar_corner_radius;
    config.taskbar.custom_tint = bundle.taskbar_accent_tint;
    config.taskbar.tint_hex = bundle.taskbar_accent_color.clone();
    config.taskbar.wallpaper_tint = bundle.aesthetics.ambient_color_sync;

    config.visualizer.style = visualizer_style_from_bundle(&bundle.visualizer_style);
    config.visualizer.palette = visualizer_palette_from_bundle(&bundle.visualizer_color_mode);
    config.visualizer.sync_album_color =
        matches!(bundle.visualizer_color_mode.as_str(), "album" | "auto");
}

/// 将当前桌面美化状态导出为 `.lumitheme` Schema v2 方案包（自动剔除个人隐私与密钥）。
pub fn export_bundle(config: &AppConfig, name: &str, description: &str) -> ThemeBundle {
    let first_bar = config.dock.bars.first();
    let first_container = first_bar.and_then(|bar| bar.containers.first());
    let accent_index = match config.general.settings_accent.as_str() {
        "blue" | "sky" => 1,
        "green" | "mint" => 2,
        "amber" => 3,
        _ => 0,
    };
    let unified = if !config.general.settings_scheme_material.is_empty() {
        config.general.settings_scheme_material.clone()
    } else if config.aesthetics.unified_material.trim().is_empty() {
        config.widgets.material.clone()
    } else {
        config.aesthetics.unified_material.clone()
    };
    ThemeBundle {
        schema_version: 2,
        id: "custom_export".into(),
        name: if name.trim().is_empty() {
            "我的 Lumi 桌面方案".into()
        } else {
            name.trim().to_owned()
        },
        description: description.trim().to_owned(),
        theme_mode: config.general.settings_theme.clone(),
        accent_index,
        aesthetics: DesktopAesthetics {
            custom_theme: None,
            ..config.aesthetics.clone()
        },
        // 布局模板不包含用户的私人待办、倒数日、便签、相册路径、饮水记录与专注任务。
        widgets: DesktopWidgets {
            todos: Vec::new(),
            countdown_items: Vec::new(),
            countdown_active_index: 0,
            countdown_title: "专注当下".into(),
            countdown_target_date: String::new(),
            focus_task: String::new(),
            note_text: String::new(),
            photo_dir: String::new(),
            water_ml: 0,
            water_date: String::new(),
            instances: config
                .widgets
                .instances
                .iter()
                .map(|inst| crate::desktop_layout::Instance {
                    todos: Vec::new(),
                    title: String::new(),
                    target: String::new(),
                    note_text: String::new(),
                    ..inst.clone()
                })
                .collect(),
            ..config.widgets.clone()
        },
        island_material_skin: config.island.material_skin.clone(),
        island_face_skin: config.island.face_skin.clone(),
        island_style: config.island.style.clone(),
        dock_material: first_container.map_or(DockMaterial::Follow, |c| c.material),
        dock_corner_radius: first_container.map_or(22.0, |c| c.corner_radius),
        dock_icon_glass_badge: first_container.is_some_and(|c| c.icon_glass_badge),
        dock_edge: first_bar.map(|b| b.edge),
        taskbar_enabled: config.taskbar.enabled,
        taskbar_desktop_mode: config.taskbar.desktop_mode.clone(),
        taskbar_layout: if config.taskbar.floating {
            "floating".into()
        } else {
            config.taskbar.layout.clone()
        },
        taskbar_corner_radius: config.taskbar.radius,
        taskbar_accent_tint: config.taskbar.custom_tint,
        taskbar_accent_color: config.taskbar.tint_hex.clone(),
        visualizer_style: config.visualizer.style.clone(),
        visualizer_color_mode: config.visualizer.palette.clone(),
        unified_material: Some(unified.clone()),
        widget_overrides: Some(ThemeWidgetStyle {
            material: unified,
            clock_variant: config.widgets.cards[0]
                .style_variant
                .clone()
                .unwrap_or_else(|| "minimal_poster".into()),
            music_variant: config.widgets.cards[1]
                .style_variant
                .clone()
                .unwrap_or_else(|| "frosted_album".into()),
            ambient: config.widgets.ambient,
            adaptive_ink: config.widgets.adaptive_ink,
        }),
        recommended_layout: Vec::new(),
    }
}

pub fn save_bundle_file(path: &Path, bundle: &ThemeBundle) -> io::Result<()> {
    let json = serde_json::to_string_pretty(bundle)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    AppConfig::atomic_write(path, json.as_bytes())
}

pub fn load_bundle_file(path: &Path) -> io::Result<ThemeBundle> {
    let raw = fs::read_to_string(path)?;
    let value: serde_json::Value = serde_json::from_str(&raw)?;
    if !value.is_object() || !["aesthetics", "widgets", "unified_material", "theme_mode"]
        .iter().any(|key| value.get(key).is_some())
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "缺少主题内容"));
    }
    let bundle: ThemeBundle = serde_json::from_value(value)?;
    if !matches!(bundle.theme_mode.as_str(), "auto" | "light" | "dark" | "system")
        || !bundle.dock_corner_radius.is_finite()
        || bundle.dock_corner_radius < 0.0
    {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "主题包参数无效"));
    }
    if !(1..=2).contains(&bundle.schema_version) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "不支持的主题包版本"));
    }
    Ok(bundle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_layout::Todo;

    #[test]
    fn builtin_presets_include_all_eight_official_themes() {
        let presets = builtin_presets();
        let ids: Vec<&str> = presets.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec![
                "liquid_glass_light",
                "obsidian_midnight",
                "cyber_neon",
                "forest_cream",
                "macos_studio",
                "warm_paper",
                "anodized_studio",
                "editorial_borderless",
            ]
        );
        for preset in &presets {
            assert_eq!(preset.schema_version, 2);
            assert!(preset.unified_material.is_some());
            assert!(preset.widget_overrides.is_some());
            assert!(!preset.recommended_layout.is_empty());
        }
    }

    #[test]
    fn builtin_presets_apply_and_preserve_user_countdown_date() {
        let mut config = AppConfig::default();
        config.widgets.countdown_target_date = "2027-01-01".into();
        let applied = apply_preset_by_id(&mut config, "liquid_glass_light").unwrap();
        assert_eq!(applied.id, "liquid_glass_light");
        assert!(config.aesthetics.real_backdrop_blur);
        assert!(config.widgets.enabled);
        assert_eq!(config.island.material_skin, "liquid_glass");
        assert_eq!(config.widgets.countdown_target_date, "2027-01-01");
    }

    #[test]
    fn export_and_reimport_bundle_roundtrips() {
        let mut config = AppConfig::default();
        apply_preset_by_id(&mut config, "cyber_neon").unwrap();
        config.general.settings_background_image = r"C:\secret\personal_photo.png".into();
        let exported = export_bundle(&config, "测试方案", "描述");
        let serialized = serde_json::to_string(&exported).unwrap();
        assert!(!serialized.contains("personal_photo.png"));
        assert!(!serialized.contains("settings_background_image"));
        let decoded: ThemeBundle = serde_json::from_str(&serialized).unwrap();
        assert_eq!(decoded.schema_version, 2);
        assert_eq!(decoded.island_material_skin, "aurora_bar");
        assert_eq!(decoded.island_face_skin, "pixel");
        assert_eq!(decoded.dock_material, DockMaterial::PrismGlass);
        assert_eq!(decoded.resolved_unified_material(), "liquid_glass");
    }

    #[test]
    fn all_builtin_presets_produce_valid_parseable_configs() {
        for preset in builtin_presets() {
            let mut full = AppConfig::default();
            apply_bundle(&mut full, &preset);
            let serialized = toml::to_string_pretty(&full).unwrap();
            AppConfig::parse(&serialized).unwrap_or_else(|err| {
                panic!("apply_bundle({}) produced invalid config: {err}", preset.id)
            });

            let mut scoped = AppConfig::default();
            apply_preset_scoped(&mut scoped, &preset.id, ThemeApplyScope::default()).unwrap();
            assert!(
                !is_active_preset_modified(&scoped),
                "freshly applied preset {} should not report modified",
                preset.id
            );
            let scoped_toml = toml::to_string_pretty(&scoped).unwrap();
            AppConfig::parse(&scoped_toml).unwrap_or_else(|err| {
                panic!(
                    "apply_preset_scoped({}) produced invalid config: {err}",
                    preset.id
                )
            });
        }
    }

    #[test]
    fn scoped_apply_resets_card_overrides_syncs_atmosphere_taskbar_and_undoes_cleanly() {
        let mut config = AppConfig::default();
        config.widgets.cards[0].material = "metal".into();
        config.widgets.cards[1].material = "paper".into();
        config.widgets.todos = vec![Todo {
            text: "买牛奶".into(),
            done: false,
            ..Default::default()
        }];
        config.taskbar.layout = "native".into();
        config.taskbar.floating = false;
        config.aesthetics.hide_desktop_icons = false;
        let orig_center = config.widgets.cards[0].center;
        let snapshot = capture_theme_snapshot(&config);

        apply_preset_scoped(&mut config, "warm_paper", ThemeApplyScope::default()).unwrap();
        assert_eq!(config.aesthetics.unified_material, "paper");
        assert_eq!(config.widgets.material, "paper");
        assert_eq!(config.widgets.cards[0].material, "follow");
        assert_eq!(config.widgets.cards[1].material, "follow");
        assert_eq!(config.dock.bars[0].containers[0].material, DockMaterial::Follow);
        assert_eq!(config.taskbar.desktop_mode, "blur");
        assert_eq!(config.taskbar.layout, "native");
        assert!(!config.taskbar.floating);
        assert_eq!(config.widgets.cards[0].center, orig_center);
        assert_eq!(config.widgets.todos.len(), 1);
        assert!(!is_active_preset_modified(&config));

        // 单独修改一张卡片材质即触发「暖纸书房 · 自定义」
        config.widgets.cards[0].material = "obsidian".into();
        assert!(is_active_preset_modified(&config));

        // 撤销应完整还原到套用前状态，同时保留私人待办
        restore_theme_snapshot(&mut config, &snapshot);
        assert_eq!(config.widgets.cards[0].material, "metal");
        assert_eq!(config.widgets.cards[1].material, "paper");
        assert_eq!(config.widgets.todos.len(), 1);
        assert_eq!(config.widgets.todos[0].text, "买牛奶");
    }

    #[test]
    fn apply_layout_opt_in_applies_recommended_composition_without_touching_todos() {
        let mut config = AppConfig::default();
        config.widgets.todos = vec![Todo {
            text: "机密待办".into(),
            done: false,
            ..Default::default()
        }];
        let scope = ThemeApplyScope {
            apply_layout: true,
            ..Default::default()
        };
        apply_preset_scoped(&mut config, "anodized_studio", scope).unwrap();
        assert!(config.widgets.enabled);
        assert!(config.widgets.clock_enabled);
        assert!(config.widgets.system_ring_enabled);
        assert!(config.widgets.battery_enabled);
        assert_eq!(
            config.widgets.cards[0].size_class,
            Some(WidgetSizeClass::Small)
        );
        assert_eq!(
            config.widgets.cards[0].style_variant.as_deref(),
            Some("swiss_analog")
        );
        assert_eq!(config.widgets.todos.len(), 1);
        assert_eq!(config.widgets.todos[0].text, "机密待办");
    }

    #[test]
    fn countdown_items_preserved_on_apply_and_stripped_on_export() {
        let mut config = AppConfig::default();
        config.widgets.countdown_items = vec![crate::desktop_layout::CountdownItem {
            title: "私人纪念日".into(),
            target_date: "2027-05-20".into(),
        }];
        config.widgets.countdown_active_index = 0;
        config.widgets.sync_active_countdown_fields();

        let exported = export_bundle(&config, "测试包", "");
        assert!(exported.widgets.countdown_items.is_empty());
        assert_eq!(exported.widgets.countdown_active_index, 0);

        apply_bundle(&mut config, &exported);
        assert_eq!(config.widgets.countdown_items.len(), 1);
        assert_eq!(config.widgets.countdown_items[0].title, "私人纪念日");
        assert_eq!(config.widgets.countdown_title, "私人纪念日");
        assert_eq!(config.widgets.countdown_target_date, "2027-05-20");
    }

    #[test]
    fn custom_theme_preserves_legacy_config_and_restores_cleanly() {
        let mut config = AppConfig::default();
        config.general.settings_theme = "dark".into();
        config.general.settings_accent = "amber".into();
        config.island.material_skin = "default".into();
        config.dock.bars[0].containers[0].material = DockMaterial::FrostedIsland;
        config.dock.bars[0].containers[0].corner_radius = 18.0;
        config.dock.bars[0].containers[0].real_backdrop_blur = false;
        config.aesthetics.real_backdrop_blur = false;
        config.aesthetics.active_theme_preset = CUSTOM_THEME_ID.into();

        // 从自定义主题切到内置主题时应自动备份自定义快照。
        apply_preset_scoped(&mut config, "liquid_glass_light", ThemeApplyScope::default()).unwrap();
        assert_eq!(config.aesthetics.active_theme_preset, "liquid_glass_light");
        assert_eq!(config.general.settings_theme, "light");
        assert!(config.aesthetics.custom_theme.is_some());

        // 切回自定义主题应完整还原老配置并可被 TOML 正常解析。
        let restored =
            apply_preset_scoped(&mut config, CUSTOM_THEME_ID, ThemeApplyScope::default()).unwrap();
        assert_eq!(restored.id, CUSTOM_THEME_ID);
        assert_eq!(config.aesthetics.active_theme_preset, CUSTOM_THEME_ID);
        assert_eq!(config.general.settings_theme, "dark");
        assert_eq!(config.general.settings_accent, "amber");
        assert_eq!(
            config.dock.bars[0].containers[0].material,
            DockMaterial::FrostedIsland
        );
        assert_eq!(config.dock.bars[0].containers[0].corner_radius, 18.0);
        assert!(!config.dock.bars[0].containers[0].real_backdrop_blur);
        assert!(!config.aesthetics.real_backdrop_blur);

        let serialized = toml::to_string_pretty(&config).unwrap();
        AppConfig::parse(&serialized).expect("custom theme config must parse cleanly");
    }

    #[test]
    fn custom_theme_falls_back_to_classic_defaults_when_unsaved() {
        let mut config = AppConfig::default();
        apply_preset_scoped(&mut config, "liquid_glass_light", ThemeApplyScope::default()).unwrap();
        config.aesthetics.custom_theme = None;

        apply_preset_scoped(&mut config, CUSTOM_THEME_ID, ThemeApplyScope::default()).unwrap();
        assert_eq!(config.aesthetics.active_theme_preset, CUSTOM_THEME_ID);
        assert_eq!(config.general.settings_theme, "system");
        assert_eq!(config.general.settings_accent, "violet");
        assert_eq!(
            config.dock.bars[0].containers[0].material,
            DockMaterial::ModularPills
        );
        assert!(!config.aesthetics.real_backdrop_blur);
        assert!(!config.dock.bars[0].containers[0].real_backdrop_blur);
    }

    #[test]
    fn active_preset_modified_tracks_user_customization_and_reset() {
        let mut config = AppConfig::default();
        assert!(!is_active_preset_modified(&config));

        config.dock.bars[0].containers[0].material = DockMaterial::Transparent;
        config.dock.bars[0].containers[0].glass = 0.0;
        config.dock.bars[0].containers[0].border = 0.0;
        apply_preset_scoped(&mut config, "liquid_glass_light", ThemeApplyScope::default()).unwrap();
        assert_eq!(config.dock.bars[0].containers[0].glass, 0.7);
        assert_eq!(config.dock.bars[0].containers[0].border, 1.0);
        assert!(!is_active_preset_modified(&config));

        // 用户修改 Dock 材质、氛围粒子或组件材质均标记为「液态极简白 · 自定义」。
        config.dock.bars[0].containers[0].material = DockMaterial::FrostedIsland;
        assert!(is_active_preset_modified(&config));

        // 恢复默认后回到官方模板状态。
        apply_preset_scoped(&mut config, "liquid_glass_light", ThemeApplyScope::default()).unwrap();
        assert!(!is_active_preset_modified(&config));

        config.aesthetics.ambient_particles = "sakura".into();
        assert!(is_active_preset_modified(&config));
    }

    #[test]
    fn apply_layout_without_widget_scope_preserves_card_style_and_material() {
        let mut config = AppConfig::default();
        config.widgets.cards[0].material = "obsidian".into();
        config.widgets.cards[0].theme_mode = Some("dark".into());
        config.widgets.cards[0].glass_intensity = Some(42);
        config.widgets.cards[0].style_variant = Some("digital".into());

        let scope = ThemeApplyScope {
            app: false,
            island: false,
            dock: false,
            widget: false,
            atmosphere: false,
            taskbar_appearance: false,
            apply_layout: true,
            apply_hide_desktop_icons: false,
        };
        apply_preset_scoped(&mut config, "liquid_glass_light", scope).unwrap();
        assert_eq!(config.widgets.cards[0].material, "obsidian");
        assert_eq!(config.widgets.cards[0].theme_mode.as_deref(), Some("dark"));
        assert_eq!(config.widgets.cards[0].glass_intensity, Some(42));
        assert_eq!(
            config.widgets.cards[0].style_variant.as_deref(),
            Some("digital")
        );
    }

    #[test]
    fn export_bundle_strips_private_p5b_fields_and_instances() {
        let mut config = AppConfig::default();
        config.widgets.todos.push(crate::desktop_layout::Todo {
            text: "私密待办".into(),
            done: false,
            ..Default::default()
        });
        config.widgets.countdown_title = "私人纪念日".into();
        config.widgets.countdown_target_date = "2027-05-01".into();
        config.widgets.focus_task = "写季度总结".into();
        config.widgets.note_text = "私密便签正文".into();
        config.widgets.photo_dir = r"C:\Users\me\Pictures\Private".into();
        config.widgets.water_ml = 1250;
        config.widgets.water_date = "2026-12-30".into();
        let dup = config.widgets.duplicate(11).unwrap();
        config.widgets.instances[dup - COUNT].note_text = "副本私密正文".into();

        let exported = export_bundle(&config, "公开方案", "");
        assert!(exported.widgets.todos.is_empty());
        assert_eq!(exported.widgets.countdown_title, "专注当下");
        assert!(exported.widgets.countdown_target_date.is_empty());
        assert!(exported.widgets.focus_task.is_empty());
        assert!(exported.widgets.note_text.is_empty());
        assert!(exported.widgets.photo_dir.is_empty());
        assert_eq!(exported.widgets.water_ml, 0);
        assert!(exported.widgets.water_date.is_empty());
        assert!(exported.widgets.instances[0].note_text.is_empty());
    }

    #[test]
    fn all_builtin_presets_apply_cleanly_without_mutating_companion_style() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 8);
        for preset in presets {
            let mut config = AppConfig::default();
            config.widgets.cards[crate::desktop_layout::COMPANION_WIDGET_INDEX].style_variant =
                Some("persona_card".into());
            apply_bundle_scoped(&mut config, &preset, ThemeApplyScope::default());
            assert_eq!(
                config.widgets.cards[crate::desktop_layout::COMPANION_WIDGET_INDEX]
                    .style_variant
                    .as_deref(),
                Some("persona_card")
            );
        }
    }

    #[test]
    fn official_presets_leave_ambient_off_and_cover_light_dark_borderless() {
        let presets = builtin_presets();
        for preset in &presets {
            assert!(
                !preset.widgets.ambient,
                "preset {} should not auto-enable ambient mode",
                preset.id
            );
            if let Some(ref overrides) = preset.widget_overrides {
                assert!(
                    !overrides.ambient,
                    "preset {} widget_overrides should not auto-enable ambient",
                    preset.id
                );
            }
        }
        let by_id = |id: &str| presets.iter().find(|p| p.id == id).unwrap();
        let light = by_id("liquid_glass_light");
        assert_eq!(light.theme_mode, "light");
        assert_eq!(light.resolved_unified_material(), "liquid_glass");
        assert!(!light.recommended_layout.is_empty());

        let dark = by_id("obsidian_midnight");
        assert_eq!(dark.theme_mode, "dark");
        assert_eq!(dark.resolved_unified_material(), "obsidian");
        assert!(!dark.recommended_layout.is_empty());

        let borderless = by_id("editorial_borderless");
        assert_eq!(borderless.resolved_unified_material(), "borderless");
        assert!(!borderless.recommended_layout.is_empty());
    }
}
