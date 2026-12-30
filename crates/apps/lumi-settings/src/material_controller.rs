use super::*;
use lumi_core::theme_bundle::{self as themes, ThemeApplyScope};
use materials::{Delta, Draft, IDS};

impl Controller {
    pub(super) fn bind_materials(self: &Rc<Self>, ui: &SettingsCenter) {
        let s = ui.global::<Settings>();
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_preview_theme(
            move |id,
                  app,
                  island,
                  dock,
                  widget,
                  atmosphere,
                  taskbar_appearance,
                  apply_layout,
                  apply_hide_desktop_icons| {
                let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                    return;
                };
                if ui.global::<Settings>().get_form_busy() {
                    return;
                }
                let mut draft = ctl.material_draft.borrow_mut();
                if !id.is_empty() {
                    draft.preset = Some(id.to_string());
                    draft.imported = None;
                }
                draft.scope = ThemeApplyScope {
                    app,
                    island,
                    dock,
                    widget,
                    atmosphere,
                    taskbar_appearance,
                    apply_layout,
                    apply_hide_desktop_icons,
                };
                drop(draft);
                ctl.sync_theme(&ui);
            },
        );
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_material_action(move |action| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let s = ui.global::<Settings>();
            if s.get_form_busy() {
                return;
            }
            match action.as_str() {
                "discard" => {
                    let scope = ctl.material_draft.borrow().scope;
                    ctl.material_draft.replace(Draft {
                        scope,
                        ..Default::default()
                    });
                    s.set_comparing(false);
                }
                "compare" => {}
                "toggle" => ctl.material_draft.borrow_mut().follow = Some(!s.get_material_follow()),
                "undo" => {
                    let undo = ctl.theme_undo.borrow().clone();
                    if let Some(delta) = undo
                        && !s.get_material_dirty()
                        && delta.matches(&ctl.state.borrow().file.config)
                    {
                        ctl.commit_material(&ui, delta);
                    }
                    return;
                }
                "apply" | "reset" | "custom" => {
                    let saved = ctl.state.borrow().file.config.clone();
                    if action == "reset" {
                        let scope = ctl.material_draft.borrow().scope;
                        ctl.material_draft.replace(Draft {
                            preset: Some(saved.aesthetics.active_theme_preset.clone()),
                            scope,
                            ..Default::default()
                        });
                        ctl.sync_theme(&ui);
                    }
                    let mut next = ctl.material_draft.borrow().preview(&saved);
                    if action == "custom" {
                        themes::save_custom_theme(&mut next);
                    }
                    let delta =
                        Delta::between(&saved, &next, ctl.material_draft.borrow().local.is_some());
                    ctl.commit_material(&ui, delta);
                    return;
                }
                key if key == "follow" || IDS.contains(&key) => {
                    ctl.material_draft.borrow_mut().local = Some(key.into())
                }
                _ => return,
            }
            ctl.sync_theme(&ui);
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_import_settings_bg(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let s = ui.global::<Settings>();
            if s.get_form_busy() || s.get_custom_bg_busy() {
                return;
            }
            if let Some(path) = native::pick_background_image_file() {
                ctl.load_background_async(&ui, path, Some(Rc::downgrade(&ctl)));
            }
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_clear_settings_bg(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let s = ui.global::<Settings>();
            if s.get_form_busy() || s.get_custom_bg_busy() {
                return;
            }
            ctl.bg_generation.fetch_add(1, Ordering::Relaxed);
            ctl.bg_timer.stop();
            ctl.bg_loaded_path.borrow_mut().clear();
            clear_custom_bg_props(&s);
            ctl.submit_form(
                &ui,
                Change::SettingsBackgroundImage(String::new()),
                forms::Form::SettingsBackground,
            );
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_import_theme_bundle(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && !ui.global::<Settings>().get_form_busy()
                && let Some(path) = native::pick_theme_bundle_file()
            {
                ctl.bundle_io(&ui, move || themes::load_bundle_file(&path).map(Some));
            }
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        s.on_export_theme_bundle(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade())
                && !ui.global::<Settings>().get_form_busy()
                && let Some(path) = native::save_theme_bundle_file()
            {
                let bundle = themes::export_bundle(
                    &ctl.state.borrow().file.config,
                    "我的 Lumi 桌面方案",
                    "由 Lumi 设置中心导出",
                );
                ctl.bundle_io(&ui, move || {
                    themes::save_bundle_file(&path, &bundle).map(|_| None)
                });
            }
        });
    }

    fn bundle_io(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        work: impl FnOnce() -> std::io::Result<Option<themes::ThemeBundle>> + Send + 'static,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        ui.global::<Settings>().set_form_busy(true);
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        self.bundle_timer
            .start(TimerMode::Repeated, Duration::from_millis(32), move || {
                let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                    return;
                };
                let result = match rx.try_recv() {
                    Ok(r) => r,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(_) => Err(std::io::Error::other("文件操作中断")),
                };
                ctl.bundle_timer.stop();
                ui.global::<Settings>().set_form_busy(false);
                match result {
                    Ok(None) => ctl.status(&ui, "已导出已应用的桌面方案"),
                    Ok(Some(bundle)) => {
                        let mut draft = ctl.material_draft.borrow_mut();
                        draft.preset = Some(if bundle.aesthetics.active_theme_preset.is_empty() {
                            bundle.id.clone()
                        } else {
                            bundle.aesthetics.active_theme_preset.clone()
                        });
                        draft.imported = Some(bundle);
                        draft.follow = None;
                        drop(draft);
                        ctl.sync_theme(&ui);
                        ctl.status(&ui, "正在预览导入方案");
                    }
                    Err(e) => ctl.status(&ui, &format!("主题包操作失败：{e}")),
                }
            });
    }

    fn commit_material(self: &Rc<Self>, ui: &SettingsCenter, delta: Delta) {
        if delta.empty() {
            self.status(ui, "当前方案已生效");
            return;
        }
        self.material_pending.replace(Some(delta.clone()));
        self.submit_form(ui, Change::Material(delta), forms::Form::Material);
    }

    pub(super) fn finish_material(&self, ui: &SettingsCenter) {
        let scope = self.material_draft.borrow().scope;
        self.material_draft.replace(Draft {
            scope,
            ..Default::default()
        });
        ui.global::<Settings>().set_comparing(false);
        self.theme_undo
            .replace(self.material_pending.take().and_then(|mut delta| {
                if delta.reverse {
                    return None;
                }
                delta.reverse = true;
                Some(delta)
            }));
    }

    pub(super) fn sync_material(&self, ui: &SettingsCenter, saved: &AppConfig) {
        let s = ui.global::<Settings>();
        let draft = self.material_draft.borrow();
        let candidate = (draft.local.is_some() || draft.preset.is_some() || draft.follow.is_some())
            .then(|| draft.preview(saved));
        let preview = candidate.as_ref().unwrap_or(saved);
        let dirty = candidate.is_some() && preview != saved;
        s.set_material_dirty(dirty);
        let undo = self.theme_undo.borrow();
        let valid = undo.as_ref().filter(|d| !dirty && d.matches(saved));
        s.set_material_undo(valid.is_some_and(|d| d.local));
        s.set_theme_can_undo(valid.is_some_and(|d| !d.local));
        s.set_material_follow(preview.general.settings_material == "follow");
        s.set_preview_id(preview.aesthetics.active_theme_preset.as_str().into());
        s.set_import_name(
            draft
                .imported
                .as_ref()
                .map_or("", |b| {
                    if b.name.is_empty() {
                        "导入方案"
                    } else {
                        &b.name
                    }
                })
                .into(),
        );
        let index = |id: &str| IDS.iter().position(|&key| key == id).unwrap_or(7) as i32;
        s.set_saved_surface(index(materials::effective(saved)));
        let desktop = |config: &AppConfig| {
            let id = index(materials::material(&config.aesthetics.unified_material));
            if id == 7 { 0 } else { id }
        };
        s.set_desktop_index(desktop(saved));
        s.set_preview_desktop_index(desktop(&preview));
        s.set_preview_hide_desktop_icons(preview.aesthetics.hide_desktop_icons);
        s.set_preview_atmosphere_on(
            !preview.aesthetics.ambient_particles.is_empty()
                && preview.aesthetics.ambient_particles != "off",
        );
        s.set_source_index(index(materials::effective(&preview)));
        let display = if dirty && s.get_comparing() {
            saved
        } else {
            preview
        };
        let key = materials::effective(display);
        let theme = ui.global::<Theme>();
        theme.set_surface(index(key));
        theme.set_tone(
            if display.general.settings_material == "follow" && key == "liquid_glass" {
                match display.aesthetics.active_theme_preset.as_str() {
                    "cyber_neon" => 8,
                    "macos_studio" => 9,
                    _ => 0,
                }
            } else {
                index(key)
            },
        );
        if !s.get_appearance_open() {
            theme.set_dark_mode(lumi_core::window_material::dark(
                display, key, theme::is_apps_light_theme(),
            ));
        }
    }

    pub(super) fn sync_custom_background(&self, ui: &SettingsCenter, configured: &str) {
        let trimmed = configured.trim();
        let s = ui.global::<Settings>();
        if trimmed.is_empty() {
            self.bg_generation.fetch_add(1, Ordering::Relaxed);
            self.bg_timer.stop();
            self.bg_loaded_path.borrow_mut().clear();
            clear_custom_bg_props(&s);
            return;
        }
        if self.bg_loaded_path.borrow().as_str() == trimmed && s.get_custom_bg_has() {
            return;
        }
        self.load_background_async(ui, PathBuf::from(trimmed), None);
    }

    /// 在工作线程解码并生成三档模糊背景图；传入 `persist_ctl` 时解码成功后写入配置。
    pub(super) fn load_background_async(
        &self,
        ui: &SettingsCenter,
        path: PathBuf,
        persist_ctl: Option<std::rc::Weak<Self>>,
    ) {
        let generation = self.bg_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let s = ui.global::<Settings>();
        s.set_custom_bg_busy(true);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(crate::bg_image::load_background_image(&path));
        });
        let bg_gen = Arc::clone(&self.bg_generation);
        let bg_path = Rc::clone(&self.bg_loaded_path);
        let bg_timer = Rc::clone(&self.bg_timer);
        let weak = ui.as_weak();
        self.bg_timer
            .start(TimerMode::Repeated, Duration::from_millis(32), move || {
                let Some(ui) = weak.upgrade() else {
                    bg_timer.stop();
                    return;
                };
                if bg_gen.load(Ordering::Relaxed) != generation {
                    bg_timer.stop();
                    return;
                }
                let result = match rx.try_recv() {
                    Ok(r) => r,
                    Err(std::sync::mpsc::TryRecvError::Empty) => return,
                    Err(_) => Err("图片读取中断，请重试".to_string()),
                };
                bg_timer.stop();
                let s = ui.global::<Settings>();
                s.set_custom_bg_busy(false);
                match result {
                    Ok(loaded) => {
                        s.set_custom_bg_image(loaded.raw.to_slint_image());
                        s.set_custom_bg_soft(loaded.soft_blur.to_slint_image());
                        s.set_custom_bg_frosted(loaded.frosted_blur.to_slint_image());
                        s.set_custom_bg_name(loaded.filename.into());
                        s.set_custom_bg_has(true);
                        *bg_path.borrow_mut() = loaded.path.clone();
                        if let Some(ctl) = persist_ctl.as_ref().and_then(|w| w.upgrade()) {
                            ctl.submit_form(
                                &ui,
                                Change::SettingsBackgroundImage(loaded.path),
                                forms::Form::SettingsBackground,
                            );
                        }
                    }
                    Err(err) => {
                        if let Some(ctl) = persist_ctl.as_ref().and_then(|w| w.upgrade()) {
                            ctl.status(&ui, &format!("背景照片加载失败：{err}"));
                        } else {
                            bg_path.borrow_mut().clear();
                            clear_custom_bg_props(&s);
                        }
                    }
                }
            });
    }
}

fn clear_custom_bg_props(s: &Settings) {
    s.set_custom_bg_has(false);
    s.set_custom_bg_busy(false);
    s.set_custom_bg_name(Default::default());
    s.set_custom_bg_image(slint::Image::default());
    s.set_custom_bg_soft(slint::Image::default());
    s.set_custom_bg_frosted(slint::Image::default());
}

#[cfg(test)]
#[test]
fn materials_preview_save_failure_retry_and_undo() {
    let _window = super::tests::test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "lumi-material-ui-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("config.toml");
    let base = AppConfig::initialize(&path).unwrap();
    let ctl = Controller::new(base.clone(), path.clone(), MessageHost::new().unwrap());
    ctl.state.borrow_mut().page = 10;
    ctl.bind_materials(&ui);
    ctl.sync_theme(&ui);
    let s = ui.global::<Settings>();
    let theme = ui.global::<Theme>();
    let action = |name: &str| s.invoke_material_action(name.into());
    let wait = || {
        let start = Instant::now();
        while s.get_form_busy() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
        }
    };
    assert!(s.get_material_follow());
    s.invoke_preview_theme(
        "cyber_neon".into(),
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    assert_eq!(theme.get_tone(), 8);
    action("discard");
    action("liquid_glass");
    assert_eq!(theme.get_tone(), 0);
    assert!(s.get_material_dirty());
    action("discard");
    assert!(!s.get_material_dirty());
    action("paper");
    assert_eq!(theme.get_surface(), 4);
    ui.invoke_request_close_window();
    assert!(s.get_unsaved_open());
    s.set_unsaved_open(false);
    ui.invoke_form_finished(false);
    s.set_comparing(true);
    action("compare");
    assert_eq!(theme.get_surface(), 0);
    s.set_comparing(false);
    action("compare");
    assert_eq!(theme.get_surface(), 4);
    assert_eq!(
        AppConfig::load(&path).unwrap().general.settings_material,
        "follow"
    );
    action("apply");
    wait();
    assert!(s.get_material_undo());
    assert!(!s.get_theme_can_undo());
    ctl.state.borrow_mut().page = 17;
    s.invoke_preview_theme(
        "anodized_studio".into(),
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    assert_eq!(theme.get_surface(), 4);
    action("toggle");
    assert_eq!(theme.get_surface(), 3);
    action("discard");
    assert_eq!(theme.get_surface(), 4);
    assert!(s.get_material_undo());
    s.invoke_preview_theme(
        "anodized_studio".into(),
        true,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
    );
    action("toggle");
    action("toggle");
    assert_eq!(theme.get_surface(), 4);
    action("toggle");
    let saved = std::fs::read(&path).unwrap();
    std::fs::write(&path, "[bad").unwrap();
    action("apply");
    wait();
    assert!(s.get_material_dirty());
    assert!(ctl.theme_undo.borrow().as_ref().unwrap().local);
    std::fs::write(&path, saved).unwrap();
    action("apply");
    wait();
    assert!(!s.get_material_dirty());
    assert!(s.get_theme_can_undo());
    let loaded = AppConfig::load(&path).unwrap();
    assert_eq!(materials::effective(&loaded), "metal");
    assert_eq!(
        loaded.aesthetics.unified_material,
        base.aesthetics.unified_material
    );
    action("undo");
    wait();
    assert!(!s.get_theme_can_undo());
    assert_eq!(
        AppConfig::load(&path).unwrap().general.settings_material,
        "paper"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(test)]
#[test]
fn custom_background_photo_persists_and_clears() {
    let _window = super::tests::test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "lumi-bg-ctl-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let photo = dir.join("custom_wall.png");
    let img = image::ImageBuffer::from_fn(240, 160, |x, y| {
        image::Rgba([(x % 255) as u8, (y % 255) as u8, 200, 255])
    });
    img.save(&photo).unwrap();

    let config_path = dir.join("config.toml");
    let base = AppConfig::initialize(&config_path).unwrap();
    let ctl = Controller::new(base, config_path.clone(), MessageHost::new().unwrap());
    ctl.bind_materials(&ui);
    ctl.sync_theme(&ui);
    let s = ui.global::<Settings>();
    assert!(!s.get_custom_bg_has());

    ctl.load_background_async(&ui, photo.clone(), Some(Rc::downgrade(&ctl)));
    let start = Instant::now();
    while s.get_custom_bg_busy() || s.get_form_busy() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
    assert!(s.get_custom_bg_has());
    assert_eq!(s.get_custom_bg_name().as_str(), "custom_wall.png");
    let saved = AppConfig::load(&config_path).unwrap();
    assert_eq!(
        saved.general.settings_background_image,
        photo.to_string_lossy()
    );

    s.invoke_clear_settings_bg();
    let start = Instant::now();
    while s.get_form_busy() {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(20));
        slint::platform::update_timers_and_animations();
    }
    assert!(!s.get_custom_bg_has());
    assert!(
        AppConfig::load(&config_path)
            .unwrap()
            .general
            .settings_background_image
            .is_empty()
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[cfg(test)]
#[test]
fn theme_preview_computed_flags_reset_keeps_scope_invalid_import_and_undo_preserves_todos() {
    let _window = super::tests::test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "lumi-p6-theme-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    let mut base = AppConfig::initialize(&path).unwrap();
    base.aesthetics.active_theme_preset = "liquid_glass_light".into();
    base.widgets.material = "liquid_glass".into();
    base.save(&path).unwrap();

    let ctl = Controller::new(base.clone(), path.clone(), MessageHost::new().unwrap());
    ctl.bind_materials(&ui);
    ctl.sync_theme(&ui);
    let s = ui.global::<Settings>();
    let wait = || {
        let start = Instant::now();
        while s.get_form_busy() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
        }
    };

    // 1) 预览图标显隐与粒子状态来自计算后的预览结果，而不是勾选框本身。
    s.invoke_preview_theme(
        "macos_studio".into(),
        true,
        true,
        true,
        true,
        true,
        true,
        false,
        false,
    );
    assert!(!s.get_preview_hide_desktop_icons());
    assert!(!s.get_preview_atmosphere_on());

    s.invoke_preview_theme(
        "macos_studio".into(),
        true,
        true,
        true,
        true,
        true,
        true,
        false,
        true,
    );
    assert!(s.get_preview_hide_desktop_icons());

    s.invoke_preview_theme(
        "obsidian_midnight".into(),
        true,
        true,
        true,
        true,
        true,
        true,
        false,
        false,
    );
    assert!(s.get_preview_atmosphere_on());

    // 2) 应用后修改无关字段（待办），撤销不应覆盖待办。
    s.invoke_material_action("apply".into());
    wait();
    assert!(s.get_theme_can_undo());
    {
        let mut st = ctl.state.borrow_mut();
        st.file.config.widgets.todos.push(lumi_core::desktop_layout::Todo {
            text: "保留的待办".into(),
            done: false,
            ..Default::default()
        });
        st.file.config.save(&path).unwrap();
    }
    s.invoke_material_action("undo".into());
    wait();
    let after_undo = AppConfig::load(&path).unwrap();
    assert_eq!(after_undo.widgets.todos.len(), 1);
    assert_eq!(after_undo.widgets.todos[0].text, "保留的待办");

    // 3) 恢复主题默认不静默重置用户已勾选的 scope。
    s.invoke_preview_theme(
        "obsidian_midnight".into(),
        true,
        false,
        false,
        false,
        false,
        false,
        true,
        true,
    );
    s.invoke_material_action("reset".into());
    wait();
    let kept_scope = ctl.material_draft.borrow().scope;
    assert!(kept_scope.apply_layout);
    assert!(kept_scope.apply_hide_desktop_icons);
    assert!(!kept_scope.island);

    // 4) 非法主题包加载失败，不覆盖当前已应用配置。
    let bad_bundle = dir.join("broken.lumitheme");
    std::fs::write(&bad_bundle, "{invalid").unwrap();
    assert!(themes::load_bundle_file(&bad_bundle).is_err());
    assert_eq!(
        AppConfig::load(&path).unwrap().widgets.todos[0].text,
        "保留的待办"
    );

    let _ = std::fs::remove_dir_all(dir);
}
