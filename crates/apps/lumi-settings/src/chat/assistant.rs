//! 只接收用户主动提交的原文。回执不进入模型上下文、历史、归档和摘要。
use super::*;
mod plan;
mod proactive;
mod understand;
mod windows;
use lumi_sdk::{
    pipe::{Pipe, management_name},
    rpc::Message,
};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
#[derive(Default)]
pub(super) struct Local {
    follow: Option<(String, Instant)>,
    channel: Value,
    target: Option<(u64, u64, Instant)>,
    preview: Option<(String, String, Instant)>,
    retry: Option<Value>,
    plan: Option<plan::TwoStepPlan>,
    pref_open: bool,
    tip_minutes: Option<u16>,
}

pub(super) fn sync_ui<H: ChatHost>(ui: &H, s: &Session) {
    let chat = ui.chat();
    if let Some(p) = &s.local.plan {
        chat.set_assistant_plan_open(true);
        chat.set_assistant_plan_phase(p.phase());
        chat.set_assistant_plan_reminder(p.reminder_title.clone().into());
        chat.set_assistant_plan_when(p.reminder_when.clone().into());
        chat.set_assistant_plan_reminder_status(p.reminder_status.label().into());
        chat.set_assistant_plan_todo(p.todo_title.clone().into());
        chat.set_assistant_plan_todo_status(p.todo_status.label().into());
        chat.set_assistant_plan_receipt(p.receipt.clone().into());
        chat.set_assistant_plan_can_undo_reminder(p.can_undo_reminder());
        chat.set_assistant_plan_can_undo_todo(p.can_undo_todo());
    } else {
        chat.set_assistant_plan_open(false);
        chat.set_assistant_plan_phase(0);
        chat.set_assistant_plan_receipt(Default::default());
        chat.set_assistant_plan_can_undo_reminder(false);
        chat.set_assistant_plan_can_undo_todo(false);
    }
    chat.set_assistant_pref_open(s.local.pref_open && !s.private);
    chat.set_assistant_pref_minutes(
        s.vault
            .assistant_focus
            .map(|m| m.to_string())
            .unwrap_or_default()
            .into(),
    );
    chat.set_assistant_pref_basis(proactive::format_basis(&s.vault).into());
    chat.set_assistant_pref_learn(s.vault.assistant_learn);
    chat.set_assistant_pref_suggest(s.vault.assistant_suggest);
    chat.set_assistant_pref_local(s.vault.assistant_local);
    chat.set_assistant_pref_no_plugins(s.vault.assistant_no_plugins);
    let tip = s
        .local
        .tip_minutes
        .filter(|_| !s.private && s.vault.assistant_learn && s.vault.assistant_suggest)
        .map(|m| format!("最近三次都选了 {m} 分钟，设成默认值吗？"))
        .unwrap_or_default();
    chat.set_assistant_tip(tip.into());
}

/// 仅在已打开轻语且非临时聊天、无存储错误时在后台核对环境状态并按日限频展示一次建议。
pub(super) fn refresh_proactive_tip<H: ChatHost>(ui: &H, state: &Shared, s: &Session) {
    if s.private
        || ui.chat().get_storage_error()
        || !s.vault.assistant_learn
        || !s.vault.assistant_suggest
        || s.local.tip_minutes.is_some()
    {
        return;
    }
    let epoch = s.epoch;
    let vault_snapshot = s.vault.clone();
    let weak = ui.as_weak();
    let state = state.clone();
    let _ = std::thread::spawn(move || {
        let focus_enabled = AppConfig::path()
            .ok()
            .and_then(|p| AppConfig::load(&p).ok())
            .map(|c| c.widgets.focus_enabled)
            .unwrap_or(true);
        let env = proactive::detect_environment(focus_enabled);
        let today = chrono::Local::now().date_naive();
        let Some(minutes) = proactive::pending_tip_minutes(&vault_snapshot, false, env, today)
        else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let mut s = state.lock().unwrap();
            if s.epoch != epoch || s.private || ui.chat().get_storage_error() {
                return;
            }
            if !s.vault.assistant_learn || !s.vault.assistant_suggest {
                return;
            }
            s.local.tip_minutes = Some(minutes);
            let mut next = s.vault.clone();
            proactive::mark_tip_shown(&mut next, today);
            sync_ui(&ui, &s);
            drop(s);
            persist(&ui, &state, next, "assistant-tip-shown");
        });
    });
}

pub(super) fn handle_plan_submit<H: ChatHost>(
    ui: &H,
    state: &Shared,
    s: &mut Session,
    reminder_title: &str,
    reminder_when: &str,
    todo_title: &str,
) {
    if s.private {
        ui.chat().set_problem("临时聊天不能创建提醒或待办。".into());
        return;
    }
    let Some(mut draft) = s.local.plan.clone() else {
        return;
    };
    if let Err(msg) = draft.validate_and_update(reminder_title, reminder_when, todo_title) {
        ui.chat().set_problem(msg.into());
        return;
    }
    ui.chat().set_problem(Default::default());
    ui.chat().set_pending(true);
    let epoch = s.epoch;
    let weak = ui.as_weak();
    let state = state.clone();
    s.local.plan = Some(draft.clone());
    sync_ui(ui, s);
    let _ = std::thread::spawn(move || {
        plan::execute_plan_with(&mut draft, exchange);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let mut s = state.lock().unwrap();
            if s.epoch != epoch {
                return;
            }
            ui.chat().set_pending(false);
            s.local.plan = Some(draft);
            sync_ui(&ui, &s);
        });
    });
}

pub(super) fn handle_plan_action<H: ChatHost>(ui: &H, state: &Shared, s: &mut Session, op: &str) {
    match op {
        "cancel" => {
            s.local.plan = None;
            ui.chat().set_problem(Default::default());
            sync_ui(ui, s);
        }
        "undo-reminder" | "undo-todo" => {
            let Some(mut draft) = s.local.plan.clone() else {
                return;
            };
            let is_reminder = op == "undo-reminder";
            ui.chat().set_problem(Default::default());
            ui.chat().set_pending(true);
            let epoch = s.epoch;
            let weak = ui.as_weak();
            let state = state.clone();
            let _ = std::thread::spawn(move || {
                if is_reminder {
                    plan::undo_reminder_with(&mut draft, exchange);
                } else {
                    plan::undo_todo_with(&mut draft, exchange);
                }
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    let mut s = state.lock().unwrap();
                    if s.epoch != epoch {
                        return;
                    }
                    ui.chat().set_pending(false);
                    s.local.plan = Some(draft);
                    sync_ui(&ui, &s);
                });
            });
        }
        _ => {}
    }
}

pub(super) fn handle_pref_save<H: ChatHost>(
    ui: &H,
    state: &Shared,
    s: &mut Session,
    minutes_text: &str,
) {
    if s.private || ui.chat().get_storage_error() {
        ui.chat().set_problem("当前资料库不可用".into());
        return;
    }
    let trimmed = minutes_text.trim();
    let mut next = s.vault.clone();
    if trimmed.is_empty() {
        next.assistant_focus = None;
    } else {
        let Ok(n) = trimmed.parse::<u16>() else {
            ui.chat().set_problem("默认专注时长为 1 至 240 分钟".into());
            return;
        };
        if !(1..=240).contains(&n) {
            ui.chat().set_problem("默认专注时长为 1 至 240 分钟".into());
            return;
        }
        next.assistant_focus = Some(n);
    }
    ui.chat().set_problem(Default::default());
    persist(ui, state, next, "assistant-pref");
}

pub(super) fn handle_pref_action<H: ChatHost>(ui: &H, state: &Shared, s: &mut Session, op: &str) {
    match op {
        "open" => {
            if s.private {
                ui.chat().set_problem("临时聊天不会保存偏好或记忆。".into());
                return;
            }
            s.local.pref_open = true;
            sync_ui(ui, s);
        }
        "close" => {
            s.local.pref_open = false;
            sync_ui(ui, s);
        }
        "toggle-learn" | "toggle-suggest" | "toggle-local" | "toggle-plugins" | "clear" => {
            if s.private || ui.chat().get_storage_error() {
                ui.chat().set_problem("当前资料库不可用".into());
                return;
            }
            let mut next = s.vault.clone();
            let key = match op {
                "toggle-learn" => {
                    if next.assistant_learn {
                        "关闭习惯建议"
                    } else {
                        "开启习惯建议"
                    }
                }
                "toggle-suggest" => {
                    if next.assistant_suggest {
                        "关闭主动建议"
                    } else {
                        "开启主动建议"
                    }
                }
                "toggle-local" => {
                    if next.assistant_local {
                        "允许询问AI"
                    } else {
                        "仅本机处理"
                    }
                }
                "toggle-plugins" => {
                    if next.assistant_no_plugins {
                        "允许打开插件"
                    } else {
                        "禁止打开插件"
                    }
                }
                _ => "清除专注偏好",
            };
            if let Err(e) = preference(&mut next, key) {
                ui.chat().set_problem(e.into());
                return;
            }
            if matches!(op, "toggle-learn" | "toggle-suggest" | "clear") {
                s.local.tip_minutes = None;
            }
            ui.chat().set_problem(Default::default());
            persist(ui, state, next, "assistant-pref");
        }
        _ => {}
    }
}

pub(super) fn handle_tip_action<H: ChatHost>(ui: &H, state: &Shared, s: &mut Session, op: &str) {
    let Some(minutes) = s.local.tip_minutes.take() else {
        return;
    };
    if s.private || ui.chat().get_storage_error() {
        sync_ui(ui, s);
        return;
    }
    let mut next = s.vault.clone();
    let today = chrono::Local::now().date_naive();
    match op {
        "adopt" => {
            next.assistant_focus = Some(minutes);
            sync_ui(ui, s);
            persist(ui, state, next, "assistant-pref");
        }
        "reject" => {
            proactive::mark_tip_rejected(&mut next, today);
            sync_ui(ui, s);
            persist(ui, state, next, "assistant-tip-rejected");
        }
        _ => sync_ui(ui, s),
    }
}
fn local(q: &str) -> bool {
    if q.starts_with("AI解析 ") || q.starts_with("自动专注 ") || q.starts_with("关联待办 ")
    {
        return true;
    }
    let s = q.replace(' ', "");
    if s.contains(['\n', '\r', '“', '”', '‘', '’', '?', '？']) {
        return false;
    }
    [
        "记住",
        "记一下",
        "帮我记一下",
        "查看备忘",
        "查找备忘",
        "删除备忘",
        "忘记",
        "更正记忆",
        "计时",
        "专注",
        "再加",
        "改成",
        "改期",
        "从现在开始计",
        "组件",
        "倒数日 ",
        "完成待办",
        "重开待办",
        "#",
        "提醒我",
        "删除任务",
    ]
    .iter()
    .any(|x| q.starts_with(x))
        || s.ends_with("后再叫我")
        || s.starts_with('把') && s.ends_with("加到待办")
        || s.contains("提醒我")
            && s.starts_with(|c: char| "一二三四五六七八九十两今明后周每工0123456789".contains(c))
        || s.starts_with("每天") && s.contains('点')
        || matches!(
            q,
            "任务与提醒"
                | "操作记录"
                | "查看提醒"
                | "查看计时"
                | "暂停全部自动化"
                | "恢复自动化"
                | "允许计时"
                | "禁止计时"
                | "还剩多久"
                | "暂停"
                | "继续"
                | "恢复"
                | "取消"
                | "取消计时"
                | "把它停了"
                | "结束专注"
                | "完成"
                | "跳过本次"
                | "放岛上"
                | "移出岛"
                | "查看待办"
                | "查看设置"
                | "切换深色"
                | "切换浅色"
                | "跟随系统"
                | "开启Dock"
                | "关闭Dock"
                | "开启灵动岛"
                | "关闭灵动岛"
                | "撤销设置"
                | "确认执行"
        )
}
// 模型仅能建议白名单内的参数，执行必须经过本地确认，不能接受任意工具名或命令。
fn proposal(result: &Value) -> Result<Value, String> {
    if result.get("action").is_some_and(|v| !v.is_string()) {
        return Err("无法识别建议类型".into());
    }
    let action = result["action"].as_str().ok_or("缺少动作")?;
    // 每种动作独立校验，避免把互斥时间或模型猜测的任务编号静默丢弃。
    let allowed: &[&str] = match action {
        "todo" => &["title"],
        "calendar" => &["when", "title"],
        "remind" => &["seconds", "title"],
        "focus" => &["seconds", "hide_weather"],
        "extend" => &["seconds"],
        _ => return Err("无法识别建议类型".into()),
    };
    if result.as_object().is_none_or(|o| {
        o.keys()
            .any(|k| k != "action" && !allowed.contains(&k.as_str()))
    }) || result.get("hide_weather").is_some_and(|x| !x.is_boolean())
    {
        return Err("建议参数冲突或类型无效，请重新说明".into());
    }
    if action == "todo" {
        let title = validated_title(result)?;
        return Ok(
            json!({"text":format!("要把「{title}」添加到桌面主待办吗？"),"confirm":true,"proposal":format!("把{title}加到待办")}),
        );
    }
    if action == "calendar" {
        let title = validated_title(result)?;
        let when = result["when"].as_str().ok_or("请说明提醒日期和时间")?;
        let date = chrono::NaiveDateTime::parse_from_str(when, "%Y-%m-%d %H:%M")
            .map_err(|_| "提醒时间无效")?;
        let due = date
            .and_local_timezone(chrono::Local)
            .single()
            .ok_or("本地时区无法确定该时间")?;
        if !(1..=31536000).contains(&(due.timestamp() - chrono::Local::now().timestamp())) {
            return Err("请选择一年内的未来时间".into());
        }
        let cmd = format!("{}提醒我{title}", date.format("%Y-%m-%d %H:%M"));
        return Ok(
            json!({"text":format!("建议：{cmd}，确认后才会保存。"),"confirm":true,"proposal":cmd}),
        );
    }
    if !matches!(action, "remind" | "focus" | "extend") {
        return Err("没把握理解这句话，请补充时间或事项。".into());
    }
    let seconds = result["seconds"]
        .as_u64()
        .filter(|s| (1..=31536000).contains(s))
        .ok_or("请明确时长")?;
    if action == "extend" {
        return Ok(
            json!({"text":format!("为刚才的计时增加 {seconds} 秒？"),"confirm":true,"proposal":format!("再加{seconds}秒"),"needs_target":true}),
        );
    }
    if action == "focus" {
        if seconds > 14400 {
            return Err("专注时长请控制在四小时内".into());
        }
        let weather = if result["hide_weather"] == true {
            "，隐藏天气"
        } else {
            ""
        };
        return Ok(
            json!({"text":format!("是否预览 {seconds} 秒专注{weather}？"),"confirm":true,"proposal":format!("专注{seconds}秒{weather}")}),
        );
    }
    let title = validated_title(result)?;
    let cmd = format!("{seconds}秒后提醒我{title}");
    Ok(json!({"text":format!("建议：{cmd}，确认后才会保存。"),"confirm":true,"proposal":cmd}))
}
fn validated_title(result: &Value) -> Result<&str, String> {
    result["title"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= 80 && !s.chars().any(char::is_control))
        .ok_or("请明确事项内容".into())
}
fn exchange(v: &Value) -> Result<Value, String> {
    if actual_is_external(v) {
        // 另一窗口可能已经切换人格或撤销权限，不能只相信缓存的聊天会话。
        let (_, profile) = load()?;
        if v["session_owner"] != profile.route.id {
            return Err("人格已切换，请重新打开轻语。".into());
        }
        let latest = Vault::read(&AppConfig::data_dir(), &profile.route.id)?;
        if v["q"].as_str().is_some_and(|q| q.starts_with("插件窗口:")) {
            if latest.assistant_no_plugins {
                return Err("插件调用已关闭".into());
            }
        } else if latest.assistant_local {
            return Err("助手当前仅本机处理".into());
        }
    }
    if let Some(name) = v["q"].as_str().and_then(|s| s.strip_prefix("插件窗口:")) {
        return windows::request(name, v);
    }
    // 模型建议只进入候选状态。跨模块操作由已有宿主重新预览、重新校验授权。
    if v["candidate"] == true {
        let mut local = json!({"key":v["key"],"q":v["q"],"id":v["id"],"rev":v["rev"]});
        local["confirmed"] = json!(false);
        return exchange(&local);
    }
    if let Some(input) = v["q"].as_str().and_then(|s| s.strip_prefix("AI解析 ")) {
        if input.len() > 1500 {
            return Err("请精简指令".into());
        }
        let (cfg, profile) = load()?;
        if v["confirmed"] != true {
            let destination = cfg.island.bubble_ai.resolved_base_url();
            let host = destination.split_once("://").map_or("默认渠道", |(_, s)| {
                s.split(['/', '?', '#'])
                    .next()
                    .unwrap_or_default()
                    .rsplit('@')
                    .next()
                    .unwrap_or_default()
            });
            return Ok(
                json!({"text":format!("仅将「{input}」发送至默认 AI 渠道 {host}（{}），按用量计费。确认解析？",cfg.island.bubble_ai.resolved_model()),"confirm":true,"channel":cfg.island.bubble_ai.resolved_base_url(),"model":cfg.island.bubble_ai.resolved_model(),"owner":profile.route.id}),
            );
        }
        if v["channel"] != cfg.island.bubble_ai.resolved_base_url()
            || v["model"] != cfg.island.bubble_ai.resolved_model()
            || v["owner"] != profile.route.id
        {
            return Err("渠道或人格已变化，请重新预览".into());
        }
        let service = AiService::from_selected(&cfg.island.bubble_ai)?;
        let prompt = format!(
            "本地日期 {}。仅提取明确请求，返回单一 JSON 对象。相对提醒 action=remind, seconds 为整数秒，title 为事项。日历提醒 action=calendar, when 为 YYYY-MM-DD HH:MM，title 为事项。延长刚才的计时 action=extend, seconds 为增加秒数。添加待办 action=todo, title 为事项。专注 action=focus, seconds 为时长，hide_weather 仅在明确要求隐藏天气时为 true。时间缺失、转述、假设、否定、插件、其他操作一律返回 action=none。不得输出命令。",
            chrono::Local::now().format("%Y-%m-%d %A")
        );
        let result = service.generate_json(
            &prompt,
            input,
            lumi_core::ai::AiOptions::new(lumi_core::ai_usage::UsageKind::Assistant, 180, 20000),
        )?;
        let mut plan = proposal(&result)?;
        if plan["needs_target"] == true {
            let id = v["id"]
                .as_u64()
                .ok_or("请先从任务与提醒选择要延长的计时。")?;
            plan["id"] = json!(id);
            plan["rev"] = v["rev"].clone();
            plan["text"] = json!(format!(
                "#{id} · {}",
                plan["text"].as_str().unwrap_or_default()
            ));
        }
        return Ok(plan);
    }
    let timeout = Duration::from_secs(3);
    let name = management_name()
        .map_err(|_| "无法获取登录会话")?
        .replace("extensions", "assistant-v1");
    #[cfg(test)]
    let name = std::env::var("LUMI_TEST_DESKTOP_PID")
        .ok()
        .and_then(|value| value.parse::<u32>().ok())
        .map(|pid| format!(r"\\.\pipe\lumi-assistant-desktop-{pid}"))
        .unwrap_or(name);
    let mut sent = false;
    for _ in 0..3 {
        // 写入后断连包含无法重放的桌面设置。不要把不确定的提交自动再发一次。
        if sent {
            break;
        }
        if let Ok(mut p) = Pipe::open(&name, None) {
            sent = true;
            if p.send(&Message::call(Some(1), "assistant.v1", v.clone()), timeout)
                .is_ok()
                && let Ok(Message::Success(r)) = p.receive(timeout)
                && r.id == 1
            {
                return Ok(r.result);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(if sent {
        "连接中断，结果未知。请先查看任务与提醒或对应设置，避免重复提交。"
    } else {
        "未连接 Lumi 宿主，还没设好，请启动 Lumi 后重试。"
    }
    .into())
}
fn private(v: &mut Vault, q: &str) -> Result<Option<String>, String> {
    if let Some(t) = q
        .strip_prefix("记一下")
        .or_else(|| q.strip_prefix("帮我记一下"))
    {
        let t = t.trim_start_matches(['，', ',', ' ']);
        if t.is_empty() {
            return Err("想记下什么？请输入「记一下，内容」。".into());
        }
        if v.memos.len() >= 128 || t.chars().count() > 1000 {
            return Err("备忘最多 128 条，每条 1000 字".into());
        }
        v.memos.push(t.into());
    } else if let Some(t) = q
        .strip_prefix("查看备忘")
        .or_else(|| q.strip_prefix("查找备忘"))
    {
        let lines = v
            .memos
            .iter()
            .filter(|m| m.contains(t.trim()))
            .cloned()
            .collect::<Vec<_>>();
        return Ok(Some(if lines.is_empty() {
            "没有匹配的私人备忘".into()
        } else {
            lines.join("\n")
        }));
    } else if let Some(t) = q.strip_prefix("删除备忘") {
        let i = v
            .memos
            .iter()
            .position(|m| m == t.trim())
            .ok_or("请指定完整备忘")?;
        v.memos.remove(i);
    } else if let Some(t) = q.strip_prefix("记住") {
        v.change("add", 0, t.trim_start_matches(['，', ',', ' ']))?
    } else if let Some(t) = q
        .strip_prefix("忘记")
        .or_else(|| q.strip_prefix("更正记忆"))
    {
        let (old, new) = if q.starts_with("更正") {
            t.split_once("改为")
                .ok_or("请输入 更正记忆 原文改为新内容")?
        } else {
            (t, "")
        };
        let i = v
            .facts
            .iter()
            .position(|f| f.text == old.trim())
            .ok_or("请指定完整记忆")?;
        v.change(
            if q.starts_with("更正") {
                "edit"
            } else {
                "forget"
            },
            i,
            new,
        )?;
    } else {
        return Err("无法识别私人记录".into());
    }
    Ok(None)
}
// 任务卡操作必须命中原来的任务。超时不能退回宿主的“唯一运行中任务”匹配。
fn needs_selection(q: &str, button: bool) -> bool {
    q == "删除任务"
        || button
            && matches!(
                q,
                "放岛上" | "五分钟后再叫我" | "取消" | "暂停" | "继续" | "完成"
            )
}

pub(super) fn dispatch<H: ChatHost>(
    ui: &H,
    state: &Shared,
    s: &mut Session,
    q: &str,
    button: bool,
) -> bool {
    use understand::Decision;
    let chat = ui.chat();
    let decision = if button {
        Decision::Run(q.to_owned())
    } else {
        understand::understand(q, &s.local, &s.vault)
    };
    if decision == Decision::Chat {
        s.local.preview = None;
        s.local.follow = None;
        chat.set_assistant_confirm(false);
        return false;
    }
    if s.pending_quote.is_some() || !s.burst_queue.is_empty() {
        chat.set_problem("请先取消引用或等待上一条消息发送完成".into());
        return true;
    }
    if decision == Decision::ClarifyApproval {
        chat.set_problem("请核对上方内容，说「确认」或点击「确认执行」。也可以说「算了」。".into());
        chat.set_draft(Default::default());
        return true;
    }
    let selected = s.local.target.filter(|x| x.2.elapsed().as_secs() < 300);
    if needs_selection(q, button) && selected.is_none() {
        chat.set_assistant_state(Default::default());
        chat.set_problem("请从「任务与提醒」重新选择任务。".into());
        return true;
    }
    chat.set_problem(Default::default());
    chat.set_assistant_rows(Default::default());
    chat.set_assistant_state(Default::default());
    chat.set_assistant_confirm(false);
    s.local.follow = None;
    let command = match decision {
        Decision::Chat | Decision::ClarifyApproval => unreachable!(),
        Decision::PlanPreview(draft) => {
            if s.private {
                chat.set_assistant("临时聊天不能创建提醒或待办。".into());
            } else {
                s.local.plan = Some(draft);
                sync_ui(ui, s);
            }
            chat.set_draft(Default::default());
            return true;
        }
        Decision::OpenPrefs => {
            if s.private {
                chat.set_assistant("临时聊天不会保存偏好或记忆。".into());
            } else {
                s.local.pref_open = true;
                sync_ui(ui, s);
            }
            chat.set_draft(Default::default());
            return true;
        }
        Decision::Run(cmd) => cmd,
        other => {
            s.local.preview = None;
            s.local.channel = Value::Null;
            let message = match other {
                Decision::Ask(key, msg) => {
                    s.local.follow = Some((key, Instant::now()));
                    msg
                }
                Decision::Suggest(cmd, msg) if !s.private => {
                    s.local.preview = Some((cmd, String::new(), Instant::now()));
                    chat.set_assistant_confirm(true);
                    msg
                }
                Decision::Info(msg) => msg,
                _ => "临时聊天不会保存偏好或记忆。".into(),
            };
            chat.set_assistant(message.into());
            chat.set_draft(Default::default());
            return true;
        }
    };
    let q = command.as_str();
    let selection;
    let q = if button && q.starts_with('#') {
        selection = format!("{} 查看", q.split_whitespace().next().unwrap());
        selection.as_str()
    } else if q == "删除任务" {
        let Some((id, _, _)) = selected else {
            return true;
        };
        selection = format!("#{id} 删除");
        selection.as_str()
    } else {
        q
    };
    if s.private
        && !(button && q.ends_with(" 查看"))
        && !matches!(q, "查看设置" | "任务与提醒" | "查看待办" | "还剩多久")
    {
        chat.set_problem("临时聊天仅支持查询，请退出后保存。".into());
        return true;
    }
    let accepted = if q == "确认执行" {
        s.local
            .preview
            .take()
            .filter(|x| x.2.elapsed().as_secs() < 120)
    } else {
        s.local.preview = None;
        None
    };
    if q == "确认执行" && accepted.is_none() {
        chat.set_problem("请重新预览".into());
        return true;
    }
    let actual = accepted.as_ref().map_or(q, |x| x.0.as_str());
    if actual.starts_with("插件窗口:") && s.vault.assistant_no_plugins
        || actual.starts_with("AI解析 ") && s.vault.assistant_local
    {
        chat.set_assistant("当前人格已关闭此能力。可输入「助手设置」查看权限。".into());
        return true;
    }
    if accepted.is_some() && actual.starts_with("偏好:") {
        if chat.get_storage_error() {
            chat.set_problem("当前资料库不可用".into());
            return true;
        }
        let mut vault = s.vault.clone();
        if let Err(e) = preference(&mut vault, &actual["偏好:".len()..]) {
            chat.set_problem(e.into());
            return true;
        }
        persist(ui, state, vault, "assistant-pref");
        return true;
    }
    let private_q = if accepted.is_some() && actual.starts_with("记住") {
        actual
    } else {
        q
    };
    if [
        "记住",
        "记一下",
        "帮我记一下",
        "查看备忘",
        "查找备忘",
        "删除备忘",
        "忘记",
        "更正记忆",
    ]
    .iter()
    .any(|p| private_q.starts_with(p))
    {
        if chat.get_storage_error() {
            chat.set_problem("当前资料库不可用".into());
            return true;
        }
        let mut vault = s.vault.clone();
        match private(&mut vault, private_q) {
            Err(e) => chat.set_problem(e.into()),
            Ok(Some(text)) => {
                chat.set_assistant(text.into());
                chat.set_draft(Default::default())
            }
            Ok(None) => persist(ui, state, vault, "assistant"),
        }
        return true;
    }
    let key = format!(
        "{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    );
    let mut v = json!({"key":key,"q":q});
    if let Some((cmd, k, _)) = accepted {
        v = json!({"key":key,"q":cmd,"confirmed":true,"preview":k});
        for field in [
            "channel", "model", "owner", "snapshot", "id", "rev", "window",
        ] {
            v[field] = s.local.channel[field].clone();
        }
        v["candidate"] = json!(s.local.channel["proposal"].is_string());
    } else if (!q.starts_with('#') || command == "删除任务")
        && q != "结束专注"
        && let Some((id, rev, _)) = selected
    {
        v["id"] = json!(id);
        v["rev"] = json!(rev)
    }
    if let Some(saved) = &s.local.retry
        && saved["q"] == v["q"]
        && saved["preview"] == v["preview"]
        && saved["id"] == v["id"]
        && saved["rev"] == v["rev"]
        && !actual_is_external(&v)
    {
        // 上次写入状态未知，不能因回执被淘汰而当作新操作重放。
        chat.set_assistant(
            "上次结果未确认，请先查看任务与提醒或对应设置，再决定是否重新提交。".into(),
        );
        return true;
    }
    if actual_is_external(&v) {
        v["session_owner"] = json!(s.route.as_ref().map(|r| r.id.as_str()));
    }
    s.local.retry = Some(v.clone());
    let epoch = s.epoch;
    chat.set_pending(true);
    chat.set_problem(Default::default());
    chat.set_assistant("正在核对本机任务…".into());
    let weak = ui.as_weak();
    let state = state.clone();
    let _job = std::thread::spawn(move || {
        let r = if state.lock().unwrap().epoch == epoch {
            exchange(&v)
        } else {
            return;
        };
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let mut s = state.lock().unwrap();
            if epoch != s.epoch {
                return;
            }
            let chat = ui.chat();
            chat.set_pending(false);
            match r {
                Err(e) => {
                    if actual_is_external(&v) || e.starts_with("未连接 Lumi") {
                        s.local.retry = None;
                        s.local.preview = None;
                    }
                    chat.set_assistant(e.into())
                }
                Ok(r) => {
                    s.local.retry = None;
                    chat.set_assistant(r["text"].as_str().unwrap_or("未收到有效回执").into());
                    if r["error"] == true {
                        return;
                    }
                    if let Some(rows) = r["rows"].as_array() {
                        let rows: Vec<slint::SharedString> = rows
                            .iter()
                            .filter_map(|x| x.as_str().map(Into::into))
                            .collect();
                        chat.set_assistant_rows(slint::ModelRc::new(slint::VecModel::from(rows)));
                    }
                    let mut r = r;
                    if v["confirmed"] != true
                        && v["q"].as_str().is_some_and(|s| s.starts_with("AI解析 "))
                    {
                        r["id"] = v["id"].clone();
                        r["rev"] = v["rev"].clone();
                    }
                    s.local.channel = r.clone();
                    s.local.preview = (r["confirm"] == true).then(|| {
                        (
                            r["proposal"]
                                .as_str()
                                .unwrap_or(v["q"].as_str().unwrap())
                                .into(),
                            v["key"].as_str().unwrap().into(),
                            Instant::now(),
                        )
                    });
                    chat.set_assistant_confirm(s.local.preview.is_some());
                    s.local.target = r["id"]
                        .as_u64()
                        .zip(r["rev"].as_u64())
                        .map(|(i, r)| (i, r, Instant::now()));
                    chat.set_assistant_state(r["state"].as_str().unwrap_or_default().into());
                    if r["state"] == "运行中"
                        && r["rev"] == 1
                        && !v["q"]
                            .as_str()
                            .is_some_and(|s| s.starts_with('#') || s == "还剩多久")
                    {
                        let lead = match s.route.as_ref().and_then(|r| r.voice.as_ref()) {
                            Some(p) if p.expression >= 70 => "好啦，已经安排好啦！",
                            Some(p) if p.expression <= 30 => "已设置。",
                            _ => "好，我记下了。",
                        };
                        chat.set_assistant(format!("{lead}\n{}", chat.get_assistant()).into());
                        if !s.private
                            && !chat.get_storage_error()
                            && s.vault.assistant_learn
                            && r["focus"] == true
                        {
                            let mut next = s.vault.clone();
                            if let Some(n) = r["minutes"]
                                .as_u64()
                                .and_then(|n| u16::try_from(n).ok())
                                .filter(|n| (1..=240).contains(n))
                            {
                                proactive::record_focus_sample(&mut next, n, s.private);
                                persist(&ui, &state, next, "assistant-learning");
                            }
                        }
                    }
                    if !button {
                        chat.set_draft(Default::default())
                    }
                }
            }
        });
    });
    true
}

#[cfg(test)]
mod desktop_test;
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_buttons_cannot_fall_back_to_another_task() {
        for q in [
            "放岛上",
            "五分钟后再叫我",
            "取消",
            "暂停",
            "继续",
            "完成",
            "删除任务",
        ] {
            assert!(needs_selection(q, true));
        }
        assert!(needs_selection("删除任务", false));
        for q in ["#2 查看", "确认执行", "任务与提醒", "操作记录"] {
            assert!(!needs_selection(q, true));
        }
    }
    #[test]
    fn intent_boundary() {
        for q in [
            "别设计时器",
            "如果我说十分钟后叫我呢",
            "他说‘帮我定五分钟’",
            "我昨天说了“十分钟后提醒我”，你记得吗",
        ] {
            assert!(!local(q))
        }
        for q in [
            "20 分钟后提醒我关火",
            "再加十分钟",
            "五分钟后再叫我",
            "任务与提醒",
            "专注45分钟，隐藏天气",
        ] {
            assert!(local(q))
        }
    }
    #[test]
    fn memo_is_not_a_fact() {
        let mut a = Vault::empty("a");
        let b = Vault::empty("b");
        private(&mut a, "记一下，备用钥匙在蓝盒子里").unwrap();
        assert!(!a.core_memory_block().contains("钥匙"));
        assert!(b.memos.is_empty());
        assert!(
            private(&mut a, "查看备忘")
                .unwrap()
                .unwrap()
                .contains("钥匙")
        );
        private(&mut a, "删除备忘备用钥匙在蓝盒子里").unwrap();
        assert!(a.memos.is_empty());
    }
    #[test]
    fn model_cannot_execute() {
        assert!(proposal(&json!({"action":"plugin","seconds":60,"title":"星语"})).is_err());
        assert!(proposal(&json!({"action":"focus","seconds":14401})).is_err());
        assert_eq!(
            proposal(&json!({"action":"todo","title":"牛奶"})).unwrap()["proposal"],
            "把牛奶加到待办"
        );
        assert!(proposal(&json!({"action":"关闭Dock"})).is_err());
        for bad in [
            json!({"seconds":60,"title":"关闭Dock"}),
            json!({"action":"focus","seconds":60,"hide_weather":"yes"}),
            json!({"action":"extend","seconds":60,"id":99}),
            json!({"action":"remind","title":"x","seconds":60,"when":"2026-12-31 12:00"}),
        ] {
            assert!(proposal(&bad).is_err());
        }
        let r = proposal(&json!({"action":"remind","seconds":60,"title":"关闭Dock"})).unwrap();
        assert_eq!(r["confirm"], true);
        assert_eq!(r["proposal"], "60秒后提醒我关闭Dock");
    }
}

fn actual_is_external(v: &Value) -> bool {
    v["q"]
        .as_str()
        .is_some_and(|s| s.starts_with("AI解析 ") || s.starts_with("插件窗口:"))
}
fn preference(v: &mut Vault, key: &str) -> Result<(), String> {
    match key {
        "仅本机处理" => v.assistant_local = true,
        "允许询问AI" => v.assistant_local = false,
        "禁止打开插件" => v.assistant_no_plugins = true,
        "允许打开插件" => v.assistant_no_plugins = false,
        "开启习惯建议" => v.assistant_learn = true,
        "关闭习惯建议" => {
            v.assistant_learn = false;
            v.assistant_recent = None
        }
        "开启主动建议" => v.assistant_suggest = true,
        "关闭主动建议" => v.assistant_suggest = false,
        "清除专注偏好" => {
            v.assistant_focus = None;
            v.assistant_recent = None;
            v.assistant_suggest_next_day = None;
        }
        _ => {
            let n = key
                .strip_prefix("专注")
                .and_then(|s| s.parse::<u16>().ok())
                .filter(|n| (1..=240).contains(n))
                .ok_or("默认专注时长为 1 至 240 分钟")?;
            v.assistant_focus = Some(n)
        }
    }
    Ok(())
}
// 只保存最后一种时长和连续次数。建议只出现一次，不自动改变设置。
fn record_focus(v: &mut Vault, n: u16) -> bool {
    if !v.assistant_learn {
        return false;
    }
    let count = v
        .assistant_recent
        .filter(|(old, _)| *old == n)
        .map_or(1, |(_, c)| c.saturating_add(1));
    v.assistant_recent = Some((n, count));
    count == 3 && v.assistant_focus != Some(n)
}
