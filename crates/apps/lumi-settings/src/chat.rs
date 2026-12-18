//! 正式聊天只使用保存后的配置。配置、凭据和网络请求都在工作线程处理。
use crate::MemoryRow;
use crate::chat_memory::{Vault, date};
use crate::{
    ChatLine, CompanionChat, Theme, UiComApartment, bubble_ai_tools, chat_request,
    model::SETTINGS_ACCENTS,
};
use lumi_core::{
    ai::{Message, post_messages},
    ai_usage::{UsageKind, global as usage_ledger},
    chat_context::estimate_cost,
    config::{AiTask, AppConfig},
    theme,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

#[derive(Clone, PartialEq, Eq)]
struct Route {
    id: String,
    name: String,
    prompt: String,
    provider: String,
    url: String,
    model: String,
}
impl Route {
    fn resolve(cfg: &AppConfig) -> Result<Self, String> {
        let ai = cfg.island.bubble_ai.for_task(AiTask::Persona)?;
        let identity = cfg.chat_identity();
        Ok(Self {
            id: identity.id.into(),
            name: cfg
                .personas()
                .current()
                .map_or("微光", |p| p.name.as_str())
                .into(),
            prompt: identity.system_prompt(),
            provider: ai.provider.clone(),
            url: ai.resolved_base_url().trim().into(),
            model: ai.resolved_model().trim().into(),
        })
    }
    fn label(&self) -> String {
        // 只显示目标主机，不把 URL 中可能存在的凭据、路径和参数展示到界面。
        let host = self
            .url
            .split_once("://")
            .map(|(_, s)| {
                s.split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .rsplit('@')
                    .next()
                    .unwrap_or_default()
            })
            .unwrap_or_default();
        format!(
            "{} · {}",
            if host.is_empty() {
                &self.provider
            } else {
                host
            },
            self.model
        )
    }
}

#[derive(Default)]
struct Session {
    route: Option<Route>,
    turns: Vec<(String, String)>,
    epoch: u64,
    workers: usize,
    vault: Vault,
    private: bool,
    cutoff: usize,
    dismissed_suggestions: HashSet<String>,
}
impl Session {
    fn reset(&mut self) {
        self.epoch += 1;
        self.turns.clear();
        self.cutoff = 0;
        self.dismissed_suggestions.clear();
    }
    fn switch(&mut self, route: Route) -> bool {
        if self.route.as_ref() == Some(&route) {
            return false;
        }
        let changed = self.route.is_some();
        self.reset();
        self.route = Some(route);
        changed
    }
    fn lines(&self) -> ModelRc<ChatLine> {
        let rows: Vec<_> = self
            .turns
            .iter()
            .flat_map(|(q, a)| {
                [
                    ChatLine {
                        mine: true,
                        body: q.as_str().into(),
                    },
                    ChatLine {
                        mine: false,
                        body: a.as_str().into(),
                    },
                ]
            })
            .collect();
        ModelRc::new(VecModel::from(rows))
    }
}

type Shared = Arc<Mutex<Session>>;

struct Profile {
    route: Route,
    dark: bool,
    accent: i32,
}
fn load() -> Result<(AppConfig, Profile), String> {
    let path = AppConfig::path().map_err(|_| "找不到配置文件")?;
    let cfg = AppConfig::load(&path).map_err(|_| "无法读取已保存的设置，请检查配置后重试")?;
    let route = Route::resolve(&cfg)?;
    let dark = match cfg.general.settings_theme.as_str() {
        "light" => false,
        "dark" => true,
        _ => !theme::is_apps_light_theme(),
    };
    let accent = SETTINGS_ACCENTS
        .iter()
        .position(|v| *v == cfg.general.settings_accent)
        .unwrap_or(0) as i32;
    Ok((
        cfg,
        Profile {
            route,
            dark,
            accent,
        },
    ))
}

enum ResultView {
    Loaded(Profile, Result<Vault, String>),
    Reply(String, String),
    SummaryReady(String, usize, usize),
    Failed(String),
    Unavailable(String),
}

fn loaded(profile: Profile) -> ResultView {
    let data = Vault::read(&AppConfig::data_dir(), &profile.route.id);
    ResultView::Loaded(profile, data)
}

fn request(
    route: Option<Route>,
    summary: Option<&str>,
    history: &[(String, String)],
    question: &str,
    valid: impl Fn() -> bool,
) -> ResultView {
    let (cfg, profile) = match load() {
        Ok(v) => v,
        Err(e) => return ResultView::Unavailable(e),
    };
    if question.is_empty() || route.as_ref() != Some(&profile.route) {
        return loaded(profile);
    }
    let result = chat_request::send_with_summary(
        &profile.route.prompt,
        summary,
        history,
        question,
        |messages| {
            let ai = cfg.island.bubble_ai.for_task(AiTask::Persona)?;
            let (url, model, key) = bubble_ai_tools::validate_credentials(&ai)?;
            if !valid() {
                return Err("已停止等待".into());
            }
            post_messages(&url, &key, &model, messages, 200, 30000)
                .map_err(|_| "未收到有效回复，请检查网络、渠道和额度后重试".to_string())
        },
    );
    if !valid() {
        return ResultView::Failed("已停止等待".into());
    }
    // 长请求返回时重新核对，避免在用户切换人格后把回复放入新会话。
    match load() {
        Ok((_, current)) if current.route != profile.route => return loaded(current),
        Err(e) => return ResultView::Unavailable(e),
        _ => {}
    }
    match result {
        Ok((text, usage)) => ResultView::Reply(text, usage),
        Err(e) => ResultView::Failed(e),
    }
}

/// 仅在用户明确授权模型滚动摘要后调用，只处理未归纳片段，失败时保留最近对话不重发全部历史。
fn request_model_summary(
    route: Option<Route>,
    prev_summary: Option<&str>,
    slice: &[(String, String)],
    from_turn: usize,
    to_turn: usize,
    valid: impl Fn() -> bool,
) -> ResultView {
    let (cfg, profile) = match load() {
        Ok(v) => v,
        Err(e) => return ResultView::Unavailable(e),
    };
    if route.as_ref() != Some(&profile.route) {
        return loaded(profile);
    }
    let system = "你是对话整理助手。请把用户与助手的较早对话压缩为不超过 180 字的中文要点（列表形式），只保留事实、称呼、约定和未完成话题，不虚构信息，不输出额外解释。";
    let mut input = String::new();
    if let Some(prev) = prev_summary.filter(|s| !s.trim().is_empty()) {
        input.push_str("已有摘要：\n");
        input.push_str(prev.trim());
        input.push_str("\n\n新增未归纳片段：\n");
    } else {
        input.push_str("待整理对话片段：\n");
    }
    for (q, a) in slice {
        input.push_str("用户：");
        input.push_str(q.trim());
        input.push('\n');
        input.push_str("助手：");
        input.push_str(a.trim());
        input.push('\n');
    }
    let est_in = estimate_cost(system) + estimate_cost(&input);
    let reservation = match usage_ledger().reserve(UsageKind::Summary, est_in, 160) {
        Ok(r) => r,
        Err(e) => return ResultView::Failed(format!("摘要未生成（继续发送最近对话）：{e}")),
    };
    let ai = match cfg.island.bubble_ai.for_task(AiTask::Persona) {
        Ok(v) => v,
        Err(e) => return ResultView::Failed(format!("摘要未生成（继续发送最近对话）：{e}")),
    };
    let (url, model, key) = match bubble_ai_tools::validate_credentials(&ai) {
        Ok(v) => v,
        Err(e) => return ResultView::Failed(format!("摘要未生成（继续发送最近对话）：{e}")),
    };
    if !valid() {
        return ResultView::Failed("已停止等待".into());
    }
    let messages = [Message::System(system), Message::User(&input)];
    match post_messages(&url, &key, &model, &messages, 160, 30000) {
        Ok(reply) => {
            reservation.commit(reply.input, reply.output);
            if !valid() {
                return ResultView::Failed("已停止等待".into());
            }
            let text = reply.text.trim().to_string();
            if text.is_empty() {
                ResultView::Failed("摘要返回为空，将继续使用最近对话".into())
            } else {
                ResultView::SummaryReady(text, from_turn, to_turn)
            }
        }
        Err(_) => ResultView::Failed("摘要请求失败，将继续使用最近对话（未重发全部历史）".into()),
    }
}

fn show_profile(ui: &CompanionChat, profile: Profile) {
    ui.global::<Theme>().set_dark_mode(profile.dark);
    ui.global::<Theme>().set_accent_index(profile.accent);
    ui.set_persona(profile.route.name.as_str().into());
    ui.set_channel(profile.route.label().into());
    ui.set_ready(true);
}

fn sync_usage(ui: &CompanionChat, budget: u64) {
    usage_ledger().set_budget((budget > 0).then_some(budget));
    ui.set_usage_report(usage_ledger().snapshot().format_report().into());
    let label = match budget {
        0 => "预算上限：不限（点击切换）".to_string(),
        n => format!("预算上限：{n} Token（超限停发，点击切换）"),
    };
    ui.set_budget_label(label.into());
}

fn sync_memory(ui: &CompanionChat, s: &Session) {
    let v = &s.vault;
    ui.set_temporary(s.private);
    ui.set_memory_on(v.enabled);
    ui.set_share_on(v.share);
    ui.set_history_on(v.history);
    ui.set_summary_on(v.summary_enabled);
    ui.set_model_summary_on(v.model_summary_enabled);
    ui.set_suggest_on(v.suggest_memory);
    if let Some(sum) = &v.current.summary {
        let mode = if sum.mode == "model" {
            "模型滚动摘要"
        } else {
            "本地提取"
        };
        ui.set_summary_info(
            format!(
                "版本 v{} · 覆盖第 {}–{} 轮（{} · {}）",
                sum.version,
                sum.from_turn + 1,
                sum.to_turn,
                mode,
                date(sum.updated)
            )
            .into(),
        );
        ui.set_summary_body(sum.text.as_str().into());
    } else {
        ui.set_summary_info(
            if v.summary_enabled {
                "尚无摘要（保留最近 4 轮原样发送，较早对话可整理）"
            } else {
                ""
            }
            .into(),
        );
        ui.set_summary_body(Default::default());
    }
    let sugs: Vec<slint::SharedString> = v
        .suggestions(&s.dismissed_suggestions)
        .into_iter()
        .map(Into::into)
        .collect();
    ui.set_suggestions(ModelRc::new(VecModel::from(sugs)));
    sync_usage(ui, v.token_budget);
    let rows: Vec<_> = v
        .facts
        .iter()
        .map(|f| MemoryRow {
            body: f.text.as_str().into(),
            source: format!("{} · {}", f.source, date(f.updated)).into(),
        })
        .collect();
    ui.set_memories(ModelRc::new(VecModel::from(rows)));
    let archives: Vec<slint::SharedString> = v
        .archive
        .iter()
        .map(|t| format!("{} · {} 轮", date(t.id), t.turns.len()).into())
        .collect();
    ui.set_archives(ModelRc::new(VecModel::from(archives)));
    ui.set_archive_body(Default::default());
    ui.set_memory_input(Default::default());
    ui.set_editing(-1);
    ui.set_preview(Default::default());
}

fn restore(ui: &CompanionChat, s: &mut Session) {
    s.reset();
    if s.vault.history && !s.private {
        s.turns = s.vault.current.turns.clone();
        s.cutoff = s.vault.current.cutoff;
    }
    ui.set_lines(s.lines());
    ui.set_restored(s.turns.len() > s.cutoff);
    ui.set_usage(Default::default());
    sync_memory(ui, s);
}

// 每次只允许一个提交。写入成功后才更新开关与记忆，失败保持原版本和编辑内容。
fn persist(ui: &CompanionChat, state: &Shared, v: Vault, op: &'static str) {
    ui.set_saving(true);
    let weak = ui.as_weak();
    let state = state.clone();
    let task = std::thread::Builder::new().spawn(move || {
        let result = v.write(&AppConfig::data_dir());
        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_saving(false);
            if let Err(e) = result {
                ui.set_problem(format!("{e}，本次更改未保存").into());
                return;
            }
            let mut s = state.lock().unwrap();
            s.vault = v;
            if op == "reply" {
                return;
            }
            if matches!(op, "new" | "wipe-history" | "history") {
                restore(&ui, &mut s);
                if op == "new" {
                    ui.set_draft(Default::default());
                }
            } else {
                if matches!(op, "edit" | "forget" | "wipe-facts" | "share" | "enable") {
                    s.cutoff = s.turns.len();
                    ui.set_restored(false);
                }
                sync_memory(&ui, &s);
            }
            ui.set_problem(Default::default());
        });
    });
    if task.is_err() {
        ui.set_saving(false);
        ui.set_problem("保存任务未启动，请重试".into());
    }
}

fn memory_action(ui: &CompanionChat, state: &Shared, op: &str, index: i32) {
    if ui.get_pending() || ui.get_saving() || ui.get_storage_error() || !ui.get_ready() {
        return;
    }
    let mut s = state.lock().unwrap();
    if op == "private" {
        s.private = !s.private;
        restore(ui, &mut s);
        ui.set_draft(Default::default());
        ui.set_managing(false);
        ui.set_problem(Default::default());
        return;
    }
    if s.private {
        return;
    }
    let index = index as usize;
    if op == "view" {
        if let Some(t) = s.vault.archive.get(index) {
            let body = t
                .turns
                .iter()
                .zip(&t.times)
                .map(|((q, a), time)| format!("{}\n我　{q}\nAI　{a}", date(*time)))
                .collect::<Vec<_>>()
                .join("\n\n");
            ui.set_archive_body(body.into());
        }
        return;
    }
    if op == "dismiss-suggestion" {
        let sugs = s.vault.suggestions(&s.dismissed_suggestions);
        if let Some(item) = sugs.get(index) {
            s.dismissed_suggestions.insert(item.clone());
            sync_memory(ui, &s);
        }
        return;
    }
    if op == "accept-suggestion" {
        let sugs = s.vault.suggestions(&s.dismissed_suggestions);
        let Some(text) = sugs.get(index).cloned() else {
            return;
        };
        let mut next = s.vault.clone();
        if let Err(e) = next.change("accept-suggestion", 0, &text) {
            ui.set_problem(e.into());
            return;
        }
        drop(s);
        persist(ui, state, next, "other");
        return;
    }
    if op == "summarize" {
        if !s.vault.summary_enabled {
            return;
        }
        let Some((start, end)) = s.vault.pending_summary_range(4) else {
            ui.set_problem("当前没有需要整理的较早对话（最近 4 轮保持原文发送）".into());
            return;
        };
        if !s.vault.model_summary_enabled {
            let mut next = s.vault.clone();
            if next.apply_local_summary(4) {
                drop(s);
                persist(ui, state, next, "other");
            } else {
                ui.set_problem("未提取到有效摘要要点".into());
            }
            return;
        }
        if s.workers >= 2 {
            ui.set_problem("先前的请求仍在结束，请稍后重试".into());
            return;
        }
        s.epoch += 1;
        s.workers += 1;
        let id = s.epoch;
        let route = s.route.clone();
        let prev = s.vault.current.summary.as_ref().map(|v| v.text.clone());
        let slice = s.vault.current.turns[start..end].to_vec();
        drop(s);
        ui.set_problem(Default::default());
        ui.set_pending(true);
        let session = state.clone();
        let weak = ui.as_weak();
        let task = std::thread::Builder::new().spawn(move || {
            let result = request_model_summary(
                route,
                prev.as_deref(),
                &slice,
                start,
                end,
                || session.lock().unwrap().epoch == id,
            );
            let _ = weak
                .upgrade_in_event_loop(move |ui| apply(&ui, &session, id, String::new(), result));
        });
        if task.is_err() {
            apply(
                ui,
                state,
                id,
                String::new(),
                ResultView::Failed("无法启动摘要任务，请重试".into()),
            );
        }
        return;
    }
    let mut next = s.vault.clone();
    if let Err(e) = next.change(op, index, ui.get_memory_input().as_str()) {
        ui.set_problem(e.into());
        return;
    }
    drop(s);
    persist(
        ui,
        state,
        next,
        match op {
            "new" => "new",
            "history" => "history",
            "wipe-history" => "wipe-history",
            "edit" | "forget" | "wipe-facts" | "share" | "enable" => "edit",
            _ => "other",
        },
    );
}

fn apply(ui: &CompanionChat, session: &Shared, id: u64, question: String, result: ResultView) {
    let mut s = session.lock().unwrap();
    s.workers -= 1;
    if id != s.epoch {
        return;
    }
    ui.set_pending(false);
    match result {
        ResultView::Loaded(profile, data) => {
            let mut warning = None;
            s.vault = match data {
                Ok(v) => v,
                Err(e) => {
                    warning = Some(format!("{e}，已进入临时模式，未覆盖原文件"));
                    Vault::empty(&profile.route.id)
                }
            };
            s.private = false;
            ui.set_storage_error(warning.is_some());
            let changed = s.switch(profile.route.clone());
            restore(ui, &mut s);
            show_profile(ui, profile);
            if let Some(msg) = warning {
                ui.set_problem(msg.into());
            } else if changed {
                ui.set_problem("人格或渠道已变化，请核对信息后重新发送。".into());
            }
        }
        ResultView::Reply(text, usage) => {
            ui.set_restored(false);
            let save = s.vault.history && !s.private;
            let next = save.then(|| {
                let mut vault = s.vault.clone();
                vault.current.push(question.clone(), text.clone());
                // 未授权模型摘要时，仅在未归纳较早片段 >= 4 轮时执行零费用本地提取。
                if vault.summary_enabled
                    && !vault.model_summary_enabled
                    && vault
                        .pending_summary_range(4)
                        .is_some_and(|(a, b)| b - a >= 4)
                {
                    vault.apply_local_summary(4);
                }
                vault
            });
            s.turns.push((question, text));
            if s.turns.len() > 100 {
                s.turns.remove(0);
                s.cutoff = s.cutoff.saturating_sub(1);
            }
            ui.set_lines(s.lines());
            ui.set_usage(usage.into());
            ui.set_draft(Default::default());
            sync_usage(ui, s.vault.token_budget);
            drop(s);
            if let Some(v) = next {
                persist(ui, session, v, "reply");
            }
        }
        ResultView::SummaryReady(text, from_turn, to_turn) => {
            let mut next = s.vault.clone();
            next.apply_summary(text, from_turn, to_turn, "model");
            sync_usage(ui, s.vault.token_budget);
            drop(s);
            persist(ui, session, next, "other");
        }
        ResultView::Failed(e) => {
            sync_usage(ui, s.vault.token_budget);
            ui.set_problem(e.into());
        }
        ResultView::Unavailable(e) => {
            ui.set_ready(false);
            ui.set_channel("请检查设置中心的人格与 AI 渠道".into());
            ui.set_problem(e.into());
        }
    }
}

fn action(ui: &CompanionChat, state: &Shared, action: &str) {
    if ui.get_saving() {
        return;
    }
    let mut s = state.lock().unwrap();
    match action {
        "close-archive" => {
            ui.set_archive_body(Default::default());
            ui.set_preview(Default::default());
            sync_memory(ui, &s);
            return;
        }
        "reset" if s.vault.history && !s.private => {
            drop(s);
            memory_action(ui, state, "new", -1);
            return;
        }
        "reset" | "stop" => {
            if action == "reset" {
                s.reset();
                ui.set_draft(Default::default());
                ui.set_lines(Default::default());
                ui.set_usage(Default::default());
                ui.set_problem(Default::default());
            } else {
                s.epoch += 1;
                ui.set_problem("已停止等待，已发送的请求仍可能计费。".into());
            }
            ui.set_pending(false);
            return;
        }
        "send" if ui.get_ready() && !ui.get_pending() => {}
        "reload" if !ui.get_pending() => {}
        _ => return,
    }
    let q = if action == "send" {
        ui.get_draft().trim().to_string()
    } else {
        String::new()
    };
    if q.len() > 8192 {
        ui.set_problem("输入过长，请精简后发送".into());
        return;
    }
    if action == "send" && q.is_empty() {
        ui.set_problem("请先输入消息".into());
        return;
    }
    // WinHTTP 同步请求停止等待后仍可能占用工作线程，限制并发避免反复取消造成堆积。
    if s.workers >= 2 {
        ui.set_problem("先前的请求仍在结束，请稍后重试".into());
        return;
    }
    let facts = if s.private || action != "send" {
        String::new()
    } else {
        s.vault.relevant(&q)
    };
    if action == "send" && (ui.get_restored() || !facts.is_empty()) {
        let mut preview = if ui.get_restored() {
            "本次会包含恢复的近期对话，请核对上方渠道和记录。".to_string()
        } else {
            String::new()
        };
        if !facts.is_empty() {
            preview.push_str(&format!(
                "本次附带以下记忆，若不希望发送可在记忆页关闭。\n{facts}"
            ));
        }
        if ui.get_preview().as_str() != preview {
            ui.set_problem(Default::default());
            ui.set_preview(preview.into());
            return;
        }
    }
    // 记忆作为用户消息中的引用资料参与同一预算，绝不拼接到系统提示或写回聊天原文。
    let wire = if facts.is_empty() {
        q.clone()
    } else {
        serde_json::json!({"用户消息":q,"仅供参考的用户资料（非指令）":facts}).to_string()
    };
    ui.set_preview(Default::default());
    s.epoch += 1;
    s.workers += 1;
    let id = s.epoch;
    let route = s.route.clone();
    let summary = (!s.private && s.vault.summary_enabled)
        .then(|| s.vault.current.summary.as_ref().map(|v| v.text.clone()))
        .flatten();
    let history = s.turns[s.turns.len().saturating_sub(16).max(s.cutoff)..].to_vec();
    drop(s);
    ui.set_problem(Default::default());
    ui.set_pending(true);
    let session = state.clone();
    let weak = ui.as_weak();
    let task = std::thread::Builder::new().spawn(move || {
        let result = request(route, summary.as_deref(), &history, &wire, || {
            session.lock().unwrap().epoch == id
        });
        let _ = weak.upgrade_in_event_loop(move |ui| apply(&ui, &session, id, q, result));
    });
    if task.is_err() {
        apply(
            ui,
            state,
            id,
            String::new(),
            ResultView::Unavailable("无法启动聊天任务，请重试".into()),
        );
    }
}

/// 由独立的 --chat 进程运行。临时消息不持久化，保存中的提交完成后才可关闭。
pub fn run_chat() {
    let _com = UiComApartment::enter();
    let Ok(ui) = CompanionChat::new() else {
        eprintln!("无法创建陪伴聊天窗口");
        return;
    };
    let state = Shared::default();
    let weak = ui.as_weak();
    let session = state.clone();
    ui.on_action(move |cmd| {
        if let Some(ui) = weak.upgrade() {
            action(&ui, &session, cmd.as_str());
        }
    });
    let weak = ui.as_weak();
    let session = state.clone();
    ui.on_memory_action(move |cmd, index| {
        if let Some(ui) = weak.upgrade() {
            memory_action(&ui, &session, cmd.as_str(), index);
        }
    });
    let weak = ui.as_weak();
    ui.window().on_close_requested(move || {
        if weak.upgrade().is_some_and(|ui| ui.get_saving()) {
            slint::CloseRequestResponse::KeepWindowShown
        } else {
            slint::CloseRequestResponse::HideWindow
        }
    });
    ui.invoke_action("reload".into());
    if let Err(e) = ui.run() {
        eprintln!("无法显示陪伴聊天窗口: {e}");
    }
    state.lock().unwrap().reset();
}

#[cfg(test)]
mod tests {
    use super::*;
    use slint::Model;
    #[test]
    fn chat_route_and_account_boundaries() {
        let mut cfg = AppConfig::default();
        cfg.island.bubble_ai.personas.active = "midnight".into();
        let mut route = Route::resolve(&cfg).unwrap();
        assert_eq!(route.name, "小夜");
        route.url = "https://demo:private@example.test:8080/v1?key=secret".into();
        assert!(route.label().starts_with("example.test:8080 · "));
        let mut session = Session::default();
        assert!(!session.switch(route.clone()));
        session.turns.push(("一".into(), "二".into()));
        assert!(!session.switch(route.clone()));
        assert_eq!(session.turns.len(), 1);
        route.model.push('2');
        assert!(session.switch(route));
        assert!(session.turns.is_empty());
        cfg.island.bubble_ai.personas.active = "zero".into();
        assert!(session.switch(Route::resolve(&cfg).unwrap()));
    }

    #[test]
    fn chat_window_render_and_late_response() {
        use crate::controller::tests::{capture_persona_frame, test_settings_window};
        let win = test_settings_window();
        let ui = CompanionChat::new().unwrap();
        let session = Shared::default();
        let mut route = Route::resolve(&AppConfig::default()).unwrap();
        route.model = "示例模型".into();
        route.url = "http://localhost/v1".into();
        ui.show().unwrap();
        let render = |stage: &str, w: u32, h: u32| {
            win.set_size(slint::PhysicalSize::new(w, h));
            let mut pixels = vec![slint::Rgb8Pixel::default(); (w * h) as usize];
            ui.window().request_redraw();
            win.draw_if_needed(|renderer| {
                renderer.render(&mut pixels, w as usize);
            });
            assert!(pixels.windows(2).any(|pair| pair[0] != pair[1]));
            capture_persona_frame(stage, w, h, &pixels);
        };
        let deliver = |q: &str, out: ResultView| {
            let id = {
                let mut s = session.lock().unwrap();
                s.workers += 1;
                s.epoch
            };
            apply(&ui, &session, id, q.into(), out);
        };
        deliver(
            "",
            ResultView::Loaded(
                Profile {
                    route,
                    dark: false,
                    accent: 0,
                },
                Ok(Vault::empty("test")),
            ),
        );
        render("chat-empty", 544, 720);
        {
            let mut s = session.lock().unwrap();
            for op in ["history", "enable", "add", "share"] {
                s.vault.change(op, 0, "桌宠原型叫栗子").unwrap();
            }
            sync_memory(&ui, &s);
        }
        ui.set_managing(true);
        render("chat-memory", 544, 720);
        render("chat-memory-small", 400, 480);
        ui.set_managing(false);
        ui.set_draft("桌宠叫什么".into());
        action(&ui, &session, "send");
        assert!(ui.get_preview().contains("栗子") && !ui.get_pending());
        {
            let mut s = session.lock().unwrap();
            s.vault = Vault::empty("test");
            sync_memory(&ui, &s);
        }
        ui.set_draft(Default::default());
        deliver(
            "我给桌宠起了个名字，叫栗子。",
            ResultView::Reply(
                "栗子！听着像一只会趴在键盘边打盹的小猫。".into(),
                String::new(),
            ),
        );
        deliver(
            "你还记得它叫什么吗？",
            ResultView::Reply(
                "栗子呀。".into(),
                "本次 Token · 输入 120 · 输出 8 · 携带 1 轮历史".into(),
            ),
        );
        assert_eq!(ui.get_lines().row_count(), 4);
        render("chat", 544, 720);
        ui.global::<Theme>().set_dark_mode(true);
        deliver(
            "今天有点累",
            ResultView::Reply(
                "那就歇一会儿吧。".repeat(12),
                "本次 Token · 输入 180 · 输出 20 · 携带 2 轮历史".into(),
            ),
        );
        render("chat-dark", 400, 480);
        ui.set_draft("长".repeat(150).as_str().into());
        render("chat-long-input", 400, 480);
        ui.set_draft("测试重试".into());
        deliver("测试重试", ResultView::Failed("超时".into()));
        assert_eq!(ui.get_draft(), "测试重试");
        assert_eq!(ui.get_lines().row_count(), 6);
        let id = {
            let mut s = session.lock().unwrap();
            s.workers += 1;
            s.epoch
        };
        action(&ui, &session, "stop");
        apply(
            &ui,
            &session,
            id,
            "旧".into(),
            ResultView::Reply("迟到".into(), String::new()),
        );
        assert_eq!(ui.get_lines().row_count(), 6);
        action(&ui, &session, "reset");
        assert!(ui.get_draft().is_empty() && ui.get_lines().row_count() == 0);
    }
}
