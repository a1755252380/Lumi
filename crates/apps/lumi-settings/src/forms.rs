use super::*;
use std::sync::mpsc::{self, TryRecvError};

#[derive(Clone, Copy)]
pub(super) enum Form {
    Desktop,
    WidgetSwitch,
    Appearance,
    Material,
    SettingsBackground,
    Channel,
    Mail,
    Persona,
    Quota,
}

fn split_rules(value: &str) -> Vec<String> {
    value
        .split([',', '，', ';', '；', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn valid_base_url(value: &str) -> bool {
    value.is_empty()
        || value
            .strip_prefix("https://")
            .or_else(|| value.strip_prefix("http://"))
            .is_some_and(|rest| {
                !rest.contains(['?', '#', '@'])
                    && !rest.contains(char::is_whitespace)
                    && !rest.split('/').next().unwrap_or_default().is_empty()
            })
}

impl Controller {
    pub(super) fn bind_forms(self: &Rc<Self>, ui: &SettingsCenter) {
        let settings = ui.global::<Settings>();
        let weak = ui.as_weak();
        settings.on_request_provider(move |id| {
            if let Some(ui) = weak.upgrade() {
                ui.invoke_request_provider(id);
            }
        });

        let weak = ui.as_weak();
        let ctl = Rc::downgrade(self);
        settings.on_preview_appearance(move |mode, accent| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            if mode < 0 {
                ctl.sync_theme(&ui);
            } else if (mode as usize) < THEMES.len() && (accent as usize) < SETTINGS_ACCENTS.len() {
                let theme = ui.global::<Theme>();
                theme.set_dark_mode(match mode {
                    1 => false,
                    2 => true,
                    _ => !theme::is_apps_light_theme(),
                });
                theme.set_accent_index(accent);
            }
        });

        let weak = ui.as_weak();
        let ctl = Rc::downgrade(self);
        settings.on_save_mail_rules(move |ignored, keywords| {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                ctl.submit_form(
                    &ui,
                    Change::MailRules(split_rules(&ignored), split_rules(&keywords)),
                    Form::Mail,
                );
            }
        });

        let weak = ui.as_weak();
        let ctl = Rc::downgrade(self);
        settings.on_discard_channel(move || {
            if let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) {
                let s = ui.global::<Settings>();
                restore_channel(&s);
                s.set_form_error(Default::default());
                ctl.sync_bubble_ai(&ui);
            }
        });

        let weak = ui.as_weak();
        let ctl = Rc::downgrade(self);
        settings.on_save_channel(move || {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else { return };
            let s = ui.global::<Settings>();
            let id = s.get_channel_id().to_string();
            let mut profile = {
                let state = ctl.state.borrow();
                let ai = &state.file.config.island.bubble_ai;
                ai.profile_for(&id)
            };
            if !lumi_core::config::BUBBLE_AI_PRESETS.iter().any(|p| p.id == id)
                || profile.api_key != s.get_saved_api_key().as_str()
                || profile.model != s.get_saved_model().as_str()
                || profile.base_url != s.get_saved_url().as_str() {
                s.set_form_error("渠道配置已在其他位置更新，请取消修改后重新编辑。".into());
                ui.invoke_form_finished(false);
                return;
            }
            profile.api_key = s.get_bubble_ai_api_key().trim().to_owned();
            profile.base_url = s.get_bubble_ai_base_url().trim().to_owned();
            profile.model = s.get_bubble_ai_model_input().trim().to_owned();
            if !valid_base_url(&profile.base_url) {
                s.set_form_error("请填写完整的 HTTPS 或 HTTP 服务地址，不含账号、查询参数或空格。留空使用默认地址。".into());
                ui.invoke_form_finished(false);
                return;
            }
            ctl.submit_form(&ui, Change::AiProfile(id, profile), Form::Channel);
        });
    }

    /// 在副本中合并待写入的即时设置和本次表单。失败时丢弃副本，避免取消后草稿被定时器写回。
    pub(super) fn submit_form(self: &Rc<Self>, ui: &SettingsCenter, change: Change, form: Form) {
        let s = ui.global::<Settings>();
        if s.get_form_busy() {
            return;
        }
        s.set_form_error(Default::default());
        s.set_form_busy(true);
        self.save_timer.stop();
        let mut file = self.state.borrow().file.clone();
        let submitted = file.pending_count();
        let credential = match &change {
            Change::AddQuotaSource(source) => Some(source.clone()),
            _ => None,
        };
        file.update(Edit::new(&file.config, 0, change));
        let path = self.path.clone();
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let result = file.flush(&path).ok().map(|_| file);
            if result.is_none()
                && let Some(source) = credential
            {
                QuotaPreview::delete_credential(&source);
            }
            let _ = tx.send(result);
        });
        let weak = ui.as_weak();
        let ctl = Rc::downgrade(self);
        self.form_timer
            .start(TimerMode::Repeated, Duration::from_millis(32), move || {
                let saved = match rx.try_recv() {
                    Err(TryRecvError::Empty) => return,
                    Err(TryRecvError::Disconnected) => None,
                    Ok(result) => result,
                };
                let Some(ctl) = ctl.upgrade() else { return };
                ctl.form_timer.stop();
                let Some(ui) = weak.upgrade() else { return };
                let s = ui.global::<Settings>();
                s.set_form_busy(false);
                let Some(saved) = saved else {
                    s.set_form_error("保存失败，已保留输入。请检查配置文件后重试。".into());
                    if matches!(form, Form::Material | Form::SettingsBackground) {
                        ctl.material_pending.take();
                        s.set_form_error(Default::default());
                        ctl.status(&ui, "保存失败，草稿已保留。请检查配置后重试。");
                    }
                    if matches!(form, Form::Quota) {
                        ctl.quota.borrow_mut().finish_save(false);
                        ctl.sync_quota(&ui, false);
                        s.set_form_error(Default::default());
                    }
                    s.set_save_failed(submitted != 0);
                    if matches!(form, Form::Desktop | Form::WidgetSwitch) {
                        s.set_form_error(Default::default());
                        if matches!(form, Form::Desktop) {
                            if ctl
                                .desktop
                                .borrow()
                                .as_ref()
                                .is_some_and(|sess| sess.has_preview_theme_delta())
                            {
                                ctl.material_pending.take();
                            }
                            ctl.end_desktop(&ui, false);
                        } else {
                            ctl.render(&ui);
                            ctl.status(&ui, "组件开关保存失败，请重试。");
                        }
                        return;
                    }
                    ui.invoke_form_finished(false);
                    return;
                };
                match form {
                    Form::Desktop | Form::WidgetSwitch => {}
                    Form::Material => ctl.finish_material(&ui),
                    Form::SettingsBackground => {}
                    Form::Channel => restore_channel(&s),
                    Form::Quota => ctl.quota.borrow_mut().finish_save(true),
                    Form::Appearance => s.set_appearance_open(false),
                    Form::Persona => {
                        s.invoke_reset_trial();
                        super::persona::trial::clear_calibration(&s);
                        s.set_persona_open(false);
                    }
                    Form::Mail => {
                        let mail = &saved.config.mail;
                        let ignored: slint::SharedString = mail.ignored_senders.join(", ").into();
                        let keywords: slint::SharedString =
                            mail.custom_otp_keywords.join(", ").into();
                        s.set_mail_ignored_senders(ignored.clone());
                        s.set_mail_saved_ignored_senders(ignored);
                        s.set_mail_custom_keywords(keywords.clone());
                        s.set_mail_saved_custom_keywords(keywords);
                    }
                }
                ctl.state.borrow_mut().file.finish_commit(saved, submitted);
                s.set_save_failed(false);
                ctl.render(&ui);
                if matches!(form, Form::Material) { ctl.sync_frame_timer(&ui); }
                if matches!(form, Form::SettingsBackground) {
                    let has_bg = !ctl.state.borrow().file.config.general.settings_background_image.is_empty();
                    ctl.status(&ui, if has_bg { "已应用自定义背景照片" } else { "已恢复默认背景" });
                } else {
                    ctl.status(&ui, "已保存");
                }
                if matches!(form, Form::Desktop) {
                    let applied_preview = ctl
                        .desktop
                        .borrow()
                        .as_ref()
                        .is_some_and(|sess| sess.has_preview_theme_delta());
                    if applied_preview {
                        ctl.finish_material(&ui);
                        ctl.render(&ui);
                    }
                    ctl.end_desktop(&ui, true);
                    return;
                }
                if matches!(form, Form::WidgetSwitch) {
                    return;
                }
                ui.invoke_form_finished(true);
                if matches!(form, Form::Persona) && s.get_history_memory() {
                    s.set_history_memory(false);
                    s.invoke_pa_action("import".into(), 0);
                }
            });
    }
}

fn restore_channel(s: &Settings) {
    s.set_bubble_ai_api_key(s.get_saved_api_key());
    s.set_bubble_ai_base_url(s.get_saved_url());
    s.set_bubble_ai_model_input(s.get_saved_model());
}

#[test]
fn channel_endpoint_and_rule_validation() {
    assert!(valid_base_url(""));
    assert!(valid_base_url("https://example.org/v1"));
    assert!(valid_base_url("http://localhost:11434/v1"));
    assert!(!valid_base_url("https:///empty"));
    assert!(!valid_base_url("https://server/?key=value"));
    assert_eq!(split_rules("a， b; c\n"), ["a", "b", "c"]);
}

#[test]
fn isolated_channel_draft_round_trip_and_window_sizes() {
    use super::tests::{capture_persona_frame, test_settings_window};
    use std::fs;
    let window = test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    let dir = std::env::temp_dir().join(format!(
        "lumi-forms-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&dir).unwrap();
    let path = dir.join("config.toml");
    let cfg = AppConfig::default();
    cfg.save(&path).unwrap();
    let ctl = Controller::new(cfg, path.clone(), MessageHost::new().unwrap());
    ctl.bind_bubble_ai(&ui);
    let s = ui.global::<Settings>();
    ui.show().unwrap();
    for page in [4, 3, 10, 14, 13] {
        ctl.state.borrow_mut().page = page;
        ctl.render(&ui);
        ui.global::<Theme>().set_anim_duration(0);
        for (w, h) in [(860, 610), (1260, 760)] {
            window.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            window.draw_if_needed(|r| {
                r.render(&mut pixels, w as usize);
            });
            capture_persona_frame(&format!("settings-{page}"), w, h, &pixels);
            assert!(pixels.windows(2).any(|p| p[0] != p[1]));
        }
    }
    let before = fs::read(&path).unwrap();
    s.set_bubble_ai_base_url("invalid".into());
    assert!(s.get_channel_dirty());
    s.invoke_save_channel();
    assert!(!s.get_form_error().is_empty());
    s.invoke_discard_channel();
    assert!(!s.get_channel_dirty());
    assert_eq!(fs::read(&path).unwrap(), before);
    s.set_bubble_ai_model_input("demo-model".into());
    ctl.sync_bubble_ai(&ui);
    assert_eq!(s.get_bubble_ai_model_input(), "demo-model");
    let wait = || {
        let start = Instant::now();
        while s.get_form_busy() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(20));
            slint::platform::update_timers_and_animations();
        }
    };
    fs::write(&path, "invalid = [").unwrap();
    s.invoke_save_channel();
    wait();
    assert!(s.get_channel_dirty());
    assert!(!s.get_form_error().is_empty());
    fs::write(&path, &before).unwrap();
    s.invoke_save_channel();
    wait();
    assert!(!s.get_channel_dirty());
    assert_eq!(
        AppConfig::load(&path)
            .unwrap()
            .island
            .bubble_ai
            .active_profile()
            .model,
        "demo-model"
    );
    let original = s.get_channel_id();
    s.invoke_bubble_ai_select_provider("deepseek".into());
    assert_eq!(s.get_channel_id(), "deepseek");
    s.set_bubble_ai_model_input("other-model".into());
    s.invoke_save_channel();
    wait();
    let saved = AppConfig::load(&path).unwrap().island.bubble_ai;
    assert_eq!(saved.provider, original.as_str());
    assert_eq!(saved.profile_for("deepseek").model, "other-model");
    s.invoke_toggle_default_model("deepseek".into());
    assert_eq!(ctl.state.borrow().file.config.island.bubble_ai.provider, "deepseek");
    s.invoke_toggle_default_model("deepseek".into());
    assert!(ctl.state.borrow().file.config.island.bubble_ai.provider.is_empty());
    ui.hide().unwrap();
    fs::remove_file(&path).unwrap();
    let _ = fs::remove_dir(&dir);
}
