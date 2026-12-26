use super::*;
use lumi_core::theme_bundle::{self as themes, ThemeApplyScope, ThemeBundle};
use std::sync::Arc;

pub use lumi_core::window_material::{IDS, effective, material};
#[cfg(test)]
use lumi_core::window_material::scheme;

#[derive(Clone, Default)]
pub struct Draft {
    pub local: Option<String>,
    pub preset: Option<String>,
    pub imported: Option<ThemeBundle>,
    pub follow: Option<bool>,
    pub scope: ThemeApplyScope,
}

impl Draft {
    pub fn preview(&self, saved: &AppConfig) -> AppConfig {
        let mut next = saved.clone();
        if let Some(local) = &self.local {
            next.general.settings_material.clone_from(local);
            return next;
        }
        if let Some(follow) = self.follow {
            next.general.settings_material =
                if follow { "follow" } else { effective(saved) }.into();
        }
        if !self.scope.any() && next.general.settings_material != "follow" {
            return next;
        }
        let Some(id) = &self.preset else { return next };
        let key = if let Some(bundle) = &self.imported {
            themes::apply_bundle_scoped(&mut next, bundle, self.scope);
            material(bundle.resolved_unified_material())
        } else if id == themes::CUSTOM_THEME_ID {
            themes::apply_preset_scoped(&mut next, id, self.scope);
            material(
                &saved
                    .aesthetics
                    .custom_theme
                    .clone()
                    .unwrap_or_default()
                    .unified_material,
            )
        } else if let Some(bundle) = themes::apply_preset_scoped(&mut next, id, self.scope) {
            material(bundle.resolved_unified_material())
        } else {
            return next;
        };
        // 即使只勾选窗口，方案身份也要能重启恢复。锁定取应用前的有效值。
        next.aesthetics.active_theme_preset.clone_from(id);
        next.general.settings_scheme_material =
            if key == material(&next.aesthetics.unified_material) {
                String::new()
            } else {
                key.into()
            };
        next.general
            .settings_accent
            .clone_from(&saved.general.settings_accent);
        next
    }
}

// 仅捕获实际变化的外观字段。提交时在写锁内校验旧值，撤销时使用相反方向。
type Check = dyn Fn(&AppConfig, bool) -> bool + Send + Sync;
type Assign = dyn Fn(&mut AppConfig, bool) + Send + Sync;
#[derive(Clone, Default)]
pub struct Delta {
    edits: Vec<(Arc<Check>, Arc<Assign>)>,
    pub local: bool,
    pub reverse: bool,
}
impl std::fmt::Debug for Delta {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Delta")
            .field("fields", &self.edits.len())
            .finish()
    }
}
impl Delta {
    pub fn between(a: &AppConfig, b: &AppConfig, local: bool) -> Self {
        let mut delta = Self {
            local,
            ..Self::default()
        };
        macro_rules! fields {
            ($($head:ident.$tail:ident),*) => {$(
                if a.$head.$tail != b.$head.$tail {
                    let pair=Arc::new([a.$head.$tail.clone(),b.$head.$tail.clone()]);
                    let expected=pair.clone();
                    delta.edits.push((Arc::new(move |c,reverse| c.$head.$tail == expected[reverse as usize]),
                        Arc::new(move |c,reverse| c.$head.$tail.clone_from(&pair[(!reverse) as usize]))));
                }
            )*}
        }
        fields!(
            general.settings_material,
            general.settings_scheme_material,
            general.settings_theme,
            aesthetics.active_theme_preset,
            aesthetics.custom_theme,
            aesthetics.unified_material,
            aesthetics.real_backdrop_blur,
            aesthetics.glass_refraction,
            aesthetics.glass_blur_strength,
            aesthetics.ambient_particles,
            aesthetics.hide_desktop_icons,
            island.theme_mode,
            island.material_skin,
            island.face_skin,
            taskbar.desktop_mode,
            taskbar.radius,
            taskbar.custom_tint,
            taskbar.tint_hex,
            taskbar.wallpaper_tint,
            dock.bars,
            widgets.enabled,
            widgets.clock_enabled,
            widgets.lyric_card_enabled,
            widgets.system_ring_enabled,
            widgets.countdown_enabled,
            widgets.calendar_enabled,
            widgets.weather_enabled,
            widgets.battery_enabled,
            widgets.todo_enabled,
            widgets.companion_enabled,
            widgets.lyrics_widget_enabled,
            widgets.lyrics_widget_show_controls,
            widgets.lyrics_widget_style,
            widgets.clock_style,
            widgets.clock_scale,
            widgets.material,
            widgets.theme_mode,
            widgets.ambient,
            widgets.adaptive_ink,
            widgets.cards,
            widgets.instances
        );
        delta
    }
    pub fn matches(&self, c: &AppConfig) -> bool {
        self.edits.iter().all(|(check, _)| check(c, self.reverse))
    }
    pub fn apply(&self, c: &mut AppConfig) {
        for (_, assign) in &self.edits {
            assign(c, self.reverse);
        }
    }
    pub fn empty(&self) -> bool {
        self.edits.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str) -> Draft {
        Draft {
            preset: Some(id.into()),
            ..Default::default()
        }
    }

    #[test]
    fn materials_upgrade_and_primary_path() {
        for old in ["", "[general]", "[general]\nsettings_material='future'"] {
            assert_eq!(effective(&AppConfig::parse(old).unwrap()), "original");
        }
        let mut fresh = AppConfig::default();
        fresh.general.settings_accent = "amber".into();
        assert_eq!(fresh.general.settings_material, "follow");
        let metal = preset("anodized_studio").preview(&fresh);
        assert_eq!(effective(&metal), "metal");
        for id in IDS {
            let candidate = Draft {
                local: Some(id.into()),
                ..Default::default()
            }
            .preview(&metal);
            assert_eq!(effective(&candidate), id);
            assert_ne!(candidate, metal);
            assert_eq!(
                themes::export_bundle(&candidate, "", ""),
                themes::export_bundle(&metal, "", "")
            );
            assert_eq!(candidate.dock, metal.dock);
            assert_eq!(candidate.widgets, metal.widgets);
        }
        let paper = Draft {
            local: Some("paper".into()),
            ..Default::default()
        }
        .preview(&metal);
        let black = preset("obsidian_midnight").preview(&paper);
        assert_eq!(effective(&black), "paper");
        let follow = Draft {
            local: Some("follow".into()),
            ..Default::default()
        }
        .preview(&black);
        assert_eq!(effective(&follow), "obsidian");
        assert_eq!(follow.general.settings_accent, "amber");
    }

    #[test]
    fn materials_scope_lock_and_undo() {
        let base = preset("forest_cream").preview(&AppConfig::default());
        for app in [false, true] {
            for follow in [false, true] {
                let mut draft = preset("anodized_studio");
                draft.scope = ThemeApplyScope {
                    app,
                    island: false,
                    dock: false,
                    widget: false,
                    atmosphere: false,
                    taskbar_appearance: false,
                    apply_layout: false,
                    apply_hide_desktop_icons: false,
                };
                draft.follow = Some(follow);
                let next = draft.preview(&base);
                assert_eq!(
                    next.aesthetics.unified_material,
                    base.aesthetics.unified_material
                );
                assert_eq!(effective(&next), if follow { "metal" } else { "mica" });
                assert_eq!(
                    next.general.settings_theme,
                    if app { "dark" } else { "system" }
                );
                let mut delta = Delta::between(&base, &next, false);
                let mut result = base.clone();
                delta.apply(&mut result);
                assert_eq!(result, next);
                delta.reverse = true;
                delta.apply(&mut result);
                assert_eq!(result, base);
            }
        }
    }

    #[test]
    fn materials_commit_retry_restart_and_import() {
        let dir = std::env::temp_dir().join(format!(
            "lumi-materials-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("config.toml");
        AppConfig::initialize(&path).unwrap();
        let base = AppConfig::load(&path).unwrap();
        let fixed = Draft {
            local: Some("original".into()),
            ..Default::default()
        }
        .preview(&base);
        let mut delta = Delta::between(&base, &fixed, true);
        let mut file = ConfigFile::new(base.clone());
        file.update(Edit::new(&base, 0, Change::Material(delta.clone())));
        std::fs::write(&path, "[bad").unwrap();
        assert!(file.flush(&path).is_err());
        assert_eq!(file.pending_count(), 1);
        base.save(&path).unwrap();
        file.flush(&path).unwrap();
        let mut loaded = AppConfig::load(&path).unwrap();
        assert_eq!(effective(&loaded), "original");
        let package = dir.join("theme.json");
        for version in [1, 2] {
            let mut bundle =
                themes::export_bundle(&preset("warm_paper").preview(&base), "test", "");
            bundle.schema_version = version;
            if version == 1 {
                bundle.unified_material = None;
            }
            themes::save_bundle_file(&package, &bundle).unwrap();
            let imported = themes::load_bundle_file(&package).unwrap();
            let draft = Draft {
                preset: Some(imported.aesthetics.active_theme_preset.clone()),
                imported: Some(imported),
                ..Default::default()
            };
            let result = draft.preview(&loaded);
            assert_eq!(effective(&result), "original");
            assert_eq!(scheme(&result), "paper");
        }
        std::fs::write(&package, "{}").unwrap();
        assert!(themes::load_bundle_file(&package).is_err());
        loaded.general.settings_theme = "dark".into();
        delta.reverse = true;
        delta.apply(&mut loaded);
        assert_eq!(loaded.general.settings_theme, "dark");
        assert_eq!(loaded.general.settings_material, "follow");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
