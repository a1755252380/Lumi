//! AI 调度和本地陪伴分别保存，渠道变更不会覆盖私人偏好。
use super::*;
use lumi_core::config::{BUBBLE_AI_PRESETS, Island};

const GLOBAL_SLIDER_MIN: u32 = 5;
const GLOBAL_SLIDER_MAX: u32 = 600;
const PERSONAL_SECONDS: [u32; 8] = [5, 15, 30, 60, 300, 900, 1800, 3600];

fn format_interval(secs: u32) -> String {
    if secs < 60 {
        format!("{secs} 秒")
    } else if secs.is_multiple_of(60) {
        format!("{} 分钟", secs / 60)
    } else {
        format!("{} 分 {} 秒", secs / 60, secs % 60)
    }
}

/// 仅提供官方控制台入口。免费资格由平台和模型决定，不能根据渠道推断当前请求免费。
fn free_guide(id: &str) -> (&'static str, &'static str) {
    match id {
        "gemini" => (
            "https://aistudio.google.com/apikey",
            "登录 Google AI Studio，选择或创建项目，确认项目使用 Free Tier 后创建 API Key。\n2. 在 Gemini API 定价页确认所选模型的免费层可用。",
        ),
        "zhipu" => (
            "https://open.bigmodel.cn/usercenter/proj-mgmt/apikeys",
            "登录智谱开放平台，在项目的 API 密钥管理中创建通用 API Key。\n2. 在模型广场查找明确标为免费的 Flash 模型，核对完整模型 ID。",
        ),
        "siliconflow" => (
            "https://cloud.siliconflow.cn/account/ak",
            "登录硅基流动，在 API 密钥页面新建密钥。\n2. 在模型广场筛选免费对话模型，确认输入和输出单价均为 0，复制完整模型 ID。",
        ),
        "groq" => (
            "https://console.groq.com/keys",
            "登录 Groq Console，确认当前组织使用 Free Plan，点击 Create API Key。\n2. 在 Limits 中查看免费计划支持的模型及请求上限。",
        ),
        "openrouter" => (
            "https://openrouter.ai/settings/keys",
            "登录 OpenRouter，在 API Keys 页面点击 Create Key。\n2. 在 Models 中选择免费模型，复制包含 :free 后缀的完整模型 ID。",
        ),
        _ => ("", ""),
    }
}

#[test]
fn guides_match_free_presets() {
    for preset in BUBBLE_AI_PRESETS {
        let (url, steps) = free_guide(preset.id);
        assert_eq!(
            url.starts_with("https://"),
            preset.free_tier,
            "{}",
            preset.id
        );
        assert_eq!(!steps.is_empty(), preset.free_tier, "{}", preset.id);
    }
}

pub(super) fn sync(ui: &SettingsCenter, cfg: &Island) {
    let s = ui.global::<Settings>();
    let ai = &cfg.bubble_ai;
    let preset = BUBBLE_AI_PRESETS.iter()
        .find(|p| p.id == s.get_channel_id().as_str())
        .unwrap_or_else(|| ai.preset());
    let (url, steps) = if preset.free_tier {
        free_guide(preset.id)
    } else {
        ("", "")
    };
    s.set_free_key_url(url.into());
    s.set_free_guide(steps.into());
    let labels = std::iter::once("跟随默认渠道".into())
        .chain(BUBBLE_AI_PRESETS.iter().map(|p| p.label.into()))
        .collect();
    sync_vec_model(s.get_service_names(), labels, |m| s.set_service_names(m));
    let routes = std::iter::once("跟随默认渠道".into())
        .chain(BUBBLE_AI_PRESETS.iter().map(|preset| {
            let profile = ai.profile_for(preset.id);
            let model = if profile.model.trim().is_empty() {
                preset.default_model
            } else {
                profile.model.trim()
            };
            let name = preset.label.split('（').next().unwrap_or(preset.label);
            if profile.api_key.trim().is_empty() {
                format!("{name} · 未配置").into()
            } else {
                format!("{name} · {model}").into()
            }
        }))
        .collect();
    sync_vec_model(s.get_ai_route_names(), routes, |m| s.set_ai_route_names(m));
    let index = |id: &str| {
        BUBBLE_AI_PRESETS
            .iter()
            .position(|p| p.id == id)
            .map_or(0, |i| i as i32 + 1)
    };
    s.set_refill_route(index(&ai.routes.refill));
    s.set_live_route(index(&ai.routes.live));
    s.set_persona_route(index(&ai.routes.persona));
    s.set_refill_model_ready(ai.is_task_configured(lumi_core::config::AiTask::Refill));
    s.set_live_model_ready(ai.is_task_configured(lumi_core::config::AiTask::Live));
    s.set_service_warning(
        [&ai.routes.refill, &ai.routes.live, &ai.routes.persona]
            .iter()
            .any(|id| !id.is_empty() && (index(id) == 0 || !ai.has_configured_key(id))),
    );
    let prefs = &cfg.companion_preferences;
    let active = &ai.personas.active;
    if s.get_bond_owner().as_str() != active || !prefs.bonds || !prefs.enabled {
        s.set_bond_review(Default::default());
    }
    s.set_bond_owner(active.as_str().into());
    s.set_lively(prefs.lively);
    s.set_encounters(prefs.encounters);
    s.set_bonds(prefs.bonds);
    s.set_temperament(i32::from(*prefs.temperaments.get(active).unwrap_or(&0)).clamp(0, 5));
    s.set_local_memory(prefs.enabled);
    s.set_local_adaptive(prefs.adaptive);
    s.set_proactivity_level(prefs.proactivity.index());
    s.set_proactivity_summary(prefs.proactivity.summary().into());
    s.set_busy_mute(prefs.busy_mute);
    s.set_fullscreen_mute(prefs.fullscreen_mute);
    s.set_chat_sync_enabled(prefs.chat_sync_enabled);
    s.set_chat_sync_mode(prefs.chat_sync_mode.index());
    s.set_chat_sync_hint(prefs.chat_sync_mode.hint().into());
    s.set_click_to_chat(prefs.click_to_chat);
    s.set_chat_sync_privacy(prefs.chat_sync_privacy_guard);
    let global_secs = if prefs.interval_seconds > 0 || prefs.interval_minutes > 0 {
        prefs.global_interval_secs().min(u64::from(u32::MAX)) as u32
    } else {
        prefs.proactivity.suggested_interval_secs()
    };
    s.set_global_interval(global_secs.clamp(GLOBAL_SLIDER_MIN, GLOBAL_SLIDER_MAX) as i32);
    s.set_global_interval_text(format_interval(global_secs).into());
    s.set_personal_interval(
        prefs
            .personal_interval_secs(&ai.personas.active)
            .and_then(|secs| PERSONAL_SECONDS.iter().position(|&v| u64::from(v) == secs))
            .map_or(0, |i| i as i32 + 1),
    );
}

impl Controller {
    pub(super) fn bind_services(self: &Rc<Self>, ui: &SettingsCenter) {
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>()
            .on_service_route(move |task, index| {
                let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                    return;
                };
                let mut next = ctl.state.borrow().file.config.island.bubble_ai.clone();
                let id = match index {
                    0 => String::new(),
                    i if i > 0 && i as usize <= BUBBLE_AI_PRESETS.len() => {
                        BUBBLE_AI_PRESETS[i as usize - 1].id.to_owned()
                    }
                    _ => return,
                };
                match task {
                    0 => next.routes.refill = id,
                    1 => next.routes.live = id,
                    2 => next.routes.persona = id,
                    _ => return,
                }
                ctl.apply(&ui, Change::BubbleAi(next));
            });
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        ui.global::<Settings>().on_local_change(move |key, index| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            let state = ctl.state.borrow();
            let cfg = &state.file.config.island;
            let mut prefs = cfg.companion_preferences.clone();
            let id = cfg.bubble_ai.personas.active.clone();
            drop(state);
            match key.as_str() {
                "lively" => prefs.lively = index != 0,
                "encounters" => prefs.encounters = index != 0,
                "bonds" => prefs.bonds = index != 0,
                "temperament" if (0..=5).contains(&index) => {
                    if index == 0 {
                        prefs.temperaments.remove(&id);
                    } else {
                        prefs.temperaments.insert(id, index as u8);
                    }
                }
                "bond-reload" => prefs.bond_revision = prefs.bond_revision.wrapping_add(1),
                "review" | "forget-bond" => {
                    use lumi_core::bonds::{Action, update};
                    let settings = ui.global::<Settings>();
                    if settings.get_bond_busy() {
                        return;
                    }
                    let action = match (key.as_str(), index) {
                        ("review", _) => Action::Read,
                        (_, 0..=4) => Action::Forget(index as usize),
                        (_, -1) => Action::Clear,
                        (_, -2) => Action::ClearAll,
                        _ => return,
                    };
                    let deleting = key.as_str() == "forget-bond";
                    settings.set_bond_busy(true);
                    let weak = ui.as_weak();
                    if std::thread::Builder::new()
                        .spawn(move || {
                            let result = update(&id, action);
                            let _ = weak.upgrade_in_event_loop(move |ui| {
                                let s = ui.global::<Settings>();
                                s.set_bond_busy(false);
                                if deleting && result.is_ok() {
                                    s.invoke_local_change("bond-reload".into(), 0);
                                }
                                if s.get_bond_owner().as_str() != id
                                    || !s.get_bonds()
                                    || !s.get_local_memory()
                                {
                                    return;
                                }
                                match result {
                                    Ok(b) => s.set_bond_review(b.review().into()),
                                    Err(_) => s.invoke_notify_status(
                                        "共同经历读写失败，请检查本地权限".into(),
                                    ),
                                }
                            });
                        })
                        .is_err()
                    {
                        settings.set_bond_busy(false);
                        settings.invoke_notify_status("无法启动共同经历任务".into());
                    }
                    return;
                }
                "enabled" => prefs.enabled = index != 0,
                "adaptive" => prefs.adaptive = index != 0,
                "proactivity" if (0..=4).contains(&index) => {
                    let level = lumi_core::config::ProactivityLevel::from_index(index);
                    prefs.proactivity = level;
                    prefs.interval_seconds = level.suggested_interval_secs();
                    prefs.interval_minutes = 0;
                }
                "busy-mute" => prefs.busy_mute = index != 0,
                "fullscreen-mute" => prefs.fullscreen_mute = index != 0,
                "chat-sync" => {
                    prefs.chat_sync_enabled = index != 0;
                    if !prefs.chat_sync_enabled {
                        lumi_core::bubble_chat_bridge::clear_bridge();
                    }
                }
                "chat-sync-mode" if (0..=2).contains(&index) => {
                    prefs.chat_sync_mode = lumi_core::config::BubbleChatSyncMode::from_index(index);
                }
                "click-to-chat" => prefs.click_to_chat = index != 0,
                "chat-sync-privacy" => prefs.chat_sync_privacy_guard = index != 0,
                "global" => {
                    let secs = (index.max(0) as u32).clamp(GLOBAL_SLIDER_MIN, GLOBAL_SLIDER_MAX);
                    prefs.interval_seconds = secs;
                    prefs.interval_minutes = 0;
                }
                "personal" if !id.is_empty() => {
                    if index == 0 {
                        prefs.personal_seconds.remove(&id);
                        prefs.personal_minutes.remove(&id);
                    } else if let Some(&secs) =
                        PERSONAL_SECONDS.get(index.saturating_sub(1) as usize)
                    {
                        prefs.personal_seconds.insert(id.clone(), secs);
                        prefs.personal_minutes.remove(&id);
                    }
                }
                "reset" => prefs = Default::default(),
                _ => return,
            }
            ctl.apply(&ui, Change::Companion(prefs));
        });
    }
}
