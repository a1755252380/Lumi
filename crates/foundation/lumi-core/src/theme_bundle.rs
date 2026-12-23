use std::{fs, io, path::Path};

use serde::{Deserialize, Serialize};

use crate::config::{
    AppConfig, CustomThemeDockBar, CustomThemeDockStyle, CustomThemeSnapshot, DesktopAesthetics,
    DesktopWidgets, DockEdge, DockMaterial,
};

/// 自定义主题（老版本默认配置 / 用户自定义风格）的预设 ID。
pub const CUSTOM_THEME_ID: &str = "custom";

/// `.lumitheme` 一键桌面美学方案包。
///
/// 仅包含视觉与排版相关配置，导入/套用时不会覆盖用户的邮箱账号、API Key、
/// 快捷应用列表或私人聊天记忆。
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
}

impl Default for ThemeBundle {
    fn default() -> Self {
        Self {
            schema_version: 1,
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
            dock_material: DockMaterial::ModularPills,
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
        }
    }
}

/// 官方内置 5 套一键桌面美化方案。
pub fn builtin_presets() -> Vec<ThemeBundle> {
    vec![
        ThemeBundle {
            schema_version: 1,
            id: "liquid_glass_light".into(),
            name: "液态极简白".into(),
            description: "浅色真背景毛玻璃 + 液态折射高光 + 极简大字桌面时钟 + 透明悬浮任务栏".into(),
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
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "dots".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::AppleGlass,
            dock_corner_radius: 24.0,
            dock_icon_glass_badge: true,
            dock_edge: None,
            taskbar_enabled: true,
            taskbar_desktop_mode: "clear".into(),
            taskbar_layout: "floating".into(),
            taskbar_corner_radius: 14,
            taskbar_accent_tint: false,
            taskbar_accent_color: "#38BDF8".into(),
            visualizer_style: "neon_glow".into(),
            visualizer_color_mode: "auto".into(),
        },
        ThemeBundle {
            schema_version: 1,
            id: "obsidian_midnight".into(),
            name: "黑曜暗夜".into(),
            description: "深邃亚克力毛玻璃 + 经典硬件黑灵动岛 + 翻页时钟 + 玻璃硬件仪表盘".into(),
            theme_mode: "dark".into(),
            accent_index: 0,
            aesthetics: DesktopAesthetics {
                real_backdrop_blur: true,
                glass_refraction: true,
                glass_blur_strength: 72,
                ambient_color_sync: true,
                auto_day_night_theme: false,
                hide_desktop_icons: false,
                osd_takeover_volume_brightness: true,
                ambient_particles: "fireflies".into(),
                active_theme_preset: "obsidian_midnight".into(),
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
                ..DesktopWidgets::default()
            },
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::FrostedIsland,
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
        },
        ThemeBundle {
            schema_version: 1,
            id: "cyber_neon".into(),
            name: "赛博霓虹".into(),
            description: "棱镜玻璃 Dock + 极简流光条灵动岛 + 像素表情 + 霓虹着色任务栏".into(),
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
            taskbar_layout: "floating".into(),
            taskbar_corner_radius: 16,
            taskbar_accent_tint: true,
            taskbar_accent_color: "#22D3EE".into(),
            visualizer_style: "mirror_bars".into(),
            visualizer_color_mode: "prism".into(),
        },
        ThemeBundle {
            schema_version: 1,
            id: "forest_cream".into(),
            name: "奶油森系".into(),
            description: "昼夜自动切换 + 柔和樱花微氛围 + 统一玻璃图标底板 + 专注倒数日".into(),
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
                ..DesktopWidgets::default()
            },
            island_material_skin: "liquid_glass".into(),
            island_face_skin: "minimal_line".into(),
            island_style: "pill".into(),
            dock_material: DockMaterial::ModularPills,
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
        },
        ThemeBundle {
            schema_version: 1,
            id: "macos_studio".into(),
            name: "macOS Studio".into(),
            description: "底部悬浮 Apple 玻璃 Dock + 顶部刘海岛 + 隐藏原生桌面图标 + 极净全透明任务栏".into(),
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
                ..DesktopWidgets::default()
            },
            island_material_skin: "default".into(),
            island_face_skin: "dots".into(),
            island_style: "notch".into(),
            dock_material: DockMaterial::AppleGlass,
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
        },
    ]
}

/// 主题中心分范围应用选项：只覆盖用户勾选的视觉模块，保留布局、开关与任务栏设置。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeApplyScope {
    pub app: bool,
    pub island: bool,
    pub dock: bool,
    pub widget: bool,
}

impl Default for ThemeApplyScope {
    fn default() -> Self {
        Self {
            app: true,
            island: true,
            dock: true,
            widget: true,
        }
    }
}

/// 单步撤销主题应用所需的视觉状态快照。
#[derive(Debug, Clone, PartialEq)]
pub struct ThemeUndoSnapshot {
    pub settings_theme: String,
    pub settings_accent: String,
    pub island_theme_mode: String,
    pub island_material_skin: String,
    pub island_face_skin: String,
    pub active_theme_preset: String,
    pub glass_refraction: bool,
    pub glass_blur_strength: u32,
    pub real_backdrop_blur: bool,
    pub dock_containers: Vec<(String, Vec<(DockMaterial, f32, bool, bool)>)>,
}

/// 捕获当前视觉状态快照，用于「撤销上次应用」。
pub fn capture_theme_snapshot(config: &AppConfig) -> ThemeUndoSnapshot {
    ThemeUndoSnapshot {
        settings_theme: config.general.settings_theme.clone(),
        settings_accent: config.general.settings_accent.clone(),
        island_theme_mode: config.island.theme_mode.clone(),
        island_material_skin: config.island.material_skin.clone(),
        island_face_skin: config.island.face_skin.clone(),
        active_theme_preset: config.aesthetics.active_theme_preset.clone(),
        glass_refraction: config.aesthetics.glass_refraction,
        glass_blur_strength: config.aesthetics.glass_blur_strength,
        real_backdrop_blur: config.aesthetics.real_backdrop_blur,
        dock_containers: config
            .dock
            .bars
            .iter()
            .map(|bar| {
                let styles = bar
                    .containers
                    .iter()
                    .map(|c| (c.material, c.corner_radius, c.icon_glass_badge, c.real_backdrop_blur))
                    .collect();
                (bar.id.clone(), styles)
            })
            .collect(),
    }
}

/// 还原单步主题应用前的视觉状态。
pub fn restore_theme_snapshot(config: &mut AppConfig, snapshot: &ThemeUndoSnapshot) {
    config.general.settings_theme = snapshot.settings_theme.clone();
    config.general.settings_accent = snapshot.settings_accent.clone();
    config.island.theme_mode = snapshot.island_theme_mode.clone();
    config.island.material_skin = snapshot.island_material_skin.clone();
    config.island.face_skin = snapshot.island_face_skin.clone();
    config.aesthetics.active_theme_preset = snapshot.active_theme_preset.clone();
    config.aesthetics.glass_refraction = snapshot.glass_refraction;
    config.aesthetics.glass_blur_strength = snapshot.glass_blur_strength;
    config.aesthetics.real_backdrop_blur = snapshot.real_backdrop_blur;

    for (bar_id, styles) in &snapshot.dock_containers {
        if let Some(bar) = config.dock.bars.iter_mut().find(|b| &b.id == bar_id) {
            for (container, &(material, corner_radius, icon_glass_badge, real_backdrop_blur)) in
                bar.containers.iter_mut().zip(styles.iter())
            {
                container.material = material;
                container.corner_radius = corner_radius;
                container.icon_glass_badge = icon_glass_badge;
                container.real_backdrop_blur = real_backdrop_blur;
            }
        }
    }
}

/// 按 ID 与勾选范围套用内置桌面方案，保留当前壁纸、桌面布局、组件开关和任务栏设置。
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
        config.aesthetics.glass_refraction = custom.glass_refraction;
        config.aesthetics.glass_blur_strength = custom.glass_blur_strength;
    }
    if scope.app || scope.island || scope.dock || scope.widget {
        config.aesthetics.active_theme_preset = CUSTOM_THEME_ID.into();
    }
    custom_theme_bundle()
}

fn default_dock_surface(material: DockMaterial) -> (f32, f32) {
    match material {
        DockMaterial::Transparent | DockMaterial::Borderless | DockMaterial::AmbientAura => {
            (0.0, 0.0)
        }
        DockMaterial::AppleGlass
        | DockMaterial::ModularPills
        | DockMaterial::FrostedIsland
        | DockMaterial::PrismGlass
        | DockMaterial::LiquidGlass
        | DockMaterial::Metal
        | DockMaterial::Paper
        | DockMaterial::Mica
        | DockMaterial::MultiGrid => (0.7, 1.0),
    }
}

/// 检查当前激活的官方内置主题是否已被用户二次修改。
/// 仅当激活的为官方内置主题（非 `custom`）且关键视觉配置偏离默认模板时返回 `true`。
pub fn is_active_preset_modified(config: &AppConfig) -> bool {
    let id = config.aesthetics.active_theme_preset.as_str();
    if id.is_empty() || id == CUSTOM_THEME_ID {
        return false;
    }
    let Some(bundle) = builtin_presets().into_iter().find(|p| p.id == id) else {
        return false;
    };
    if config.general.settings_theme != settings_theme_from_bundle(&bundle.theme_mode)
        || config.general.settings_accent != settings_accent_from_index(bundle.accent_index)
        || config.island.theme_mode != island_theme_from_bundle(&bundle.theme_mode)
        || config.island.material_skin != bundle.island_material_skin
        || config.island.face_skin != bundle.island_face_skin
        || config.aesthetics.real_backdrop_blur != bundle.aesthetics.real_backdrop_blur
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

pub fn apply_preset_scoped(
    config: &mut AppConfig,
    preset_id: &str,
    scope: ThemeApplyScope,
) -> Option<ThemeBundle> {
    if preset_id == CUSTOM_THEME_ID {
        return Some(apply_custom_theme_scoped(config, scope));
    }
    let bundle = builtin_presets().into_iter().find(|p| p.id == preset_id)?;
    // 从自定义主题（老版本配置）首次切换到内置方案时，自动备份当前视觉配置以便随时切回。
    if config.aesthetics.active_theme_preset.is_empty()
        || config.aesthetics.active_theme_preset == CUSTOM_THEME_ID
    {
        config.aesthetics.custom_theme = Some(capture_custom_theme(config));
    }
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
        config.aesthetics.glass_refraction = bundle.aesthetics.glass_refraction;
        config.aesthetics.glass_blur_strength = bundle.aesthetics.glass_blur_strength;
    }
    if scope.app || scope.island || scope.dock || scope.widget {
        config.aesthetics.active_theme_preset = bundle.id.clone();
    }
    Some(bundle)
}

/// 按 ID 套用内置桌面方案。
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
    config.aesthetics.custom_theme = saved_custom;
    if config.aesthetics.active_theme_preset.is_empty() {
        config.aesthetics.active_theme_preset = bundle.id.clone();
    }

    // 保留用户已填写的倒数日标题与日期（如果方案包为空）
    let prev_title = config.widgets.countdown_title.clone();
    let prev_date = config.widgets.countdown_target_date.clone();
    let todos = std::mem::take(&mut config.widgets.todos);
    config.widgets = bundle.widgets.clone();
    config.widgets.todos = todos;
    if config.widgets.countdown_title.is_empty() && !prev_title.is_empty() {
        config.widgets.countdown_title = prev_title;
    }
    if config.widgets.countdown_target_date.is_empty() && !prev_date.is_empty() {
        config.widgets.countdown_target_date = prev_date;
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

/// 将当前桌面美化状态导出为 `.lumitheme` 方案包（自动剔除个人隐私与密钥）。
pub fn export_bundle(config: &AppConfig, name: &str, description: &str) -> ThemeBundle {
    let first_bar = config.dock.bars.first();
    let first_container = first_bar.and_then(|bar| bar.containers.first());
    let accent_index = match config.general.settings_accent.as_str() {
        "blue" | "sky" => 1,
        "green" | "mint" => 2,
        "amber" => 3,
        _ => 0,
    };
    ThemeBundle {
        schema_version: 1,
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
        // 布局模板不包含用户的私人待办。
        widgets: DesktopWidgets { todos: Vec::new(), ..config.widgets.clone() },
        island_material_skin: config.island.material_skin.clone(),
        island_face_skin: config.island.face_skin.clone(),
        island_style: config.island.style.clone(),
        dock_material: first_container.map_or(DockMaterial::ModularPills, |c| c.material),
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
    }
}

pub fn save_bundle_file(path: &Path, bundle: &ThemeBundle) -> io::Result<()> {
    let json = serde_json::to_string_pretty(bundle)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    AppConfig::atomic_write(path, json.as_bytes())
}

pub fn load_bundle_file(path: &Path) -> io::Result<ThemeBundle> {
    let raw = fs::read_to_string(path)?;
    serde_json::from_str(&raw).map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let exported = export_bundle(&config, "测试方案", "描述");
        let serialized = serde_json::to_string(&exported).unwrap();
        let decoded: ThemeBundle = serde_json::from_str(&serialized).unwrap();
        assert_eq!(decoded.island_material_skin, "aurora_bar");
        assert_eq!(decoded.island_face_skin, "pixel");
        assert_eq!(decoded.dock_material, DockMaterial::PrismGlass);
    }

    #[test]
    fn all_builtin_presets_produce_valid_parseable_configs() {
        for preset in builtin_presets() {
            let mut full = AppConfig::default();
            apply_bundle(&mut full, &preset);
            let serialized = toml::to_string_pretty(&full).unwrap();
            AppConfig::parse(&serialized)
                .unwrap_or_else(|err| panic!("apply_bundle({}) produced invalid config: {err}", preset.id));

            let mut scoped = AppConfig::default();
            apply_preset_scoped(
                &mut scoped,
                &preset.id,
                ThemeApplyScope {
                    app: true,
                    island: true,
                    dock: true,
                    widget: true,
                },
            )
            .unwrap();
            let scoped_toml = toml::to_string_pretty(&scoped).unwrap();
            AppConfig::parse(&scoped_toml)
                .unwrap_or_else(|err| panic!("apply_preset_scoped({}) produced invalid config: {err}", preset.id));
        }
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
        let restored = apply_preset_scoped(&mut config, CUSTOM_THEME_ID, ThemeApplyScope::default()).unwrap();
        assert_eq!(restored.id, CUSTOM_THEME_ID);
        assert_eq!(config.aesthetics.active_theme_preset, CUSTOM_THEME_ID);
        assert_eq!(config.general.settings_theme, "dark");
        assert_eq!(config.general.settings_accent, "amber");
        assert_eq!(config.dock.bars[0].containers[0].material, DockMaterial::FrostedIsland);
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
        assert_eq!(config.dock.bars[0].containers[0].material, DockMaterial::ModularPills);
        assert!(!config.aesthetics.real_backdrop_blur);
        assert!(!config.dock.bars[0].containers[0].real_backdrop_blur);
    }

    #[test]
    fn active_preset_modified_tracks_user_customization_and_reset() {
        let mut config = AppConfig::default();
        assert!(!is_active_preset_modified(&config));

        // 从纯透明切到官方主题时应补全玻璃与描边参数，且初始未偏离默认模板。
        config.dock.bars[0].containers[0].material = DockMaterial::Transparent;
        config.dock.bars[0].containers[0].glass = 0.0;
        config.dock.bars[0].containers[0].border = 0.0;
        apply_preset_scoped(
            &mut config,
            "liquid_glass_light",
            ThemeApplyScope {
                app: true,
                island: true,
                dock: true,
                widget: false,
            },
        )
        .unwrap();
        assert_eq!(config.dock.bars[0].containers[0].glass, 0.7);
        assert_eq!(config.dock.bars[0].containers[0].border, 1.0);
        assert!(!is_active_preset_modified(&config));

        // 用户修改 Dock 材质后视为官方主题二次创作，应标记为已修改。
        config.dock.bars[0].containers[0].material = DockMaterial::FrostedIsland;
        assert!(is_active_preset_modified(&config));

        // 恢复默认后回到官方模板状态。
        apply_preset_scoped(
            &mut config,
            "liquid_glass_light",
            ThemeApplyScope {
                app: true,
                island: true,
                dock: true,
                widget: false,
            },
        )
        .unwrap();
        assert!(!is_active_preset_modified(&config));
    }
}
