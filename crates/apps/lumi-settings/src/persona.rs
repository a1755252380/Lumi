//! 人格编辑草稿独立于保存配置。导入与远程生成只产生草稿。
use super::*;
#[path = "persona_chat.rs"]
mod chat;
use lumi_core::{
    config::BubbleAi,
    persona::{EVENTS, Library, PRESETS, Persona, Rule, presets},
};
use lumi_island::{BubbleCopyEngine, BubbleIntent, BubbleSlots};
use std::io::{Read, Write};

const LABELS: [&str; 32] = [
    "日常问候",
    "饭点",
    "深夜",
    "周一",
    "下班",
    "专注",
    "退出全屏",
    "摸头",
    "轻戳",
    "长按",
    "复制",
    "连续复制",
    "断网",
    "恢复联网",
    "负载升高",
    "过热",
    "降温",
    "静音",
    "高音量",
    "新通知",
    "消息刷屏",
    "连续退格",
    "大写锁定",
    "碰壁",
    "拖动眩晕",
    "久别重逢",
    "快速切窗",
    "晃动窗口",
    "图片复制 / 截图",
    "音频切换（仅模拟）",
    "清空回收站（仅模拟）",
    "USB 接入（仅模拟）",
];

fn ids(lib: &Library) -> Vec<String> {
    std::iter::once(String::new())
        .chain(PRESETS.iter().map(|v| v.to_string()))
        .chain(lib.custom.keys().cloned())
        .collect()
}
pub(super) fn sync(ui: &SettingsCenter, lib: &Library) {
    let s = ui.global::<Settings>();
    let keys = ids(lib);
    let names = keys
        .iter()
        .map(|id| {
            lib.custom
                .get(id)
                .or_else(|| presets().get(id))
                .map_or("跟随原有风格", |p| p.name.as_str())
                .into()
        })
        .collect();
    sync_vec_model(s.get_persona_names(), names, |v| s.set_persona_names(v));
    s.set_persona_index(
        keys.iter()
            .position(|id| *id == lib.active)
            .unwrap_or_default() as i32,
    );
}
fn event(s: &Settings, p: &Persona, index: usize) {
    let Some(key) = EVENTS.get(index) else { return };
    let rule = p.events.get(*key).cloned().unwrap_or_default();
    s.set_persona_sample("".into());
    s.set_persona_event(index as i32);
    s.set_persona_face(
        rule.face
            .and_then(|v| {
                lumi_core::persona::Face::OPTIONS
                    .iter()
                    .position(|f| *f == v)
            })
            .map_or(0, |i| i as i32 + 1),
    );
    s.set_persona_still(rule.suppress_gesture);
    s.set_persona_lines(rule.lines.join("|").into());
    s.set_persona_probability(
        rule.probability
            .map(|v| v.to_string())
            .unwrap_or_default()
            .into(),
    );
    s.set_persona_cooldown(
        rule.cooldown
            .map(|v| v.to_string())
            .unwrap_or_default()
            .into(),
    );
}
fn show(s: &Settings, p: &Persona, id: &str) {
    s.set_form_error(Default::default());
    trial::clear_calibration(s);
    s.set_editing_persona(!id.is_empty());
    s.set_persona_draft(serde_json::to_string(&(id, p)).unwrap_or_default().into());
    s.set_persona_name(p.name.as_str().into());
    s.set_persona_editor_tab(0);
    s.invoke_reset_trial();
    s.set_persona_chat(p.chat.as_str().into());
    s.set_persona_relationship(p.soul.relationship.as_str().into());
    s.set_persona_self_title(p.soul.self_title.as_str().into());
    s.set_persona_backstory(p.soul.backstory.as_str().into());
    s.set_persona_style_notes(p.soul.style_notes.as_str().into());
    s.set_persona_boundaries(p.soul.boundaries.as_str().into());
    s.set_pending_voice_samples(Default::default());
    s.set_persona_identity(p.identity.as_str().into());
    s.set_persona_address(p.address.as_str().into());
    s.set_persona_speech(p.speech.to_string().into());
    s.set_persona_initiative(p.initiative.to_string().into());
    s.set_persona_expression(p.expression.to_string().into());
    s.set_persona_emoji(p.emoji.to_string().into());
    s.set_persona_catchphrase(p.catchphrase.as_str().into());
    s.set_persona_forbidden(p.forbidden.as_str().into());
    s.set_persona_instruction("".into());
    event(s, p, 7);
    s.set_persona_open(true);
}
fn draft(s: &Settings) -> Result<(String, Persona), String> {
    let (id, mut p): (String, Persona) =
        serde_json::from_str(s.get_persona_draft().as_str()).map_err(|_| "请重新打开人格编辑")?;
    let number =
        |v: slint::SharedString| v.trim().parse::<u8>().map_err(|_| "请输入 0 到 100 的整数");
    p.name = s.get_persona_name().trim().to_owned();
    p.chat = s.get_persona_chat().to_string();
    p.soul.relationship = s.get_persona_relationship().trim().to_owned();
    p.soul.self_title = s.get_persona_self_title().trim().to_owned();
    p.soul.backstory = s.get_persona_backstory().trim().to_owned();
    p.soul.style_notes = s.get_persona_style_notes().trim().to_owned();
    p.soul.boundaries = s.get_persona_boundaries().trim().to_owned();
    p.identity = s.get_persona_identity().to_string();
    p.address = s.get_persona_address().to_string();
    p.speech = number(s.get_persona_speech())?;
    p.initiative = number(s.get_persona_initiative())?;
    p.expression = number(s.get_persona_expression())?;
    p.emoji = number(s.get_persona_emoji())?;
    p.catchphrase = s.get_persona_catchphrase().to_string();
    p.forbidden = s.get_persona_forbidden().to_string();
    let key = EVENTS[s.get_persona_event() as usize];
    let mut rule = Rule {
        face: lumi_core::persona::Face::OPTIONS
            .get((s.get_persona_face() - 1) as usize)
            .copied(),
        suppress_gesture: s.get_persona_still(),
        lines: s
            .get_persona_lines()
            .split('|')
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(String::from)
            .collect(),
        ..Default::default()
    };
    if !s.get_persona_probability().trim().is_empty() {
        rule.probability = Some(number(s.get_persona_probability())?);
    }
    if !s.get_persona_cooldown().trim().is_empty() {
        rule.cooldown = Some(
            s.get_persona_cooldown()
                .trim()
                .parse()
                .map_err(|_| "冷却请输入整数秒")?,
        );
    }
    if rule == Rule::default() {
        p.events.remove(key);
    } else {
        p.events.insert(key.into(), rule);
    }
    if !p.valid() {
        return Err("检查名称、百分比、冷却和台词长度或禁用词".into());
    }
    Ok((id, p))
}
fn parse(raw: &str) -> Result<Persona, String> {
    if raw.len() > 131072 {
        return Err("人格文件超过 128 KiB".into());
    }
    let p: Persona = serde_json::from_str(raw.trim_start_matches('\u{feff}'))
        .map_err(|_| "无法解析 v1 人格 JSON")?;
    if !p.valid() {
        return Err("人格版本、参数或台词无效".into());
    }
    Ok(p)
}
// 人格分析与场景台词使用结构化输出。仅官方渠道附加专有参数，避免兼容接口拒绝请求。
fn structured_payload(url: &str, model: &str, system: &str, data: &str) -> serde_json::Value {
    let mut body = serde_json::json!({
        "model":model,"temperature":0.25,"max_tokens":4096,
        "messages":[{"role":"system","content":system},{"role":"user","content":data}]
    });
    let url = url.trim().trim_end_matches('/');
    let base = url.strip_suffix("/chat/completions").unwrap_or(url);
    if matches!(
        base,
        "https://api.deepseek.com" | "https://api.deepseek.com/v1"
    ) {
        body["response_format"] = serde_json::json!({"type":"json_object"});
        if model.starts_with("deepseek-v4") {
            body["thinking"] = serde_json::json!({"type":"disabled"});
        }
    }
    body
}

// 仅使用最终答案，绝不以推理内容代替结果，也不在错误中回显服务响应和聊天原文。
fn structured_answer(raw: &str) -> Result<String, String> {
    let response: serde_json::Value =
        serde_json::from_str(raw).map_err(|_| "AI 服务返回的响应无法解析，请检查接口地址和代理")?;
    let choice = &response["choices"][0];
    match choice["finish_reason"].as_str() {
        Some("length") => {
            return Err("模型达到输出上限，结果被截断。请缩短样本或改用非推理模型".into());
        }
        Some("content_filter") => return Err("模型未通过内容过滤，请检查样本后再试".into()),
        _ => {}
    }
    let msg = &choice["message"];
    if msg["refusal"].as_str().is_some_and(|v| !v.is_empty()) {
        return Err("模型拒绝了本次请求，请检查样本后再试".into());
    }
    let text = match &msg["content"] {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(parts) => parts
            .iter()
            .filter(|v| v["type"] == "text" || v["type"] == "output_text")
            .filter_map(|v| v["text"].as_str())
            .collect::<String>(),
        v if v.is_object() => v.to_string(),
        serde_json::Value::Null if choice.is_object() => String::new(),
        _ => return Err("接口缺少聊天回答，请检查模型是否兼容 Chat Completions".into()),
    };
    if text.trim().is_empty() {
        if msg["reasoning_content"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
        {
            return Err("模型只返回了推理内容，没有最终答案。请切换非推理模型后重试".into());
        }
        return Err("模型返回了空白答案，请重试或切换人格模型".into());
    }
    let answer = text
        .rsplit_once("</think>")
        .map_or(text.as_str(), |(_, tail)| tail);
    let obj = crate::bubble_ai_tools::parse_json_object(answer).ok_or_else(|| {
        let incomplete = answer.find('{').is_some_and(|start| {
            serde_json::from_str::<serde_json::Value>(&answer[start..]).is_err_and(|e| e.is_eof())
        });
        if incomplete {
            "模型返回的 JSON 不完整，请重试或切换人格模型"
        } else {
            "模型回答未包含有效的 JSON 对象，请重试或切换人格模型"
        }
    })?;
    Ok(obj.to_string())
}

fn request_structured(
    kind: lumi_core::ai_usage::UsageKind,
    url: &str,
    key: &str,
    model: &str,
    system: &str,
    data: &str,
) -> Result<String, String> {
    let estimated = lumi_core::chat_context::estimate_cost(system)
        + lumi_core::chat_context::estimate_cost(data);
    let reservation = lumi_core::ai_usage::global().reserve(kind, estimated, 4096)?;
    let body = structured_payload(url, model, system, data).to_string();
    let raw =
        lumi_core::ai::winhttp_request(url, "/chat/completions", key, Some(body.as_bytes()), 60000)
            .map_err(|e| match e.split('：').next() {
                Some("HTTP 401" | "HTTP 403") => "人格 AI 鉴权失败，请检查密钥和模型权限",
                Some("HTTP 429") => "人格 AI 请求受限，请检查额度或稍后重试",
                Some("HTTP 400") => "模型拒绝了请求参数，请检查渠道及模型设置",
                _ => "人格 AI 请求失败，请检查服务配置和网络",
            })?;
    if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw) {
        reservation.commit(
            parsed["usage"]["prompt_tokens"].as_u64(),
            parsed["usage"]["completion_tokens"].as_u64(),
        );
    } else {
        reservation.commit(None, None);
    }
    structured_answer(&raw)
}

fn generate(ai: &BubbleAi, text: &str) -> Result<Persona, String> {
    let selected = ai.for_task(lumi_core::config::AiTask::Persona)?;
    let (url, model, key) = crate::bubble_ai_tools::validate_credentials(&selected)?;
    let sample = serde_json::to_string(&presets()["lumi"]).map_err(|e| e.to_string())?;
    let system = format!(
        "仅输出一个合法 JSON 人格包。严格沿用下列字段、事件名和类型。改写名称、人设、台词和参数，百分比0到100，每句最多22字，禁用词不得出现在台词中，不要输出代码围栏或隐私数据。示例 {sample}"
    );
    let raw = request_structured(
        lumi_core::ai_usage::UsageKind::ImportAnalysis,
        &url,
        &key,
        &model,
        &system,
        text,
    )?;
    parse(&raw)
}
// 每次试聊独立请求，不携带导入样本和之前的试聊消息。
#[path = "persona_trial.rs"]
pub(super) mod trial;
fn new_id() -> String {
    format!(
        "custom-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    )
}
fn export(p: &Persona) -> Result<String, String> {
    let dir = std::path::Path::new("config/personas/exports");
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("{}.json", new_id()));
    let bytes = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    let mut f = std::fs::File::create_new(&path).map_err(|e| e.to_string())?;
    f.write_all(&bytes).map_err(|e| e.to_string())?;
    Ok(format!("已导出到 {}", dir.display()))
}
impl Controller {
    pub(super) fn bind_persona(self: &Rc<Self>, ui: &SettingsCenter) {
        let s = ui.global::<Settings>();
        chat::bind(ui, self);
        s.set_persona_events(model(LABELS.iter().map(|v| (*v).into()).collect()));
        let ctl = Rc::downgrade(self);
        let weak = ui.as_weak();
        let share_ctl = ctl.clone();
        let share_ui = weak.clone();
        s.on_share_persona_changed(move |on| {
            if let (Some(ctl), Some(ui)) = (share_ctl.upgrade(), share_ui.upgrade()) {
                ctl.apply(&ui, Change::SharePersonaBinding(on));
            }
        });
        let session = trial::bind(ui);
        s.on_persona_action(move |action, index| {
            let (Some(ctl), Some(ui)) = (ctl.upgrade(), weak.upgrade()) else {
                return;
            };
            if action.as_str() == "review-trial" {
                trial::review(&ui, &session);
                return;
            }
            if matches!(action.as_str(), "trial" | "stop-trial") {
                trial::action(&ctl, &ui, &session, action == "stop-trial");
                return;
            }
            if let Err(msg) = ctl.persona_action(&ui, action.as_str(), index as usize) {
                if ui.global::<Settings>().get_persona_open() { ui.global::<Settings>().set_form_error(msg.as_str().into()); }
                ctl.status(&ui, &msg);
            }
        });
    }
    fn persona_action(
        self: &Rc<Self>,
        ui: &SettingsCenter,
        action: &str,
        index: usize,
    ) -> Result<(), String> {
        let s = ui.global::<Settings>();
        if s.get_persona_busy() || s.get_history_open() {
            return Ok(());
        }
        if action != "delete" {
            s.set_persona_confirm(false);
        }
        let mut library = self.state.borrow().file.config.personas().clone();
        let lib = &mut library;
        let mut selected = lib.current().unwrap_or(&presets()["lumi"]).clone();
        match action {
            "calibrate" => return trial::calibrate(&s,index),
            "request-close" => {
                // 切换场景时会重写局部草稿，始终与已保存的人格比较。
                let unchanged = draft(&s).is_ok_and(|(id, value)| lib.custom.get(&id) == Some(&value));
                if unchanged {
                    s.set_form_error(Default::default());
                    s.invoke_reset_trial();
                    trial::clear_calibration(&s);
                    s.set_persona_open(false);
                } else {
                    s.set_unsaved_message("人格草稿尚未保存，是否保存并启用？".into());
                    s.set_unsaved_open(true);
                }
                return Ok(());
            }
            "close" => {
                s.set_form_error(Default::default());
                s.invoke_reset_trial();
                trial::clear_calibration(&s);
                s.set_persona_open(false);
                return Ok(());
            }
            "select" => lib.active = ids(lib).get(index).ok_or("人格已变更")?.clone(),
            "reset" => lib.active.clear(),
            "new" | "copy" | "edit" => {
                if action == "new" {
                    selected = presets()["lumi"].clone();
                    selected.name = "新人格".into();
                    selected.events.clear();
                }
                let existing = action == "edit" && lib.custom.contains_key(&lib.active);
                if action == "copy" || action == "edit" && !existing {
                    selected.name =
                        format!("{}副本", selected.name.chars().take(22).collect::<String>());
                }
                show(&s, &selected, if existing { &lib.active } else { "" });
                return Ok(());
            }
            "delete" => {
                if !s.get_persona_confirm() {
                    s.set_persona_confirm(true);
                    return Ok(());
                }
                lib.custom.remove(&lib.active);
                lib.active.clear();
                s.set_persona_confirm(false);
            }
            "save" => {
                let (mut id, p) = draft(&s)?;
                if id.is_empty() {
                    if lib.custom.len() >= 64 {
                        return Err("最多保存 64 个自定义人格".into());
                    }
                    id = new_id();
                }
                let pending_raw = s.get_pending_voice_samples().to_string();
                if !pending_raw.trim().is_empty()
                    && let Ok(pairs) = serde_json::from_str::<Vec<(String, String)>>(&pending_raw)
                    && !pairs.is_empty()
                {
                    let root = lumi_core::config::AppConfig::data_dir();
                    if let Ok(mut vault) = crate::chat_memory::Vault::read(&root, &id) {
                        if vault.merge_voice_samples(&pairs) > 0 {
                            let _ = vault.write(&root);
                        }
                    }
                }
                s.set_pending_voice_samples(Default::default());
                lib.custom.insert(id.clone(), p);
                lib.active = id;
            }
            "event" | "preview" => {
                let (id, mut p) = draft(&s)?;
                if action == "event" {
                    s.set_persona_draft(
                        serde_json::to_string(&(id, &p))
                            .map_err(|e| e.to_string())?
                            .into(),
                    );
                    event(&s, &p, index);
                    return Ok(());
                }
                let key = EVENTS[s.get_persona_event() as usize];
                p.events.entry(key.into()).or_default().probability = Some(100);
                let mut engine = BubbleCopyEngine::with_seed(
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as u64
                        | 1,
                );
                engine
                    .load_pack_json(include_str!("../../../../assets/bubble_copy_l1.json"))
                    .map_err(|e| e.to_string())?;
                let slots = BubbleSlots {
                    streak_min: Some(120),
                    cpu_pct: Some(98),
                    fullscreen_min: Some(90),
                    local_minute: match key {
                        "time_meal" => 720,
                        "time_late_night" => 60,
                        "time_off_work" => 1080,
                        _ => 600,
                    },
                    style: self.state.borrow().file.config.island.companion_style(),
                    detail: None,
                };
                let intent = BubbleIntent::Custom {
                    domain: key.into(),
                    fallback: String::new(),
                };
                let text = engine
                    .decide(&intent, &slots, None, Some(&p), false)
                    .ok_or("该情境没有匹配的台词")?;
                if let Some(preview) = self.island_preview.borrow_mut().as_mut() {
                    preview.preview_persona(key, &p, &text);
                }
                s.set_persona_sample(text.into());
                return Ok(());
            }
            "import" | "ai" | "export" => {
                let text = s.get_persona_instruction().to_string();
                if action == "ai" && (text.trim().is_empty() || text.len() > 4000) {
                    return Err("请填写简短的人格描述".into());
                }
                // 只有显式生成才读取渠道，导入导出线程不接触用户凭据。
                let next = (action == "ai")
                    .then(|| self.state.borrow().file.config.island.bubble_ai.clone());
                let action = action.to_string();
                let weak = ui.as_weak();
                s.set_persona_busy(true);
                std::thread::spawn(move || {
                    let result = (|| -> Result<Option<Persona>, String> {
                        match action.as_str() {
                            "import" => {
                                let Some(path) = native::pick_json_named("导入人格 JSON")
                                else {
                                    return Ok(None);
                                };
                                let mut raw = String::new();
                                std::fs::File::open(path)
                                    .map_err(|e| e.to_string())?
                                    .take(131073)
                                    .read_to_string(&mut raw)
                                    .map_err(|e| e.to_string())?;
                                parse(&raw).map(Some)
                            }
                            "ai" => {
                                generate(next.as_ref().ok_or("模型配置不可用")?, &text).map(Some)
                            }
                            _ => export(&selected).map(|_| None),
                        }
                    })();
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            let s = ui.global::<Settings>();
                            s.set_persona_busy(false);
                            match result {
                                Ok(Some(p)) => show(&s, &p, ""),
                                Ok(None) if action == "export" => s.invoke_notify_status(
                                    "已导出到 config/personas/exports".into(),
                                ),
                                Ok(None) => {}
                                Err(e) => s.invoke_notify_status(e.into()),
                            }
                        }
                    });
                });
                return Ok(());
            }
            _ => return Err("未知人格操作".into()),
        }
        if action == "save" {
            self.submit_form(ui, Change::Personas(library), super::forms::Form::Persona);
        } else {
            self.apply(ui, Change::Personas(library));
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) fn test_editor(ui: &SettingsCenter) {
    let s = ui.global::<Settings>();
    let lib = Library::default();
    sync(ui, &lib);
    assert_eq!(s.get_persona_names().row_count(), 6);
    show(&s, &presets()["midnight"], "");
    s.set_persona_lines("你好呀|摸摸".into());
    let (_, p) = draft(&s).unwrap();
    assert_eq!(p.events["pet_head"].lines.len(), 2);
    assert_eq!(parse(&serde_json::to_string(&p).unwrap()).unwrap(), p);
    s.set_persona_probability("101".into());
    assert!(draft(&s).is_err());
}
