//! P15 可修改、可核对的两步计划（提醒 + 待办）。
//! 复用宿主现有 `assistant.v1` 指令与两阶段预览确认，不改变协议与存储格式。
use super::understand;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StepStatus {
    Pending,
    Saved,
    Failed,
    Undone,
}

impl StepStatus {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Pending => "待确认",
            Self::Saved => "已保存",
            Self::Failed => "未保存",
            Self::Undone => "已撤销",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct TwoStepPlan {
    pub reminder_title: String,
    pub reminder_when: String,
    pub reminder_cmd: String,
    pub reminder_status: StepStatus,
    pub reminder_task: Option<(u64, u64)>,
    pub todo_title: String,
    pub todo_status: StepStatus,
    pub todo_undo_available: bool,
    pub receipt: String,
    pub created_at: Instant,
}

impl TwoStepPlan {
    pub(super) fn new(
        reminder_title: String,
        reminder_when: String,
        reminder_cmd: String,
        todo_title: String,
    ) -> Self {
        Self {
            reminder_title,
            reminder_when,
            reminder_cmd,
            reminder_status: StepStatus::Pending,
            reminder_task: None,
            todo_title,
            todo_status: StepStatus::Pending,
            todo_undo_available: false,
            receipt: String::new(),
            created_at: Instant::now(),
        }
    }

    /// 0: 待执行两步（或提醒失败）；1: 提醒已保存、待办待重试；2: 两步均已完成/撤销。
    pub(super) fn phase(&self) -> i32 {
        if self.reminder_status != StepStatus::Saved && self.reminder_status != StepStatus::Undone {
            0
        } else if self.todo_status != StepStatus::Saved && self.todo_status != StepStatus::Undone {
            1
        } else {
            2
        }
    }

    pub(super) fn can_undo_reminder(&self) -> bool {
        self.reminder_status == StepStatus::Saved && self.reminder_task.is_some()
    }

    pub(super) fn can_undo_todo(&self) -> bool {
        self.todo_status == StepStatus::Saved && self.todo_undo_available
    }

    pub(super) fn validate_and_update(
        &mut self,
        reminder_title: &str,
        reminder_when: &str,
        todo_title: &str,
    ) -> Result<(), String> {
        let todo = validate_text(todo_title, "待办内容")?;
        if self.phase() >= 1 {
            // 第一步已写入宿主时锁定提醒字段，只允许修正待办标题。
            self.todo_title = todo;
            self.created_at = Instant::now();
            return Ok(());
        }
        let rem = validate_text(reminder_title, "提醒内容")?;
        let when = validate_text(reminder_when, "提醒时间")?;
        let cmd = build_reminder_cmd(&when, &rem)?;
        self.reminder_title = rem;
        self.reminder_when = when;
        self.reminder_cmd = cmd;
        self.todo_title = todo;
        self.created_at = Instant::now();
        Ok(())
    }
}

#[derive(Debug, PartialEq)]
pub(super) enum CompoundParse {
    Ready(TwoStepPlan),
    AskClock { key: String, prompt: String },
}

fn validate_text(raw: &str, field: &str) -> Result<String, String> {
    let text = raw.trim();
    if text.is_empty() || text.chars().count() > 80 || text.chars().any(char::is_control) {
        return Err(format!("请检查{field}（1 至 80 字，不含控制字符）。"));
    }
    Ok(text.to_string())
}

fn build_reminder_cmd(when: &str, title: &str) -> Result<String, String> {
    let compact = when.replace(' ', "");
    if compact.contains("晚上十二点")
        || compact.contains("晚上12点")
        || compact.contains("晚上12:")
        || compact.contains("晚上12：")
    {
        return Err("请明确是哪一天的零点，例如「后天 00:00」。".into());
    }
    if let Some(secs) = compact
        .strip_suffix('后')
        .and_then(understand::whole_duration)
        .or_else(|| understand::whole_duration(&compact))
    {
        return Ok(format!("{secs}秒后提醒我{title}"));
    }
    static FULL_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(\d{4}-\d{2}-\d{2})\s*(\d{1,2}:\d{2})$").unwrap()
    });
    if let Some(caps) = FULL_DATE.captures(when.trim()) {
        return Ok(format!("{} {}提醒我{title}", &caps[1], &caps[2]));
    }
    static REL_DATE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(concat!(
            r"^(今天|明天|后天|大后天|下?周[一二三四五六日天]|工作日|每天)?",
            r"(?:早上|上午|下午|晚上|凌晨)?",
            r"([0-9一二三四五六七八九十两]+(?:点(?:半|一刻|三刻|钟|[0-9]{1,2}分?|[零〇一二三四五六七八九十两]+分)?|[:：][0-9]{2}))$"
        ))
        .unwrap()
    });
    if REL_DATE.is_match(&compact) {
        return Ok(format!("{compact}提醒我{title}"));
    }
    Err("提醒时间无法识别，请使用如「明天 09:00」「2026-12-31 09:00」或「10分钟后」。".into())
}

fn extract_todo_title(raw_part: &str) -> Option<String> {
    let part = raw_part
        .trim()
        .trim_matches(['，', ',', '。', '！', '!', '、']);
    let mut s = part;
    for prefix in [
        "顺便把",
        "顺便将",
        "顺便加待办",
        "顺便记待办",
        "顺便",
        "另加待办",
        "另加",
        "同时把",
        "然后再把",
        "再帮我把",
        "把",
        "将",
    ] {
        if let Some(rest) = s.strip_prefix(prefix) {
            s = rest.trim();
            break;
        }
    }
    for suffix in [
        "加到待办里",
        "加到待办",
        "加入待办清单",
        "加入待办",
        "列入待办",
        "放进待办",
        "记到待办",
    ] {
        if let Some(rest) = s.strip_suffix(suffix) {
            let t = rest.trim();
            return (!t.is_empty() && t.chars().count() <= 80).then(|| t.to_string());
        }
    }
    if part.contains("待办") {
        let t = s
            .strip_prefix("待办")
            .unwrap_or(s)
            .trim_matches(['：', ':', ' ', '「', '」']);
        if !t.is_empty() && t.chars().count() <= 80 {
            return Some(t.to_string());
        }
    }
    None
}

fn split_compound(raw: &str) -> Option<(&str, &str)> {
    let markers = [
        "，顺便",
        ",顺便",
        "，另加",
        ",另加",
        "，同时把",
        ",同时把",
        "，然后再",
        ",然后再",
        "，再帮我",
        ",再帮我",
    ];
    for marker in markers {
        if let Some(pos) = raw.find(marker) {
            let left = raw[..pos].trim();
            let right = raw[pos + '，'.len_utf8()..].trim();
            let right = if right.starts_with(',') {
                right[1..].trim()
            } else {
                right
            };
            // 若右侧仍含多个连接词，视为 3 步以上，拒绝自动拆分。
            if markers.iter().any(|m| right.contains(m)) {
                return None;
            }
            return Some((left, right));
        }
    }
    None
}

/// 解析「提醒 + 待办」两步复合指令。非两步或含第三步时返回 `None`，交给原有安全提示处理。
pub(super) fn parse_compound_reminder_todo(raw: &str) -> Option<CompoundParse> {
    let (left, right) = split_compound(raw)?;
    let todo_title = extract_todo_title(right)?;
    let left_compact = left.replace(' ', "");
    // 只支持左侧是提醒请求；出现额外“待办/专注/关闭/开启/插件”等混合时拒收。
    if ["待办", "专注", "关闭Dock", "开启Dock", "打开"]
        .iter()
        .any(|k| left_compact.contains(k))
    {
        return None;
    }

    // 情况 1：完整时间提醒（如「明天上午9点提醒我带伞」「十分钟后提醒我出门」）。
    if let Some((when_raw, title_raw)) = left.split_once("提醒我") {
        let title = title_raw.trim().trim_matches(['，', ',', '。']);
        let when_compact = when_raw.replace(' ', "");
        let when = when_compact
            .strip_prefix("帮我")
            .or_else(|| when_compact.strip_prefix("请"))
            .unwrap_or(&when_compact)
            .trim();
        if !title.is_empty()
            && !when.is_empty()
            && let Ok(cmd) = build_reminder_cmd(when, title)
        {
            let display_when = when_raw.trim().to_string();
            return Some(CompoundParse::Ready(TwoStepPlan::new(
                title.to_string(),
                display_when,
                cmd,
                todo_title,
            )));
        }
    }

    // 情况 2：缺失钟点（如「明天出门前记得叫我带伞」），追问具体钟点。
    static MISSING_CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^(今天|明天|后天|大后天|下?周[一二三四五六日天])(?:出门前|上班前|睡前)?(?:记得)?(?:叫我|提醒我)(.+)$").unwrap()
    });
    if let Some(caps) = MISSING_CLOCK.captures(&left_compact) {
        let day = &caps[1];
        let what = caps[2].trim_matches(['，', ',', '。']);
        if !what.is_empty() && what.chars().count() <= 80 {
            return Some(CompoundParse::AskClock {
                key: format!("plan-clock:{day}|{what}|{todo_title}"),
                prompt: format!("「{todo_title}」可以记到待办。{day}几点提醒你{what}？"),
            });
        }
    }
    None
}

/// 根据追问钟点（支持「八点半，哦不，九点」改口）生成完整两步计划。
pub(super) fn complete_clock_followup(key: &str, reply: &str) -> Option<TwoStepPlan> {
    let rest = key.strip_prefix("plan-clock:")?;
    let mut parts = rest.splitn(3, '|');
    let day = parts.next()?;
    let what = parts.next()?;
    let todo = parts.next()?;
    let clock = understand::clock_reply(reply)?;
    let when = format!("{day} {clock}");
    let cmd = build_reminder_cmd(&when, what).ok()?;
    Some(TwoStepPlan::new(
        what.to_string(),
        when,
        cmd,
        todo.to_string(),
    ))
}

/// 在用户确认前对当前两步计划做单字段改口。
pub(super) fn revise_pending_plan(
    plan: &TwoStepPlan,
    raw: &str,
) -> Option<Result<TwoStepPlan, String>> {
    if plan.phase() >= 2 {
        return None;
    }
    let compact = raw.replace(' ', "");
    // 修改待办：「电池算了，改成取快递」「待办改成取快递」
    if let Some(new_todo) = compact
        .strip_prefix("待办改成")
        .or_else(|| compact.strip_prefix("待办改为"))
        .or_else(|| {
            compact
                .split_once("算了，改成")
                .or_else(|| compact.split_once("算了,改成"))
                .filter(|(old, _)| !old.is_empty() && plan.todo_title.contains(old))
                .map(|(_, new_val)| new_val)
        })
    {
        let mut next = plan.clone();
        return Some(
            next.validate_and_update(&plan.reminder_title, &plan.reminder_when, new_todo)
                .map(|()| next),
        );
    }
    // 修改提醒时间（仅第一步未执行时允许）：「改到九点半」「改成二十分钟」
    if let Some(new_when) = compact
        .strip_prefix("改到")
        .or_else(|| compact.strip_prefix("提醒改到"))
        .or_else(|| compact.strip_prefix("改成"))
    {
        if plan.phase() >= 1 {
            return Some(Err("提醒已保存，如需修改时间请先撤销提醒。".into()));
        }
        let mut next = plan.clone();
        return Some(
            next.validate_and_update(&plan.reminder_title, new_when, &plan.todo_title)
                .map(|()| next),
        );
    }
    None
}

fn next_key(tag: &str) -> String {
    format!(
        "{}-{}-{}",
        std::process::id(),
        tag,
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
    )
}

/// 逐步执行两步计划。第一步失败立即停止；第二步失败时第一步保持已保存，重试只补待办。
pub(super) fn execute_plan_with<F>(plan: &mut TwoStepPlan, mut send: F)
where
    F: FnMut(&Value) -> Result<Value, String>,
{
    if plan.phase() == 0 {
        let key1 = next_key("p15-r");
        let req = json!({"key": key1, "q": plan.reminder_cmd});
        match send(&req) {
            Ok(r) if r["error"] != true => {
                plan.reminder_status = StepStatus::Saved;
                plan.reminder_task = r["id"].as_u64().zip(r["rev"].as_u64());
            }
            Ok(r) => {
                let msg = r["text"].as_str().unwrap_or("宿主拒绝");
                plan.reminder_status = StepStatus::Failed;
                plan.receipt = format!("提醒未保存：{msg}。已停止，未添加待办。");
                return;
            }
            Err(e) => {
                plan.reminder_status = StepStatus::Failed;
                plan.receipt = format!("提醒未保存：{e}。已停止，未添加待办。");
                return;
            }
        }
    }

    if plan.reminder_status == StepStatus::Saved && plan.todo_status != StepStatus::Saved {
        let todo_cmd = format!("把{}加到待办", plan.todo_title);
        let preview_key = next_key("p15-tp");
        let preview_req = json!({"key": preview_key, "q": todo_cmd});
        let preview_res = match send(&preview_req) {
            Ok(r) if r["error"] != true && r["confirm"] == true => r,
            Ok(r) => {
                let msg = r["text"].as_str().unwrap_or("待办预览失败");
                plan.todo_status = StepStatus::Failed;
                plan.receipt = format!("已设提醒，但待办未保存（{msg}）。请核对后只重试待办。");
                return;
            }
            Err(e) => {
                plan.todo_status = StepStatus::Failed;
                plan.receipt = format!("已设提醒，但待办未保存（{e}）。请核对后只重试待办。");
                return;
            }
        };
        let confirm_key = next_key("p15-tc");
        let confirm_req = json!({
            "key": confirm_key,
            "q": todo_cmd,
            "confirmed": true,
            "preview": preview_key,
        });
        let _ = preview_res;
        match send(&confirm_req) {
            Ok(r) if r["error"] != true => {
                plan.todo_status = StepStatus::Saved;
                plan.todo_undo_available = true;
                plan.receipt = "已完成两步操作。可单独撤销。".into();
            }
            Ok(r) => {
                let msg = r["text"].as_str().unwrap_or("待办保存失败");
                plan.todo_status = StepStatus::Failed;
                plan.receipt = format!("已设提醒，但待办未保存（{msg}）。请核对后只重试待办。");
            }
            Err(e) => {
                plan.todo_status = StepStatus::Failed;
                plan.receipt = format!("已设提醒，但待办未保存（{e}）。请核对后只重试待办。");
            }
        }
    }
}

/// 单独撤销第一步提醒。携带 `(id, rev)` 交给宿主做并发修订校验。
pub(super) fn undo_reminder_with<F>(plan: &mut TwoStepPlan, mut send: F)
where
    F: FnMut(&Value) -> Result<Value, String>,
{
    let Some((id, rev)) = plan.reminder_task else {
        plan.receipt = "提醒缺少任务编号，请在任务与提醒中手动取消。".into();
        return;
    };
    if plan.reminder_status != StepStatus::Saved {
        return;
    }
    let req = json!({
        "key": next_key("p15-ur"),
        "q": format!("#{id} 取消"),
        "id": id,
        "rev": rev,
    });
    match send(&req) {
        Ok(r) if r["error"] != true => {
            plan.reminder_status = StepStatus::Undone;
            plan.reminder_task = None;
            plan.receipt = "已撤销提醒。待办保持不变。".into();
        }
        Ok(r) => {
            let msg = r["text"].as_str().unwrap_or("任务已变化");
            plan.receipt = format!("未能撤销提醒：{msg}。");
        }
        Err(e) => {
            plan.receipt = format!("未能撤销提醒：{e}。");
        }
    }
}

/// 单独撤销第二步待办（复用宿主两阶段「撤销设置」，若桌面待办已被手动修改会被宿主拒绝）。
pub(super) fn undo_todo_with<F>(plan: &mut TwoStepPlan, mut send: F)
where
    F: FnMut(&Value) -> Result<Value, String>,
{
    if !plan.can_undo_todo() {
        return;
    }
    let preview_key = next_key("p15-utp");
    let preview_req = json!({"key": preview_key, "q": "撤销设置"});
    match send(&preview_req) {
        Ok(r) if r["error"] != true && r["confirm"] == true => {}
        Ok(r) => {
            let msg = r["text"].as_str().unwrap_or("设置已变化，无法安全撤销");
            plan.receipt = format!("未能撤销待办：{msg}。");
            return;
        }
        Err(e) => {
            plan.receipt = format!("未能撤销待办：{e}。");
            return;
        }
    }
    let confirm_req = json!({
        "key": next_key("p15-utc"),
        "q": "撤销设置",
        "confirmed": true,
        "preview": preview_key,
    });
    match send(&confirm_req) {
        Ok(r) if r["error"] != true => {
            plan.todo_status = StepStatus::Undone;
            plan.todo_undo_available = false;
            plan.receipt = "已撤销待办。提醒保持不变。".into();
        }
        Ok(r) => {
            let msg = r["text"].as_str().unwrap_or("设置已变化，无法安全撤销");
            plan.receipt = format!("未能撤销待办：{msg}。");
        }
        Err(e) => {
            plan.receipt = format!("未能撤销待办：{e}。");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ready_and_missing_clock_and_reject_three_steps() {
        let Some(CompoundParse::Ready(plan)) =
            parse_compound_reminder_todo("明天上午9点提醒我带伞，顺便把买电池加到待办")
        else {
            panic!("expected ready plan");
        };
        assert_eq!(plan.reminder_title, "带伞");
        assert_eq!(plan.todo_title, "买电池");
        assert_eq!(plan.reminder_cmd, "明天上午9点提醒我带伞");

        let Some(CompoundParse::Ready(plan2)) =
            parse_compound_reminder_todo("十分钟后提醒我出门，另加待办取快递")
        else {
            panic!("expected ready plan for relative reminder");
        };
        assert_eq!(plan2.reminder_cmd, "600秒后提醒我出门");
        assert_eq!(plan2.todo_title, "取快递");

        let Some(CompoundParse::AskClock { key, prompt }) =
            parse_compound_reminder_todo("明天出门前记得叫我带伞，顺便把买电池加到待办")
        else {
            panic!("expected ask clock");
        };
        assert!(prompt.contains("买电池"));
        let followed = complete_clock_followup(&key, "八点半，哦不，九点").unwrap();
        assert_eq!(followed.reminder_when, "明天 九点");
        assert_eq!(followed.reminder_cmd, "明天九点提醒我带伞");
        assert_eq!(followed.todo_title, "买电池");

        // 改口只变更待办，不影响提醒字段。
        let revised = revise_pending_plan(&followed, "电池算了，改成取快递")
            .unwrap()
            .unwrap();
        assert_eq!(revised.todo_title, "取快递");
        assert_eq!(revised.reminder_cmd, followed.reminder_cmd);

        // 三步以上拒绝自动拆分。
        assert!(
            parse_compound_reminder_todo(
                "明天9点提醒我带伞，顺便把买电池加到待办，再帮我把牛奶加到待办"
            )
            .is_none()
        );
    }

    #[test]
    fn step1_failure_stops_before_todo() {
        let mut plan = TwoStepPlan::new(
            "带伞".into(),
            "明天 09:00".into(),
            "明天09:00提醒我带伞".into(),
            "买电池".into(),
        );
        let mut calls = 0;
        execute_plan_with(&mut plan, |_| {
            calls += 1;
            Err("连接中断".into())
        });
        assert_eq!(calls, 1);
        assert_eq!(plan.reminder_status, StepStatus::Failed);
        assert_eq!(plan.todo_status, StepStatus::Pending);
        assert_eq!(plan.phase(), 0);
    }

    #[test]
    fn step2_retry_never_recreates_reminder() {
        let mut plan = TwoStepPlan::new(
            "带伞".into(),
            "明天 09:00".into(),
            "明天09:00提醒我带伞".into(),
            "买电池".into(),
        );
        let mut reminder_calls = 0;
        let mut todo_attempts = 0;
        execute_plan_with(&mut plan, |req| {
            let q = req["q"].as_str().unwrap_or_default();
            if q.contains("提醒我") {
                reminder_calls += 1;
                return Ok(json!({"id": 7, "rev": 1, "text": "已设置"}));
            }
            todo_attempts += 1;
            if req["confirmed"] != true {
                return Ok(json!({"confirm": true, "text": "预览"}));
            }
            Err("待办列表已更改".into())
        });
        assert_eq!(reminder_calls, 1);
        assert_eq!(plan.reminder_status, StepStatus::Saved);
        assert_eq!(plan.todo_status, StepStatus::Failed);
        assert_eq!(plan.phase(), 1);

        // 重试时锁定第一步，只允许修改待办，不重复创建提醒。
        assert!(plan.validate_and_update("换个提醒", "后天 10:00", "买五号电池").is_ok());
        assert_eq!(plan.reminder_title, "带伞");
        assert_eq!(plan.todo_title, "买五号电池");

        execute_plan_with(&mut plan, |req| {
            let q = req["q"].as_str().unwrap_or_default();
            if q.contains("提醒我") {
                reminder_calls += 1;
            }
            if req["confirmed"] != true {
                return Ok(json!({"confirm": true, "text": "预览"}));
            }
            Ok(json!({"text": "已保存到本机设置"}))
        });
        assert_eq!(reminder_calls, 1);
        assert_eq!(todo_attempts, 2);
        assert_eq!(plan.todo_status, StepStatus::Saved);
        assert_eq!(plan.phase(), 2);

        // 撤销待办遇配置变更时被拒绝，提醒状态不变。
        undo_todo_with(&mut plan, |_| {
            Ok(json!({"error": true, "text": "设置已变化，无法安全撤销"}))
        });
        assert_eq!(plan.todo_status, StepStatus::Saved);
        assert_eq!(plan.reminder_status, StepStatus::Saved);

        // 撤销提醒携带 id 与 rev。
        undo_reminder_with(&mut plan, |req| {
            assert_eq!(req["id"], 7);
            assert_eq!(req["rev"], 1);
            Ok(json!({"text": "已取消"}))
        });
        assert_eq!(plan.reminder_status, StepStatus::Undone);
        assert_eq!(plan.todo_status, StepStatus::Saved);
    }
}
