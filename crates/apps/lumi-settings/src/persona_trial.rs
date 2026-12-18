//! 试聊仅属于当前编辑器。后台线程只读请求快照，不能直接提交会话。
use super::*;
use lumi_core::{ai::post_messages, persona::Channel};
use std::sync::{Arc, Mutex};

use crate::chat_request::send;
#[cfg(test)]
use lumi_core::ai::ChatReply;

type Turns = Vec<(String, String)>;
pub(super) type Shared = Arc<Mutex<Session>>;
#[derive(Default)]
pub(super) struct Session {
    draft: Option<(String, Persona)>,
    history: Turns,
    generation: u64,
    pending: bool,
    workers: u8,
}
impl Session {
    fn stop(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = false;
    }
    fn reset(&mut self) {
        self.stop();
        self.draft = None;
        self.history.clear();
    }
    fn begin(&mut self, identity: (String, Persona)) -> Option<u64> {
        if self.pending || self.workers >= 2 {
            return None;
        }
        if self.draft.as_ref() != Some(&identity) {
            self.reset();
            self.draft = Some(identity);
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending = true;
        self.workers += 1;
        Some(self.generation)
    }
    // 停止等待、关闭、重新打开都使旧结果失效，包括同名人格。
    fn finish(&mut self, id: u64) -> bool {
        self.workers -= 1;
        if !self.pending || id != self.generation {
            return false;
        }
        self.pending = false;
        true
    }
    fn append(&mut self, q: String, a: String) {
        self.history.push((q, a));
        if self.history.len() > 16 {
            self.history.remove(0);
        }
    }
}

pub(crate) fn clear_calibration(s: &Settings) {
    s.set_trial_reference(Default::default());
    s.set_calibration_undo(Default::default());
    s.set_calibration_applied(Default::default());
}

// 校准只写入用户明确确认的表达规则。聊天原文、留出样本和模型回复不写入人格或导出文件。
pub(super) fn calibrate(s: &Settings, kind: usize) -> Result<(), String> {
    if s.get_trial_pending() || !s.get_persona_open() {
        return Ok(());
    }
    if kind == 3 {
        if s.get_calibration_applied().is_empty()
            || s.get_persona_chat() != s.get_calibration_applied()
        {
            return Err("对话习惯已手动修改，无法直接撤销，请在说话习惯中核对".into());
        }
        let mut stack: Vec<String> = serde_json::from_str(s.get_calibration_undo().as_str())
            .map_err(|_| "无法读取校准记录")?;
        let previous = stack.pop().ok_or("没有可撤销的校准")?;
        s.set_persona_chat(previous.as_str().into());
        s.set_calibration_applied(if stack.is_empty() {
            Default::default()
        } else {
            previous.into()
        });
        s.set_calibration_undo(
            serde_json::to_string(&stack)
                .map_err(|_| "无法更新校准记录")?
                .into(),
        );
        s.invoke_reset_trial();
        s.set_form_error(Default::default());
        return Ok(());
    }
    if s.get_trial_answer().is_empty() {
        return Err("请先完成一次试聊".into());
    }
    let note = s.get_calibration_note();
    let note = note.trim();
    let prefix = match kind {
        0 => "保留这种表达",
        1 => "避免这种表达，改为",
        2 => "不确定的经历先询问，不声称知道或亲历",
        _ => return Err("未知校准操作".into()),
    };
    if kind != 2 && note.is_empty() {
        return Err("请填写希望保留或调整的表达习惯，例如「先问吃饭了吗」".into());
    }
    let original = s.get_persona_chat();
    let rule = if note.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}：{note}")
    };
    if original.contains(&rule) {
        return Err("当前草稿已有这条规则".into());
    }
    let revised = format!("{}\n{}", original.trim_end(), rule)
        .trim()
        .to_string();
    if revised.len() > 2000 || note.chars().count() > 120 {
        return Err("校准内容过长，请精简对话习惯，单条建议最多 120 字".into());
    }
    let before = format!(
        "我　{}\n回复　{}",
        s.get_trial_question(),
        s.get_trial_answer()
    );
    let q = s.get_trial_question();
    let mut stack: Vec<String> = if s.get_calibration_applied() == original {
        serde_json::from_str(s.get_calibration_undo().as_str()).unwrap_or_default()
    } else {
        Vec::new()
    };
    stack.push(original.to_string());
    s.set_calibration_undo(
        serde_json::to_string(&stack)
            .map_err(|_| "无法记录校准")?
            .into(),
    );
    s.set_calibration_applied(revised.as_str().into());
    s.set_persona_chat(revised.into());
    s.invoke_reset_trial();
    s.set_trial_before(before.into());
    s.set_persona_trial(q);
    s.set_form_error(Default::default());
    Ok(())
}

pub(super) fn review(ui: &SettingsCenter, state: &Shared) {
    let s = ui.global::<Settings>();
    let mut session = state.lock().unwrap();
    if session.draft.is_some() && draft(&s).ok().as_ref() != session.draft.as_ref() {
        session.reset();
        drop(session);
        clear_view(&s);
        s.set_trial_error("人设已修改，将开始新一轮试聊。".into());
    }
}

fn clear_view(s: &Settings) {
    s.set_trial_question(Default::default());
    s.set_trial_answer(Default::default());
    s.set_trial_before(Default::default());
    s.set_calibration_note(Default::default());
    s.set_trial_pending(false);
    s.set_trial_error(Default::default());
    s.set_trial_usage(Default::default());
    s.set_persona_reply(Default::default());
}
pub(super) fn bind(ui: &SettingsCenter) -> Shared {
    let session = Shared::default();
    let state = session.clone();
    let weak = ui.as_weak();
    ui.global::<Settings>().on_reset_trial(move || {
        state.lock().unwrap().reset();
        if let Some(ui) = weak.upgrade() {
            let s = ui.global::<Settings>();
            clear_view(&s);
            s.set_persona_trial(Default::default());
        }
    });
    session
}

pub(super) fn action(ctl: &Controller, ui: &SettingsCenter, state: &Shared, stop: bool) {
    let s = ui.global::<Settings>();
    if !s.get_persona_open() || s.get_persona_busy() || s.get_form_busy() {
        return;
    }
    if stop {
        state.lock().unwrap().stop();
        s.set_trial_pending(false);
        s.set_trial_error("已停止等待，已发出的请求仍可能计费。".into());
        return;
    }
    if s.get_trial_pending() {
        return;
    }
    let identity = match draft(&s) {
        Ok(v) => v,
        Err(e) => {
            s.set_trial_error(e.into());
            return;
        }
    };
    let question = s.get_persona_trial().trim().to_owned();
    if question.is_empty() || question.len() > 8192 {
        s.set_trial_error("请填写简短的试聊消息".into());
        return;
    }
    let system = identity.1.prompt(Channel::Chat);
    let (id, history) = {
        let mut session = state.lock().unwrap();
        let Some(id) = session.begin(identity) else {
            drop(session);
            s.set_trial_error("先前的请求仍在结束，请稍后重试".into());
            return;
        };
        (id, session.history.clone())
    };
    if history.is_empty() {
        s.set_persona_reply(Default::default());
        s.set_trial_usage(Default::default());
    }
    s.set_trial_error(Default::default());
    s.set_trial_pending(true);
    let ai = ctl.state.borrow().file.config.island.bubble_ai.clone();
    let weak = ui.as_weak();
    let session = state.clone();
    let task = std::thread::Builder::new().spawn(move || {
        let result = send(&system, &history, &question, |messages| {
            let selected = ai.for_task(lumi_core::config::AiTask::Persona)?;
            let (url, model, key) = crate::bubble_ai_tools::validate_credentials(&selected)?;
            if session.lock().unwrap().generation != id {
                return Err("已停止等待".into());
            }
            post_messages(&url, &key, &model, messages, 200, 30000)
                .map_err(|_| "试聊失败，请检查人格 AI 服务后重试".to_string())
        });
        let _ = slint::invoke_from_event_loop(move || {
            let Some(ui) = weak.upgrade() else {
                return;
            };
            let s = ui.global::<Settings>();
            let mut session = session.lock().unwrap();
            if !session.finish(id) || !s.get_persona_open() {
                return;
            }
            if draft(&s).ok().as_ref() != session.draft.as_ref() {
                session.reset();
                drop(session);
                clear_view(&s);
                s.set_trial_error("人设已修改，请重新发送".into());
                return;
            }
            let display = result.map(|(answer, usage)| {
                s.set_trial_question(question.as_str().into());
                s.set_trial_answer(answer.as_str().into());
                session.append(question.clone(), answer);
                let transcript = session
                    .history
                    .iter()
                    .rev()
                    .take(4)
                    .map(|(q, a)| format!("我　{q}\n回复　{a}"))
                    .collect::<Vec<_>>()
                    .join("\n\n");
                (transcript, usage)
            });
            drop(session);
            s.set_trial_pending(false);
            match display {
                Ok((text, usage)) => {
                    if s.get_persona_trial().trim() == question {
                        s.set_persona_trial(Default::default());
                    }
                    s.set_persona_reply(text.into());
                    s.set_trial_usage(usage.into());
                }
                Err(e) => s.set_trial_error(e.into()),
            }
        });
    });
    if task.is_err() {
        state.lock().unwrap().finish(id);
        s.set_trial_pending(false);
        s.set_trial_error("无法启动试聊，请稍后重试".into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn persona_trial_editor() {
        use crate::controller::tests::{capture_persona_frame, test_settings_window};
        let window = test_settings_window();
        let ui = SettingsCenter::new().unwrap();
        let session = bind(&ui);
        let s = ui.global::<Settings>();
        show(&s, &presets()["lumi"], "");
        s.set_persona_editor_tab(3);
        let id = session.lock().unwrap().begin(draft(&s).unwrap()).unwrap();
        s.set_persona_trial("还记得吗".into());
        s.set_persona_reply("我　桌宠叫栗子\n回复　记住啦".into());
        s.set_trial_usage("本次 Token · 输入 120 · 输出 13 · 携带 1 轮历史".into());
        ui.show().unwrap();
        window.set_size(slint::PhysicalSize::new(900, 720));
        let mut pixels = vec![slint::Rgb8Pixel::default(); 900 * 720];
        ui.window().request_redraw();
        window.draw_if_needed(|r| {
            r.render(&mut pixels, 900);
        });
        capture_persona_frame("trial", 900, 720, &pixels);
        assert!(pixels.windows(2).any(|v| v[0] != v[1]));
        let original = s.get_persona_chat();
        s.set_trial_question("你好".into());
        s.set_trial_answer("旧回复".into());
        s.set_calibration_note("先问好".into());
        calibrate(&s, 0).unwrap();
        assert!(s.get_trial_before().contains("旧回复"));
        assert!(!s.get_persona_chat().contains("旧回复"));
        assert!(s.get_persona_chat().contains("先问好"));
        s.set_trial_answer("又一次回复".into());
        calibrate(&s, 2).unwrap();
        calibrate(&s, 3).unwrap();
        assert!(s.get_persona_chat().contains("先问好"));
        calibrate(&s, 3).unwrap();
        assert_eq!(original, s.get_persona_chat());
        s.set_persona_name("修改人设".into());
        review(&ui, &session);
        assert!(s.get_persona_reply().is_empty());
        assert!(!session.lock().unwrap().finish(id));
        s.invoke_reset_trial();
        assert!(s.get_persona_trial().is_empty() && s.get_trial_error().is_empty());
    }

    #[test]
    fn persona_trial_isolates_stale_replies() {
        let mut s = Session::default();
        let p = ("a".into(), presets()["lumi"].clone());
        let old = s.begin(p.clone()).unwrap();
        assert!(s.begin(p.clone()).is_none());
        s.reset();
        let new = s.begin(p.clone()).unwrap();
        assert!(!s.finish(old));
        assert!(s.finish(new));
        s.append("栗子".into(), "好".into());
        s.begin(("b".into(), p.1)).unwrap();
        assert!(s.history.is_empty());
    }
    #[test]
    fn persona_trial_fifty_requests() {
        let mut s = Session::default();
        let mut calls = 0;
        for n in 0..50 {
            let q = format!("第{n}轮{}", "阿树".repeat(40));
            let (a, _) = send("小雨", &s.history, &q, |messages| {
                calls += 1;
                if n > 0 {
                    assert!(messages.len() >= 4);
                }
                assert!(messages.len() < 34);
                Ok(ChatReply {
                    text: "栗子".into(),
                    input: None,
                    output: None,
                })
            })
            .unwrap();
            s.append(q, a);
        }
        assert_eq!(calls, 50);
        assert_eq!(s.history.len(), 16);
        assert!(send("小雨", &s.history, &"长".repeat(3000), |_| panic!()).is_err());
        assert!(send("小雨", &s.history, "继续", |_| Err("超时".into())).is_err());
        assert_eq!(s.history.len(), 16);
    }
}
