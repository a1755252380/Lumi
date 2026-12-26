//! 只发布已提交的视觉值。会话各自记住已发序号，离线期间只保留最新一份。
use lumi_core::{config::AppConfig, window_material as window};
use lumi_sdk::{
    rpc::Message,
    surface::{self, Material, Style, Tone, Update},
};
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Publisher(Mutex<Option<Update>>);

fn style(config: &AppConfig, key: &str, follow: bool, light: bool) -> Style {
    let material = match key {
        "acrylic" => Material::Acrylic,
        "mica" => Material::Mica,
        "metal" => Material::Metal,
        "paper" => Material::Paper,
        "obsidian" => Material::Obsidian,
        "borderless" => Material::Borderless,
        _ => Material::LiquidGlass,
    };
    let tone = match (
        material,
        follow,
        config.aesthetics.active_theme_preset.as_str(),
    ) {
        (Material::LiquidGlass, true, "cyber_neon") => Tone::Cyber,
        (Material::LiquidGlass, true, "macos_studio") => Tone::Studio,
        _ => Tone::Default,
    };
    Style {
        material,
        dark: window::dark(config, key, light),
        tone,
    }
}
impl Publisher {
    pub fn update(&self, config: &AppConfig, system_light: bool) {
        // 部分应用时方案材质只属于设置中心，独立窗口始终使用桌面统一值。
        let desktop = style(
            config,
            window::material(&config.aesthetics.unified_material),
            true,
            system_light,
        );
        let embedded = match window::effective(config) {
            "original" => desktop,
            key => style(
                config,
                key,
                config.general.settings_material == "follow",
                system_light,
            ),
        };
        let mut latest = self.0.lock().unwrap();
        if latest.is_some_and(|v| v.embedded == embedded && v.standalone == desktop) {
            return;
        }
        *latest = Some(Update {
            revision: latest.map_or(1, |v| v.revision + 1),
            embedded,
            standalone: desktop,
        });
    }
    pub fn changed(&self, sent: &mut u64) -> Option<Message> {
        let value = (*self.0.lock().unwrap())?;
        if *sent >= value.revision {
            return None;
        }
        *sent = value.revision;
        Some(Message::call(
            None,
            surface::CHANGED,
            serde_json::json!(value),
        ))
    }
}

#[test]
fn surface_mount_restore_reconnect_and_undo() {
    use lumi_sdk::surface::Cache;
    let hub = Publisher::default();
    let mut config = AppConfig::default();
    config.aesthetics.unified_material = "metal".into();
    config.general.settings_material = "paper".into();
    let mut sent = 0;
    let cache = Cache::new();
    let send = |seq: &mut u64| {
        let Message::Call(msg) = hub.changed(seq).unwrap() else {
            panic!()
        };
        assert_eq!(msg.method, surface::CHANGED);
        assert!(cache.accept(msg.params).embedded);
    };
    hub.update(&config, true);
    send(&mut sent);
    assert_eq!(cache.get(true).unwrap().material, Material::Paper);
    let desktop = cache.get(false).unwrap();
    assert_eq!(desktop.material, Material::Metal);
    hub.update(&config, true);
    assert!(hub.changed(&mut sent).is_none());
    config.general.settings_material = "original".into();
    hub.update(&config, true);
    send(&mut sent);
    assert_eq!(cache.get(true), Some(desktop));
    config.general.settings_material = "paper".into();
    hub.update(&config, true);
    send(&mut sent);
    assert_eq!(cache.get(true).unwrap().material, Material::Paper);
    assert_eq!(cache.get(false), Some(desktop));
    assert!(hub.changed(&mut 0).is_some());
    config.general.settings_material = "follow".into();
    config.general.settings_scheme_material = "obsidian".into();
    hub.update(&config, true);
    send(&mut sent);
    assert_eq!(cache.get(true).unwrap().material, Material::Obsidian);
    assert!(cache.get(true).unwrap().dark);
    assert_eq!(cache.get(false), Some(desktop));
    config.general.settings_material = "original".into();
    hub.update(&config, true);
    send(&mut sent);
    assert_eq!(cache.get(true), Some(desktop));
}
