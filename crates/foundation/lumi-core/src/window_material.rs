//! 设置中心与插件宿主共享解析规则，窗口局部来源仅作用于嵌入面板。
use crate::config::AppConfig;

pub const IDS: [&str; 8] = [
    "liquid_glass",
    "acrylic",
    "mica",
    "metal",
    "paper",
    "obsidian",
    "borderless",
    "original",
];

pub fn material(raw: &str) -> &'static str {
    let key = crate::config::normalize_surface_material_key(raw);
    if key == "liquid_glass"
        && !matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "glass" | "liquid" | "liquid_glass" | "apple_glass" | "prism_glass" | "multi_grid"
        )
    {
        "original"
    } else {
        key
    }
}

pub fn scheme(config: &AppConfig) -> &'static str {
    let saved = &config.general.settings_scheme_material;
    if !saved.is_empty() {
        return material(saved);
    }
    material(&config.aesthetics.unified_material)
}

pub fn effective(config: &AppConfig) -> &'static str {
    match config.general.settings_material.as_str() {
        "follow" => scheme(config),
        fixed => material(fixed),
    }
}

pub fn dark(config: &AppConfig, key: &str, system_light: bool) -> bool {
    key == "obsidian"
        || match config.general.settings_theme.as_str() {
            "dark" => true,
            "light" => false,
            _ => !system_light,
        }
}
