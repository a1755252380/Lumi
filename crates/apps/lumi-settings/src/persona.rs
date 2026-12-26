//! 人格编辑草稿独立于保存配置。导入与远程生成只产生草稿。
use super::*;
use crate::{PersonaCardItem, PersonaEventPreview};
#[path = "persona_chat.rs"]
mod chat;
pub(crate) use chat::recall;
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

// 确认期间列表可能重新排序，不能仅凭卡片位置删除。
fn delete_custom(lib: &mut Library, id: &str, confirmed: &str) -> Result<(), String> {
    if id.is_empty() || id != confirmed || presets().contains_key(id) {
        return Err("人格已变更或不可删除，请重新打开详情".into());
    }
    if lib.custom.remove(id).is_none() {
        return Err("人格已变更或不可删除，请重新打开详情".into());
    }
    if lib.active == id {
        lib.active.clear();
    }
    Ok(())
}

fn ids(lib: &Library) -> Vec<String> {
    // 自定义人格默认排在最前，随后是内置预设，最后是系统默认。
    lib.custom
        .keys()
        .cloned()
        .chain(PRESETS.iter().map(|v| v.to_string()))
        .chain(std::iter::once(String::new()))
        .collect()
}
/// 生成六维雷达图 SVG 多边形路径（顶点顺序：话量、主动、表现力、共情、幽默、Emoji）。
fn radar_svg_path(values: [u8; 6], cx: f32, cy: f32, radius: f32) -> String {
    let mut out = String::new();
    for (i, val) in values.into_iter().enumerate() {
        let ratio = (val.clamp(4, 100) as f32) / 100.0;
        let angle = (-90.0_f32 + 60.0 * i as f32).to_radians();
        let x = cx + angle.cos() * radius * ratio;
        let y = cy + angle.sin() * radius * ratio;
        let cmd = if i == 0 { 'M' } else { 'L' };
        out.push_str(&format!("{cmd} {x:.1} {y:.1} "));
    }
    out.push('Z');
    out
}

/// 仅用于 UI 六维图展示的推导维度（共情、幽默），不修改已保存的人格配置结构。
fn display_extra_axes(id: &str, p: &Persona) -> (u8, u8) {
    match id {
        "lumi" => return (74, 48),
        "midnight" => return (62, 70),
        "pudding" => return (92, 42),
        "zero" => return (34, 15),
        "bean" => return (68, 94),
        _ => {}
    }
    let text = format!(
        "{} {} {} {}",
        p.identity, p.chat, p.soul.style_notes, p.soul.boundaries
    );
    let has_any = |words: &[&str]| words.iter().any(|w| text.contains(w));
    let mut empathy = (p.speech as i32 + p.expression as i32) / 2;
    if has_any(&["温柔", "安慰", "倾听", "鼓励", "共情", "贴心", "细腻", "关心", "认真"]) {
        empathy += 18;
    }
    if has_any(&["克制", "极简", "冷静", "直陈", "效率"]) {
        empathy -= 16;
    }
    let mut humor = (p.expression as i32 + p.emoji as i32 + p.initiative as i32) / 3;
    if has_any(&["幽默", "接梗", "吐槽", "玩笑", "活泼", "段子", "搞笑", "轻松"]) {
        humor += 22;
    }
    if has_any(&["克制", "极简", "严肃", "安静"]) {
        humor -= 16;
    }
    (empathy.clamp(5, 100) as u8, humor.clamp(5, 100) as u8)
}

fn persona_accent(id: &str, kind: i32) -> (slint::Color, slint::Color) {
    let rgb = match (kind, id) {
        (0, _) => (22, 163, 74),
        (3, _) => (217, 119, 6),
        (1, "lumi") => (77, 144, 254),
        (1, "midnight") => (99, 102, 241),
        (1, "pudding") => (217, 119, 6),
        (1, "zero") => (100, 116, 139),
        (1, "bean") => (219, 39, 119),
        _ => (124, 58, 237),
    };
    (
        slint::Color::from_rgb_u8(rgb.0, rgb.1, rgb.2),
        slint::Color::from_argb_u8(36, rgb.0, rgb.1, rgb.2),
    )
}

fn build_incomplete_card(
    index: usize,
    task: &chat::import_cache::CachedImportTask,
) -> PersonaCardItem {
    let (accent, accent_bg) = persona_accent(&task.id, 3);
    let avatar = task
        .name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "导".into());
    let total = task.total_steps.max(1);
    let pct = ((task.done_steps.min(total) * 100) / total) as i32;
    let has_error = !task.last_error.trim().is_empty();
    let stage_text = if has_error && !task.failed_stage.is_empty() {
        format!("卡在{}", task.failed_stage)
    } else if !task.failed_stage.is_empty() {
        task.failed_stage.clone()
    } else if task.phase == "scenes" {
        format!("台词 {} / {}", task.done_steps, total)
    } else {
        format!("已暂停 · {}/{} 步", task.done_steps, total)
    };
    let error_short: String = if has_error {
        task.last_error
            .split('。')
            .next()
            .unwrap_or_default()
            .chars()
            .take(32)
            .collect()
    } else {
        String::new()
    };
    let summary = if task.phase == "scenes" {
        if task.done_steps >= total {
            format!("已生成 {}/{} 场景 · 点击继续保存", task.done_steps, total)
        } else {
            format!("已生成 {}/{} 场景 · 点击继续", task.done_steps, total)
        }
    } else {
        format!("已完成 {}/{} 步 · 点击继续", task.done_steps, total)
    };
    PersonaCardItem {
        index: index as i32,
        persona_id: Default::default(),
        task_id: task.id.as_str().into(),
        name: task.name.as_str().into(),
        avatar: avatar.into(),
        kind: 3,
        source_label: "未完成".into(),
        identity: summary.into(),
        relationship: Default::default(),
        address: Default::default(),
        self_title: Default::default(),
        catchphrase: Default::default(),
        forbidden: Default::default(),
        chat: Default::default(),
        style_notes: Default::default(),
        boundaries: Default::default(),
        backstory: Default::default(),
        events_count: task.done_steps as i32,
        progress_pct: pct,
        stage_text: stage_text.into(),
        error_short: error_short.into(),
        updated_label: task.updated_label.as_str().into(),
        accent,
        accent_bg,
        speech: 0,
        initiative: 0,
        expression: 0,
        empathy: 0,
        humor: 0,
        emoji: 0,
        radar_path: Default::default(),
        radar_detail_path: Default::default(),
        events: model(Vec::new()),
    }
}

fn build_card_item(index: usize, id: &str, p: Option<&Persona>, is_custom: bool) -> PersonaCardItem {
    let Some(p) = p else {
        let (accent, accent_bg) = persona_accent(id, 0);
        return PersonaCardItem {
            index: index as i32,
            persona_id: id.into(),
            task_id: Default::default(),
            name: "跟随原有风格".into(),
            avatar: "默".into(),
            kind: 0,
            source_label: "系统默认".into(),
            identity: "保留 Lumi 原生互动节奏、默认语气和场景台词。".into(),
            relationship: "系统默认".into(),
            address: "跟随各模块".into(),
            self_title: "跟随各模块".into(),
            catchphrase: "—".into(),
            forbidden: "—".into(),
            chat: "按系统默认风格回复。".into(),
            style_notes: "无额外断句、标点或语气词约束。".into(),
            boundaries: "遵循 Lumi 默认安全与陪伴边界。".into(),
            backstory: "无额外背景设定。开启后所有气泡与陪伴聊天均沿用默认提示词。".into(),
            events_count: 0,
            progress_pct: 0,
            stage_text: Default::default(),
            error_short: Default::default(),
            updated_label: Default::default(),
            accent,
            accent_bg,
            speech: 0,
            initiative: 0,
            expression: 0,
            empathy: 0,
            humor: 0,
            emoji: 0,
            radar_path: Default::default(),
            radar_detail_path: Default::default(),
            events: model(Vec::new()),
        };
    };
    let kind = if is_custom { 2 } else { 1 };
    let (accent, accent_bg) = persona_accent(id, kind);
    let (empathy, humor) = display_extra_axes(id, p);
    let values = [p.speech, p.initiative, p.expression, empathy, humor, p.emoji];
    let avatar = p
        .name
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_else(|| "人".into());
    let events: Vec<PersonaEventPreview> = EVENTS
        .iter()
        .enumerate()
        .filter_map(|(i, key)| {
            let rule = p.events.get(*key)?;
            let line = rule.lines.first()?;
            Some(PersonaEventPreview {
                label: LABELS.get(i).copied().unwrap_or(key).into(),
                line: line.as_str().into(),
            })
        })
        .take(12)
        .collect();
    PersonaCardItem {
        index: index as i32,
        persona_id: id.into(),
        task_id: Default::default(),
        name: p.name.as_str().into(),
        avatar: avatar.into(),
        kind,
        source_label: if is_custom { "自定义" } else { "内置预设" }.into(),
        identity: p.identity.as_str().into(),
        relationship: if p.soul.relationship.trim().is_empty() {
            if is_custom { "未填写" } else { "内置伙伴" }
        } else {
            p.soul.relationship.as_str()
        }
        .into(),
        address: if p.address.trim().is_empty() {
            "未指定"
        } else {
            p.address.as_str()
        }
        .into(),
        self_title: if p.soul.self_title.trim().is_empty() {
            "我"
        } else {
            p.soul.self_title.as_str()
        }
        .into(),
        catchphrase: if p.catchphrase.trim().is_empty() {
            "—"
        } else {
            p.catchphrase.as_str()
        }
        .into(),
        forbidden: if p.forbidden.trim().is_empty() {
            "—"
        } else {
            p.forbidden.as_str()
        }
        .into(),
        chat: if p.chat.trim().is_empty() {
            "未填写额外对话习惯。"
        } else {
            p.chat.as_str()
        }
        .into(),
        style_notes: if p.soul.style_notes.trim().is_empty() {
            "未填写额外微习惯。"
        } else {
            p.soul.style_notes.as_str()
        }
        .into(),
        boundaries: if p.soul.boundaries.trim().is_empty() {
            "遵循 Lumi 默认陪伴与安全边界。"
        } else {
            p.soul.boundaries.as_str()
        }
        .into(),
        backstory: if p.soul.backstory.trim().is_empty() {
            "暂无共同背景描述。"
        } else {
            p.soul.backstory.as_str()
        }
        .into(),
        events_count: p.events.len() as i32,
        progress_pct: 0,
        stage_text: Default::default(),
        error_short: Default::default(),
        updated_label: Default::default(),
        accent,
        accent_bg,
        speech: p.speech as i32,
        initiative: p.initiative as i32,
        expression: p.expression as i32,
        empathy: empathy as i32,
        humor: humor as i32,
        emoji: p.emoji as i32,
        radar_path: radar_svg_path(values, 64.0, 64.0, 38.0).into(),
        radar_detail_path: radar_svg_path(values, 110.0, 110.0, 66.0).into(),
        events: model(events),
    }
}

fn sync_visible(s: &Settings, filter: i32) {
    let cards = s.get_persona_cards();
    let indices: Vec<i32> = (0..cards.row_count())
        .filter_map(|i| {
            let item = cards.row_data(i)?;
            let matched = match filter {
                1 => item.kind == 1,
                2 => item.kind == 2,
                3 => item.kind == 0,
                4 => item.kind == 3,
                _ => true,
            };
            matched.then_some(item.index)
        })
        .collect();
    sync_vec_model(s.get_persona_visible_indices(), indices, |v| {
        s.set_persona_visible_indices(v)
    });
}

pub(super) fn sync(ui: &SettingsCenter, lib: &Library) {
    let s = ui.global::<Settings>();
    let incomplete = chat::import_cache::load_all();
    let offset = incomplete.len();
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
    let mut cards: Vec<PersonaCardItem> = incomplete
        .iter()
        .enumerate()
        .map(|(i, task)| build_incomplete_card(i, task))
        .collect();
    cards.extend(keys.iter().enumerate().map(|(i, id)| {
        let custom = lib.custom.get(id);
        let item = custom.or_else(|| presets().get(id));
        build_card_item(offset + i, id, item, custom.is_some())
    }));
    let active_pos = keys
        .iter()
        .position(|id| *id == lib.active)
        .map(|p| offset + p)
        .unwrap_or_else(|| offset + keys.len().saturating_sub(1));
    sync_vec_model(s.get_persona_names(), names, |v| s.set_persona_names(v));
    s.set_persona_incomplete_count(offset as i32);
    s.set_persona_cards(model(cards));
    s.set_persona_index(active_pos as i32);
    let detail_max = (offset + keys.len()).saturating_sub(1) as i32;
    if s.get_persona_detail_index() > detail_max {
        s.set_persona_detail_index(offset as i32);
        s.set_persona_detail_open(false);
    }
    sync_visible(&s, s.get_persona_filter());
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
    s.set_history_memory(false);
    s.set_form_error(Default::default());
    s.set_history_task_id("".into());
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
fn request_structured(
    kind: lumi_core::ai_usage::UsageKind,
    service: &lumi_core::ai::AiService,
    system: &str,
    data: &str,
) -> Result<String, String> {
    let options = lumi_core::ai::AiOptions::new(kind, 4096, 60000).temperature(0.25);
    service.generate_json(system, data, options).map(|v| v.to_string())
}

fn generate(ai: &BubbleAi, text: &str) -> Result<Persona, String> {
    let selected = ai.for_task(lumi_core::config::AiTask::Persona)?;
    let service = lumi_core::ai::AiService::from_selected(&selected)?;
    let sample = serde_json::to_string(&presets()["lumi"]).map_err(|e| e.to_string())?;
    let system = format!(
        "仅输出一个合法 JSON 人格包。严格沿用下列字段、事件名和类型。改写名称、人设、台词和参数，百分比0到100，每句最多22字，禁用词不得出现在台词中，不要输出代码围栏或隐私数据。示例 {sample}"
    );
    let raw = request_structured(
        lumi_core::ai_usage::UsageKind::ImportAnalysis,
        &service,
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
        if action != "delete" && action != "delete-at" {
            s.set_persona_confirm(false);
            s.set_persona_delete_id(Default::default());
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
                    s.set_history_task_id("".into());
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
                if s.get_history_memory() {
                    s.set_history_memory(false);
                    s.invoke_pa_action("drop-source".into(), 0);
                }
                s.set_form_error(Default::default());
                s.set_history_task_id("".into());
                s.invoke_reset_trial();
                trial::clear_calibration(&s);
                s.set_persona_open(false);
                return Ok(());
            }
            "filter" => {
                let next = index as i32;
                s.set_persona_filter(next);
                sync_visible(&s, next);
                return Ok(());
            }
            "detail-open" => {
                let cards = s.get_persona_cards();
                if let Some(item) = cards.row_data(index)
                    && item.kind != 3
                {
                    s.set_persona_detail_index(index as i32);
                    s.set_persona_detail_tab(0);
                    s.set_persona_detail_open(true);
                }
                return Ok(());
            }
            "detail-close" => {
                s.set_persona_detail_open(false);
                return Ok(());
            }
            "edit-at" | "copy-at" => {
                let target_id = s
                    .get_persona_cards()
                    .row_data(index)
                    .filter(|c| c.kind != 3)
                    .map(|c| c.persona_id.to_string())
                    .ok_or("人格已变更")?;
                let existing = action == "edit-at" && lib.custom.contains_key(&target_id);
                let mut target = lib
                    .custom
                    .get(&target_id)
                    .or_else(|| presets().get(&target_id))
                    .unwrap_or(&presets()["lumi"])
                    .clone();
                if action == "copy-at" || !existing {
                    target.name =
                        format!("{}副本", target.name.chars().take(22).collect::<String>());
                }
                s.set_persona_detail_open(false);
                show(&s, &target, if existing { &target_id } else { "" });
                return Ok(());
            }
            "export-at" => {
                let target_id = s
                    .get_persona_cards()
                    .row_data(index)
                    .filter(|c| c.kind != 3)
                    .map(|c| c.persona_id.to_string())
                    .ok_or("人格已变更")?;
                let target = lib
                    .custom
                    .get(&target_id)
                    .or_else(|| presets().get(&target_id))
                    .ok_or("系统默认不可导出")?
                    .clone();
                let weak = ui.as_weak();
                s.set_persona_busy(true);
                std::thread::spawn(move || {
                    let result = export(&target);
                    let _ = slint::invoke_from_event_loop(move || {
                        if let Some(ui) = weak.upgrade() {
                            let s = ui.global::<Settings>();
                            s.set_persona_busy(false);
                            match result {
                                Ok(_) => s.invoke_notify_status(
                                    "已导出到 config/personas/exports".into(),
                                ),
                                Err(e) => s.invoke_notify_status(e.into()),
                            }
                        }
                    });
                });
                return Ok(());
            }
            "request-delete" | "delete-at" => {
                let pending = s.get_persona_delete_id();
                s.set_persona_delete_id(Default::default());
                if !s.get_persona_detail_open() || s.get_persona_detail_index() != index as i32 {
                    return Err("请重新打开人格详情".into());
                }
                let target_id = s
                    .get_persona_cards()
                    .row_data(index)
                    .filter(|c| c.kind != 3)
                    .map(|c| c.persona_id.to_string())
                    .ok_or("人格已变更")?;
                if action == "request-delete" {
                    if !lib.custom.contains_key(&target_id) || presets().contains_key(&target_id) {
                        return Err("内置预设不可删除".into());
                    }
                    s.set_persona_delete_id(target_id.into());
                    return Ok(());
                }
                delete_custom(lib, &target_id, pending.as_str())?;
                if lib.custom.is_empty() && s.get_persona_filter() == 2 {
                    s.set_persona_filter(0);
                }
                s.set_persona_detail_open(false);
            }
            "select" => {
                let target_id = s
                    .get_persona_cards()
                    .row_data(index)
                    .filter(|c| c.kind != 3)
                    .map(|c| c.persona_id.to_string())
                    .ok_or("人格已变更")?;
                lib.active = target_id;
            }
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
                let id = lib.active.clone();
                delete_custom(lib, &id, &id)?;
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
                    if let Ok(mut vault) = crate::chat_memory::Vault::read(&root, &id)
                        && vault.merge_voice_samples(&pairs) > 0 {
                            let _ = vault.write(&root);
                        }
                }
                s.set_pending_voice_samples(Default::default());
                let cached_tid = s.get_history_task_id().to_string();
                if !cached_tid.is_empty() {
                    chat::import_cache::remove(&cached_tid);
                    s.set_history_task_id(Default::default());
                }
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

#[test]
fn persona_delete_only_confirmed_custom() {
    let mut lib = Library::default();
    for id in ["a", "b"] {
        lib.custom.insert(id.into(), presets()["lumi"].clone());
    }
    lib.active = "a".into();
    let original = lib.clone();
    for id in ids(&Library::default()) {
        assert!(delete_custom(&mut lib, &id, &id).is_err());
    }
    assert!(delete_custom(&mut lib, "b", "a").is_err());
    assert_eq!(lib, original);
    delete_custom(&mut lib, "b", "b").unwrap();
    assert_eq!(lib.active, "a");
    assert!(delete_custom(&mut lib, "b", "b").is_err());
    delete_custom(&mut lib, "a", "a").unwrap();
    assert_eq!(lib, Library::default());
}

#[test]
fn persona_detail_actions_render() {
    let window = super::tests::test_settings_window();
    let ui = SettingsCenter::new().unwrap();
    let s = ui.global::<Settings>();
    s.set_page(14);
    let mut lib = Library::default();
    let mut custom = presets()["lumi"].clone();
    custom.name = "小雨".into();
    lib.custom.insert("custom-test".into(), custom);
    let (w, h) = (1050, 820);
    window.set_size(slint::PhysicalSize::new(w, h));
    ui.show().unwrap();
    for (label, active, detail, pending) in [
        ("builtin", "lumi", "lumi", ""),
        ("custom", "lumi", "custom-test", ""),
        ("current", "custom-test", "custom-test", ""),
        ("confirm", "custom-test", "custom-test", "custom-test"),
    ] {
        lib.active = active.into();
        sync(&ui, &lib);
        let index = ids(&lib).iter().position(|id| id == detail).unwrap();
        s.set_persona_detail_index(index as i32);
        s.set_persona_detail_open(true);
        s.set_persona_delete_id(pending.into());
        let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
        // 首帧只启动弹窗淡入，推进动画后再检查弹窗覆盖区域。
        slint::platform::update_timers_and_animations();
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut pixels, w as usize);
        });
        std::thread::sleep(std::time::Duration::from_millis(350));
        slint::platform::update_timers_and_animations();
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut pixels, w as usize);
        });
        super::tests::capture_persona_frame(label, w, h, &pixels);
        let scrim = pixels[20 * w as usize + 300];
        assert!(scrim.r < 200 && scrim.g < 200 && scrim.b < 200, "{label}");
    }
}
