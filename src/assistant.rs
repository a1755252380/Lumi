//! 第一方轻语任务。管道线程是快照的唯一写入者，成功落盘后才能发布状态。
mod controls;
use crate::host::EventSink;
use chrono::{Datelike, Days, Local, NaiveDate, TimeZone};
use lumi_core::{config::AppConfig, event::LumiEvent};
use lumi_sdk::{
    pipe::{Pipe, management_name, verify_management_peer},
    rpc::Message,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    path::Path,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

static HIDE: AtomicBool = AtomicBool::new(false);
type Notice = (String, Option<(u64, u64)>);
static NOTICE: Mutex<Option<Notice>> = Mutex::new(None);
static MANUAL: AtomicBool = AtomicBool::new(false);
pub fn weather_changed() {
    if HIDE.swap(false, Ordering::AcqRel) {
        MANUAL.store(true, Ordering::Release);
    }
}
/// UI 只提交版本化意图，仍由任务线程串行完成并校验是否已经延后。
pub fn finish(id: u64, rev: u64, events: EventSink) {
    std::thread::spawn(move || {
        let timeout = Duration::from_secs(2);
        let request = Message::call(
            Some(1),
            "assistant.v1",
            json!({"key":format!("island-{id}-{rev}"),"id":id,"rev":rev,"q":"完成"}),
        );
        let mut ok = false;
        for _ in 0..3 {
            if let Ok(name) = management_name()
                && let Ok(mut p) = Pipe::open(
                    &name.replace("extensions", "assistant-v1"),
                    Some(std::process::id()),
                )
                && p.send(&request, timeout).is_ok()
                && let Ok(Message::Success(r)) = p.receive(timeout)
            {
                ok = r.result["error"] != true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let text = if ok {
            "已完成"
        } else {
            "请在轻语核对任务状态"
        };
        NOTICE.lock().unwrap().get_or_insert((text.into(), None));
        events.send(LumiEvent::AssistantUpdate);
    });
}
pub fn hiding() -> bool {
    HIDE.load(Ordering::Acquire)
}
pub fn notice() -> Option<Notice> {
    NOTICE.lock().unwrap().take()
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Book {
    version: u8,
    next: u64,
    tasks: Vec<Task>,
    log: Vec<String>,
    receipts: Vec<(String, Value, Value)>,
    disabled: bool,
    automation_paused: bool,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Task {
    id: u64,
    rev: u64,
    title: String,
    due: i64,
    total: i64,
    left: Option<i64>,
    state: String,
    pin: bool,
    repeat: String,
    focus: bool,
    hide: bool,
    #[serde(default)]
    link: Option<(usize, String)>,
    #[serde(default)]
    start: Option<i64>,
}
fn time(t: i64) -> String {
    Local
        .timestamp_opt(t, 0)
        .single()
        .map(|d| d.format("%m-%d %H:%M:%S %:z").to_string())
        .unwrap_or_default()
}
impl Task {
    fn line(&self, now: i64) -> String {
        let detail = match self.state.as_str() {
            "运行中" => format!("{} · 剩余 {} 秒", time(self.due), (self.due - now).max(0)),
            "暂停" => format!("剩余 {} 秒", self.left.unwrap_or(0)),
            _ => time(self.due),
        };
        format!(
            "#{} {} · {}{} {} {}",
            self.id,
            self.title,
            self.repeat,
            self.state,
            detail,
            if self.pin { "置顶" } else { "" }
        )
    }
    fn active(&self) -> bool {
        matches!(self.state.as_str(), "运行中" | "暂停" | "待处理" | "待启动")
    }
    fn advance(&mut self, now: i64) -> Result<(), String> {
        if self.repeat.is_empty() {
            self.state = "已完成".into();
            self.pin = false;
            return Ok(());
        }
        let old = Local
            // 周期任务没有自动启动时间。首次临时延后时用已有时间槽保留原始周期锚点。
            .timestamp_opt(self.start.unwrap_or(self.due), 0)
            .single()
            .ok_or("日期无效")?;
        let mut date = Local
            .timestamp_opt(now, 0)
            .single()
            .ok_or("时间无效")?
            .date_naive()
            .max(old.date_naive());
        for _ in 0..9 {
            if let Some(next) = Local
                .from_local_datetime(&date.and_time(old.time()))
                .single()
                && next.timestamp() > now.max(self.due)
                && (self.repeat == "每天" || date.weekday().number_from_monday() < 6)
            {
                self.due = next.timestamp();
                self.start = None;
                self.state = "运行中".into();
                return Ok(());
            }
            date = date.succ_opt().ok_or("日期越界")?;
        }
        Err("无法确定下次时间".into())
    }
}
fn number(x: &str) -> Option<i64> {
    if let Ok(n) = x.parse::<u32>() {
        return Some(n.into());
    }
    let digit = |s: &str| {
        "零一二三四五六七八九"
            .chars()
            .position(|c| s == c.to_string())
            .map(|i| i as i64)
    };
    if let Some(rest) = x.strip_prefix('零').or_else(|| x.strip_prefix('〇')) {
        return if rest.is_empty() {
            Some(0)
        } else {
            digit(rest)
        };
    }
    if x == "两" {
        return Some(2);
    }
    if let Some((a, b)) = x.split_once('十') {
        return Some(
            (if a.is_empty() { 1 } else { digit(a)? }) * 10
                + if b.is_empty() { 0 } else { digit(b)? },
        );
    }
    digit(x)
}
fn duration(x: &str) -> Option<i64> {
    for (unit, k) in [("分钟", 60), ("小时", 3600), ("秒", 1)] {
        if let Some(v) = x.strip_suffix(unit) {
            return number(v.trim_end_matches('个'))
                .map(|n| n * k)
                .filter(|n| (1..=31536000).contains(n));
        }
    }
    None
}
fn calendar(q: &str, now: i64) -> Option<(i64, String, String)> {
    // 钟点和标题必须独立解析，防止错误的分钟部分被回退成标题。
    static CLOCK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(今天|明天|后天|每天|工作日|月底|下?周[一二三四五六日]|[0-9]{4}-[0-9]{2}-[0-9]{2})(早上|上午|下午|晚上)?([0-9一二三四五六七八九十两]+)(?:点(半|一刻|三刻|[0-9]{1,2}分?|[零〇一二三四五六七八九十两]+分|钟)?|[:：]([0-9]{2}))(.*)$").unwrap()
    });
    let m = CLOCK.captures(q)?;
    let today = Local.timestamp_opt(now, 0).single()?.date_naive();
    let day = &m[1];
    let mut repeat = String::new();
    let mut date = match day {
        "今天" => today,
        "明天" => today.succ_opt()?,
        "后天" => today.checked_add_days(Days::new(2))?,
        "每天" | "工作日" => {
            repeat = day.into();
            today
        }
        "月底" => today
            .checked_add_days(Days::new(32 - today.day() as u64))?
            .with_day(1)?
            .pred_opt()?,
        d if d.starts_with("下周") => today.checked_add_days(Days::new(
            7 - today.weekday().num_days_from_monday() as u64
                + "一二三四五六日".chars().position(|c| d.ends_with(c))? as u64,
        ))?,
        d if d.starts_with('周') => today.checked_add_days(Days::new(
            ("一二三四五六日".chars().position(|c| d.ends_with(c))? as u64 + 7
                - today.weekday().num_days_from_monday() as u64)
                % 7,
        ))?,
        _ => NaiveDate::parse_from_str(day, "%Y-%m-%d").ok()?,
    };
    let mut h = number(&m[3])?;
    if let Some(period) = m.get(2) {
        if !(1..=12).contains(&h) || (period.as_str() == "晚上" && h == 12) {
            return None;
        }
        if matches!(period.as_str(), "下午" | "晚上") && h < 12 {
            h += 12;
        }
    }
    let min = match m.get(4).or_else(|| m.get(5)).map(|s| s.as_str()) {
        Some("一刻") => 15,
        Some("三刻") => 45,
        Some("半") => 30,
        Some("钟") | None => 0,
        Some(s) => number(s.trim_end_matches('分'))?,
    };
    let rest = &m[6];
    let mut title = if let Some(text) = rest.strip_prefix("提醒我") {
        text.to_owned()
    } else if !repeat.is_empty()
        && !rest.contains("提醒我")
        && !rest.starts_with(|c: char| c.is_ascii_digit() || "分半:：".contains(c))
    {
        rest.into()
    } else {
        return None;
    };
    if day == "每天" && title.ends_with("，周末除外") {
        repeat = "工作日".into();
        title = title.trim_end_matches("，周末除外").into()
    }
    if title.is_empty() {
        return None;
    }
    for _ in 0..8 {
        let t = Local
            .from_local_datetime(&date.and_hms_opt(h.try_into().ok()?, min.try_into().ok()?, 0)?)
            .single()?
            .timestamp();
        if t > now && (repeat != "工作日" || date.weekday().number_from_monday() < 6) {
            return Some((t, title, repeat));
        }
        if repeat.is_empty() && !day.starts_with('周') {
            return None;
        }
        // 指定星期已过，下一次仍须落在同一星期。
        date = date.checked_add_days(Days::new(if day.starts_with('周') { 7 } else { 1 }))?;
    }
    None
}
fn reply(s: impl Into<String>) -> Value {
    json!({"text":s.into()})
}
fn receipt(t: &Task, now: i64) -> Value {
    json!({"text":format!("{}\n已存本机 · 仅 Lumi 运行且电脑唤醒时即时提醒，错过请查任务与提醒。",t.line(now)),"id":t.id,"rev":t.rev,"state":t.state,"focus":t.focus,"minutes":if t.total%60==0 {t.total/60}else{0}})
}
impl Book {
    fn record(&mut self, s: String) {
        self.log.insert(0, s);
        self.log.truncate(100)
    }
    fn reconcile(&mut self, now: i64, config: Option<&AppConfig>) -> bool {
        let mut changed = false;
        for t in &mut self.tasks {
            if !t.active() {
                continue;
            }
            if let Some((slot, id)) = &t.link
                && let Some(c) = config
            {
                let w = &c.widgets;
                if *slot >= w.slot_count()
                    || w.kind(*slot) != 7
                    || !w
                        .projected(*slot)
                        .todos
                        .iter()
                        .any(|x| x.id == *id && !x.done)
                {
                    t.state = "已取消".into();
                    t.pin = false;
                    t.rev += 1;
                    changed = true;
                    continue;
                }
            }
            if t.state == "待启动" && t.start.is_some_and(|s| s <= now) {
                t.state = if self.automation_paused || self.disabled || now >= t.due {
                    "已跳过"
                } else {
                    "运行中"
                }
                .into();
                t.rev += 1;
                changed = true;
            }
        }
        changed
    }
    #[cfg(test)]
    fn expire(&mut self, now: i64) -> usize {
        self.expire_checked(now, true)
    }
    fn expire_checked(&mut self, now: i64, links_ready: bool) -> usize {
        let mut lines = vec![];
        for t in &mut self.tasks {
            if t.state == "运行中" && t.due <= now && (links_ready || t.link.is_none()) {
                t.state = "待处理".into();
                t.rev += 1;
                lines.push(t.line(now));
            }
        }
        let n = lines.len();
        for line in lines {
            self.record(line)
        }
        n
    }
    fn list(&self, now: i64) -> Value {
        let mut ts = self.tasks.iter().collect::<Vec<_>>();
        ts.sort_by_key(|t| (!t.active(), t.due));
        let lines = ts.iter().map(|t| t.line(now)).collect::<Vec<_>>();
        let header = format!(
            "任务与提醒 · 计时{} · 自动化{}\n{}仅在 Lumi 运行且电脑唤醒时即时提醒。",
            if self.disabled { "关闭" } else { "允许" },
            if self.automation_paused {
                "暂停"
            } else {
                "开启"
            },
            if lines.is_empty() {
                "暂无任务。"
            } else {
                "选择任务进行管理。"
            }
        );
        json!({"text":header,"rows":lines})
    }
    fn run(&mut self, v: &Value, now: i64) -> Result<Value, String> {
        let raw = v["q"].as_str().ok_or("指令无效")?;
        let q = raw.replace(' ', "");
        let q = q.as_str();
        if q.len() > 512
            || q.contains(['\n', '\r', '“', '”', '？', '?', '‘', '’'])
            || ["如果", "不要", "别提醒", "假如", "比如"]
                .iter()
                .any(|x| q.contains(x))
        {
            return Err("未执行，请单独输入明确指令".into());
        }
        match q {
            "任务与提醒" | "查看提醒" | "查看计时" => return Ok(self.list(now)),
            "操作记录" => return Ok(reply(format!("操作记录\n{}", self.log.join("\n")))),
            "暂停全部自动化" | "恢复自动化" => {
                self.automation_paused = q.starts_with("暂停");
                return Ok(self.list(now));
            }
            "允许计时" | "禁止计时" => {
                self.disabled = q == "禁止计时";
                return Ok(self.list(now));
            }
            _ => (),
        }
        let mut focus = false;
        let mut hide = false;
        let mut scheduled = None;
        let mut link = None;
        let create = if let Some(rest) = raw.strip_prefix("自动专注 ") {
            let (after, length) = rest
                .split_once(" 后 ")
                .ok_or("例如 自动专注 10分钟 后 45分钟")?;
            let start = now + duration(after).ok_or("开始时间无效")?;
            if self.automation_paused {
                return Err("自动化已暂停".into());
            }
            focus = true;
            scheduled = Some(start);
            Some((
                start + duration(length).ok_or("时长无效")?,
                "自动专注结束，请休息".to_owned(),
                String::new(),
            ))
        } else if let Some(rest) = raw.strip_prefix("关联待办 ") {
            let parts = rest.split_whitespace().collect::<Vec<_>>();
            if parts.len() != 3 {
                return Err("例如 关联待办 7 1 20分钟".into());
            }
            let slot = parts[0].parse::<usize>().map_err(|_| "组件编号无效")?;
            let index = parts[1]
                .parse::<usize>()
                .ok()
                .and_then(|n| n.checked_sub(1))
                .ok_or("行号无效")?;
            let d = duration(parts[2]).ok_or("时间无效")?;
            let p = AppConfig::path().map_err(|_| "设置不可用")?;
            let old = AppConfig::load(&p).map_err(|_| "读取待办失败")?;
            let mut cfg = old.clone();
            let w = &mut cfg.widgets;
            if slot >= w.slot_count() || w.kind(slot) != 7 {
                return Err("待办列表不存在".into());
            }
            let list = if slot == 7 {
                &mut w.todos
            } else {
                &mut w.instances[slot - lumi_core::desktop_layout::COUNT].todos
            };
            let item = list
                .get(index)
                .filter(|t| !t.done)
                .ok_or("待办不存在或已完成")?;
            let title = item.text.clone();
            let fingerprint = serde_json::to_string(&list).map_err(|_| "读取待办失败")?;
            if v["confirmed"] != true {
                return Ok(
                    json!({"text":format!("为组件{slot}的「{title}」设置 {} 后提醒？完成待办会取消提醒。",parts[2]),"confirm":true,"snapshot":fingerprint}),
                );
            }
            if v["snapshot"] != fingerprint {
                return Err("列表已变更，请重新预览".into());
            }
            if self.disabled {
                return Err("计时已关闭".into());
            }
            for (i, t) in list.iter_mut().enumerate() {
                if t.id.is_empty() {
                    t.id = format!("{}-{i}", v["key"].as_str().unwrap_or_default())
                }
            }
            link = Some((slot, list[index].id.clone()));
            if old != cfg {
                cfg.save_assistant(&p, &old).map_err(|e| e.to_string())?
            }
            Some((now + d, title, String::new()))
        } else if let Some((s, title)) = q.split_once("后提醒我") {
            duration(s).map(|d| (now + d, title.to_string(), String::new()))
        } else if let Some(s) = q.strip_prefix("计时") {
            duration(s).map(|d| (now + d, "计时".into(), String::new()))
        } else if let Some(s) = q.strip_prefix("专注") {
            focus = true;
            hide = s.ends_with("，隐藏天气");
            duration(s.trim_end_matches("，隐藏天气"))
                .map(|d| (now + d, "专注结束，休息一下".into(), String::new()))
        } else {
            calendar(q, now)
        };
        if let Some((due, mut title, repeat)) = create {
            // 时间解析忽略空格，但事项中的英文词组、编号必须和预览一致。
            if link.is_none()
                && !focus
                && let Some((_, original)) = raw.split_once("提醒我")
            {
                let original = original.trim();
                if original.replace(' ', "") == title {
                    title = original.to_owned();
                }
            }
            if due <= now || due - now > 31536000 || title == "提醒我" {
                return Err("请指定一年内的未来时间和提醒内容".into());
            }
            if self.disabled {
                return Err("计时已关闭，请先允许计时".into());
            }
            if title.is_empty() || title.chars().count() > 100 || self.tasks.len() >= 100 {
                return Err("请检查标题或先清理任务（上限 100 条）".into());
            }
            if focus && self.tasks.iter().any(|t| t.focus && t.active()) {
                return Err("请先结束当前专注".into());
            }
            if focus && v["confirmed"] != true {
                return Ok(
                    json!({"text":format!("{} · {} 开始，{} 提醒休息，岛上显示倒计时。结束后恢复临时隐藏项。确认执行？",raw,time(scheduled.unwrap_or(now)),time(due)),"confirm":true}),
                );
            }
            let mut extra = "";
            if hide {
                let cfg = AppConfig::path()
                    .ok()
                    .and_then(|p| AppConfig::load(&p).ok())
                    .ok_or("无法检查天气组件")?;
                if !cfg.widgets.enabled
                    || !cfg.widgets.weather_enabled
                    || cfg.widgets.card(5).locked
                    || cfg
                        .widgets
                        .instances
                        .iter()
                        .any(|i| i.kind == 5 && i.enabled)
                {
                    hide = false;
                    extra = "天气已锁定、隐藏或存在多个实例，仅启动计时。"
                }
            }
            self.next += 1;
            let t = Task {
                id: self.next,
                rev: 1,
                title,
                due,
                total: due - now,
                left: None,
                state: if scheduled.is_some() {
                    "待启动"
                } else {
                    "运行中"
                }
                .into(),
                pin: focus,
                repeat,
                focus,
                hide,
                start: scheduled,
                link,
            };
            let mut r = receipt(&t, now);
            if !extra.is_empty() {
                r["text"] = json!(format!("{}\n{extra}", r["text"].as_str().unwrap()))
            }
            self.tasks.push(t);
            return Ok(r);
        }
        let (id, op) = if let Some(s) = raw.strip_prefix('#') {
            let (a, b) = s.split_once(' ').ok_or("请输入 #编号 操作")?;
            (Some(a.parse::<u64>().map_err(|_| "编号无效")?), b.trim())
        } else {
            (v["id"].as_u64(), q)
        };
        let mut it = self.tasks.iter_mut().filter(|t| {
            id.map_or(t.active() && (op != "结束专注" || t.focus), |i| {
                i == t.id
            })
        });
        let Some(t) = it.next() else {
            return Err("没有匹配任务。请指定时间，如明天15:00提醒我取快递。".into());
        };
        if it.next().is_some() {
            return Ok(self.list(now));
        }
        if op == "查看" || op == "还剩多久" {
            return Ok(receipt(t, now));
        }
        if v["id"] == t.id
            && v["rev"] != t.rev
            && !(t.state == "待处理"
                && op.ends_with("后再叫我")
                && v["rev"].as_u64().and_then(|r| r.checked_add(1)) == Some(t.rev))
        {
            return Err("任务已变化，请用 #编号 查看 后重试".into());
        }
        if op == "删除" && v["confirmed"] != true {
            return Ok(
                json!({"text":format!("删除「{}」及其后续提醒？操作记录仍保留。",t.title),"confirm":true,"rev":t.rev,"id":t.id}),
            );
        }
        if op == "删除" {
            let id = t.id;
            self.tasks.retain(|x| x.id != id);
            return Ok(reply("已删除"));
        }
        if op == "结束专注" && !t.focus {
            return Err("请选择专注任务".into());
        }
        if op == "跳过本次" && t.repeat.is_empty() {
            return Err("仅周期提醒可跳过本次".into());
        }
        if t.state == "待启动" && !matches!(op, "取消" | "结束专注") {
            return Err("任务尚未启动".into());
        }
        if !t.active() {
            return Err("任务已经结束".into());
        }
        match op {
            "暂停" if t.state == "运行中" && t.due > now => {
                t.left = Some(t.due - now);
                t.state = "暂停".into()
            }
            "继续" | "恢复" if t.state == "暂停" => {
                t.due = now + t.left.take().unwrap();
                t.state = "运行中".into()
            }
            "取消" | "取消计时" | "把它停了" | "结束专注" => {
                t.state = "已取消".into();
                t.pin = false
            }
            "完成" | "跳过本次" => t.advance(now)?,
            s if s.starts_with("改期") => {
                let (due, title, repeat) =
                    calendar(&format!("{}提醒我改期", s.trim_start_matches("改期")), now)
                        .ok_or("例如：改期明天15:00")?;
                if title != "改期" || !repeat.is_empty() || due - now > 31536000 {
                    return Err("请指定一年内的单次改期时间".into());
                }
                if !t.repeat.is_empty() {
                    return Err("周期提醒请重建规则，临时延后请在到期后使用再叫我".into());
                }
                t.due = due;
                t.total = due - now;
                t.left = None;
                t.state = "运行中".into()
            }
            "放岛上" => t.pin = true,
            "移出岛" => t.pin = false,
            s if s.starts_with("再加") && t.state != "待处理" => {
                let d = duration(&s["再加".len()..]).ok_or("请指定延长时长")?;
                let total = t
                    .total
                    .checked_add(d)
                    .filter(|n| *n <= 31536000)
                    .ok_or("延长后总时长不能超过一年")?;
                t.total = total;
                if let Some(l) = &mut t.left {
                    *l += d
                } else {
                    t.due += d
                }
            }
            s if s.ends_with("后再叫我") && t.state == "待处理" => {
                let d = duration(s.trim_end_matches("后再叫我")).ok_or("请指定延后时长")?;
                if !t.repeat.is_empty() {
                    t.start.get_or_insert(t.due);
                }
                t.due = now + d;
                t.total = d;
                t.state = "运行中".into()
            }
            s if s.starts_with("改成") || s.starts_with("从现在开始计") => {
                let d = duration(
                    s.trim_start_matches("改成")
                        .trim_start_matches("从现在开始计"),
                )
                .ok_or("时长无效")?;
                let remain = if s.starts_with("改成") {
                    d - t.total + t.left.unwrap_or(t.due - now)
                } else {
                    d
                };
                if remain <= 0 {
                    return Err("已超过目标时长，请选择完成或重新计时".into());
                }
                t.total = d;
                t.due = now + remain;
                if t.left.is_some() {
                    t.left = Some(remain)
                } else {
                    t.state = "运行中".into()
                }
            }
            _ => return Err("请核对任务状态、日期和操作，未执行".into()),
        }
        t.rev += 1;
        Ok(receipt(t, now))
    }
}

fn commit(path: &Path, b: &Book) -> Result<(), String> {
    let data = serde_json::to_vec(b).map_err(|_| "无法编码任务")?;
    if path.exists() {
        let old = std::fs::read(path).map_err(|_| "读取任务失败")?;
        AppConfig::atomic_write(&path.with_extension("bak"), &old).map_err(|_| "备份失败")?
    }
    AppConfig::atomic_write(path, &data).map_err(|_| "保存失败，原任务未改动".into())
}
fn execute(b: &mut Book, path: &Path, v: Value, now: i64) -> Result<Value, String> {
    let key = v["key"]
        .as_str()
        .filter(|s| s.len() <= 96 && !s.is_empty())
        .ok_or("缺少请求标识")?
        .to_owned();
    // 不持久化预览中用于比较的整份桌面列表、模型渠道或人格信息。
    let request = json!({"q":v["q"],"id":v["id"],"rev":v["rev"],"confirmed":v["confirmed"],"preview":v["preview"]});
    if let Some((_, old, r)) = b.receipts.iter().find(|x| x.0 == key) {
        return if old == &request {
            Ok(r.clone())
        } else {
            Err("重复标识与原操作不符".into())
        };
    }
    // 轻语请求标识以进程号和纳秒时间组成。回执已满时，早于整个窗口的请求必须先核对。
    let issued = |key: &str| {
        let (pid, ns) = key.split_once('-')?;
        pid.parse::<u32>().ok()?;
        ns.parse::<i64>().ok()
    };
    // 岛上完成事件自带任务修订号，独立使用修订校验。普通请求缺少可核对的时间时保守拒绝。
    let island_completion = v["q"] == "完成"
        && v["id"].is_u64()
        && v["rev"].is_u64()
        && key == format!("island-{}-{}", v["id"], v["rev"]);
    if b.receipts.len() >= 128
        && !island_completion
        && issued(&key).is_none_or(|at| {
            b.receipts
                .iter()
                .filter_map(|(k, _, _)| issued(k))
                .min()
                .is_some_and(|first| at <= first)
        })
    {
        return Err("请求已超出核对范围，请先查看任务与提醒，未重复执行".into());
    }
    let mut next = b.clone();
    let mut r = next.run(&v, now)?;
    if r["id"].is_u64()
        && r["confirm"] != true
        && AppConfig::path()
            .ok()
            .and_then(|p| AppConfig::load(&p).ok())
            .is_some_and(|cfg| !cfg.island.enabled)
    {
        r["text"] = json!(format!(
            "{}\n灵动岛已关闭，请在任务与提醒查看，或输入「开启灵动岛」。",
            r["text"].as_str().unwrap_or_default()
        ));
    }
    // 按实际状态变化决定是否提交。事项标题也可能以“ 查看”结尾，不能用指令后缀判断只读。
    if b.tasks == next.tasks
        && b.next == next.next
        && b.disabled == next.disabled
        && b.automation_paused == next.automation_paused
    {
        return Ok(r);
    }
    next.record(format!(
        "{} · {}",
        time(now),
        r["text"]
            .as_str()
            .unwrap_or("")
            .lines()
            .next()
            .unwrap_or("")
    ));
    next.receipts.insert(0, (key, request, r.clone()));
    next.receipts.truncate(128);
    commit(path, &next)?;
    *b = next;
    Ok(r)
}
fn endpoint() -> Option<String> {
    #[cfg(test)]
    if std::env::var_os("LUMI_TEST_DESKTOP_HOST").is_some() {
        return Some(format!(
            r"\\.\pipe\lumi-assistant-desktop-{}",
            std::process::id()
        ));
    }
    management_name()
        .ok()
        .map(|s| s.replace("extensions", "assistant-v1"))
}

/// 恢复时唤醒等待连接的任务线程，避免仍等睡眠前的相对超时。只连接本进程，不提交任务。
pub fn resumed() {
    std::thread::spawn(|| {
        if let Some(name) = endpoint() {
            let _ = Pipe::open(&name, Some(std::process::id()));
        }
    });
}

pub fn start(events: EventSink) {
    std::thread::spawn(move || {
        let path = AppConfig::data_dir().join("assistant-v1.json");
        let mut book = match std::fs::read(&path) {
            Ok(data) => serde_json::from_slice::<Book>(&data).ok().filter(|b| {
                b.version == 1
                    && b.tasks
                        .iter()
                        .all(|t| t.id <= b.next && (t.state != "暂停" || t.left.is_some()))
            }),
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && !path.with_extension("bak").exists() =>
            {
                Some(Book {
                    version: 1,
                    ..Default::default()
                })
            }
            _ => None,
        };
        let Some(endpoint) = endpoint() else { return };
        let Ok(mut pipe) = Pipe::listen(&endpoint) else {
            return;
        };
        let mut controls = controls::Controls::default();
        let mut last = None;
        let mut approvals =
            std::collections::HashMap::<String, (String, std::time::Instant)>::new();
        let mut incoming: Option<Value> = None;
        loop {
            let now = Local::now().timestamp();
            let mut delay: i64 = 30;
            if let Some(b) = &mut book {
                let mut msg = None;
                if MANUAL.load(Ordering::Acquire) {
                    let mut next = b.clone();
                    for t in &mut next.tasks {
                        if t.hide {
                            t.hide = false;
                        }
                    }
                    next.record("天气已手动调整，退出专注控制".into());
                    if commit(&path, &next).is_ok() {
                        *b = next;
                        MANUAL.store(false, Ordering::Release);
                    }
                }
                let linked = b.tasks.iter().any(|t| t.active() && t.link.is_some());
                let cfg = linked
                    .then(|| {
                        AppConfig::path()
                            .ok()
                            .and_then(|p| AppConfig::load(&p).ok())
                    })
                    .flatten();
                if linked {
                    delay = 5
                }
                if linked || b.tasks.iter().any(|t| t.state == "待启动") {
                    let mut next = b.clone();
                    if next.reconcile(now, cfg.as_ref()) && commit(&path, &next).is_ok() {
                        *b = next
                    }
                    if let Some(s) = b
                        .tasks
                        .iter()
                        .filter(|t| t.state == "待启动")
                        .filter_map(|t| t.start)
                        .min()
                    {
                        delay = delay.min((s - now).max(1))
                    }
                }
                if b.tasks.iter().any(|t| t.state == "运行中" && t.due <= now) {
                    let mut next = b.clone();
                    let target = next
                        .tasks
                        .iter()
                        .find(|t| t.state == "运行中" && t.due <= now)
                        .map(|t| (t.id, t.rev + 1));
                    let n = next.expire_checked(now, cfg.is_some());
                    let target = target.filter(|(id, rev)| {
                        next.tasks
                            .iter()
                            .any(|t| t.id == *id && t.rev == *rev && t.state == "待处理")
                    });
                    if n > 0 && commit(&path, &next).is_ok() {
                        *b = next;
                        msg = Some((
                            format!("计时结束 · {n} 条待处理"),
                            if n == 1 { target } else { None },
                        ))
                    }
                }
                let hide = b
                    .tasks
                    .iter()
                    .any(|t| t.hide && t.state == "运行中" && t.due > now);
                let hide = hide && !MANUAL.load(Ordering::Acquire);
                let changed = HIDE.swap(hide, Ordering::AcqRel) != hide;
                let running = || b.tasks.iter().filter(|t| t.state == "运行中");
                if let Some(d) = running().map(|t| t.due).min() {
                    delay = delay.min((d - now).clamp(1, 30))
                }
                let pinned = running().filter(|t| t.pin).min_by_key(|t| t.due).map(|t| {
                    delay = 1;
                    let d = (t.due - now).max(0);
                    format!("{:02}:{:02}", d / 60, d % 60)
                });
                if last != pinned {
                    last = pinned.clone();
                    events.send(LumiEvent::AssistantTimer(pinned));
                }
                if changed || msg.is_some() {
                    if msg.is_some() {
                        *NOTICE.lock().unwrap() = msg;
                    }
                    events.send(LumiEvent::AssistantUpdate)
                }
            }
            let timeout = Duration::from_secs(2);
            if let Some(v) = incoming.take() {
                let res = if v["q"]
                    .as_str()
                    .is_none_or(|q| q.len() > 512 || q.chars().any(char::is_control))
                    || v["key"]
                        .as_str()
                        .is_none_or(|k| k.is_empty() || k.len() > 96)
                {
                    Err("请求内容无效或过长".into())
                } else if let Some(r) = controls.handle(&v, &events) {
                    r
                } else if let Some(b) = &mut book {
                    let link = v["q"].as_str().is_some_and(|q| q.starts_with("关联待办 "))
                        && v["confirmed"] == true;
                    let q = v["q"].as_str().unwrap_or_default().to_string();
                    let key = v["key"].as_str().unwrap_or_default().to_string();
                    approvals.retain(|_, (_, at)| at.elapsed().as_secs() < 120);
                    let replay = b.receipts.iter().any(|(k, _, _)| k == &key);
                    let confirmed = v["confirmed"] == true;
                    let preview = v["preview"].as_str().unwrap_or_default();
                    let guarded = q.starts_with("专注")
                        || q.starts_with("自动专注 ")
                        || link
                        || q.ends_with(" 删除");
                    let r = if guarded
                        && confirmed
                        && !replay
                        && !approvals.get(preview).is_some_and(|(op, _)| op == &q)
                    {
                        Err("确认已过期，请重新预览".into())
                    } else {
                        execute(b, &path, v.clone(), now)
                    };
                    if r.as_ref().is_ok_and(|r| r["confirm"] == true) {
                        approvals.insert(key, (q, std::time::Instant::now()));
                    } else if r.is_ok() && confirmed {
                        approvals.remove(preview);
                    }
                    if link {
                        events.send(LumiEvent::ConfigChanged)
                    }
                    r
                } else {
                    Err("任务库损坏，已保留现场，请核对备份".into())
                };
                if let Ok(ref reply) = res
                    && let Some(id) = reply["id"].as_u64()
                {
                    let mut pending = NOTICE.lock().unwrap();
                    if pending.as_ref().is_some_and(|(_, target)| {
                        target.is_some_and(|(i, r)| i == id && reply["rev"] != r)
                    }) {
                        *pending = None
                    }
                }
                let _ = pipe.send(
                    &Message::success(1, res.unwrap_or_else(|e| json!({"text":e,"error":true}))),
                    timeout,
                );
                // 客户端读取后关闭连接。过早 DisconnectNamedPipe 会丢弃尚未读取的回执。
                let _ = pipe.receive(Duration::from_millis(500));
                pipe.disconnect();
                continue;
            }
            // 等待连接期间可能跨过到期点或整段睡眠。先回到循环顶部刷新并提交状态，
            // 再校验请求修订号，避免首个查询显示剩余零秒或把已到期任务暂停成负数。
            if let Ok(pid) = pipe.accept(Duration::from_secs(delay as u64))
                && verify_management_peer(pid).is_ok()
                && let Ok(Message::Call(call)) = pipe.receive(timeout)
                && call.method == "assistant.v1"
                && call.id == Some(1)
            {
                incoming = Some(call.params);
                continue;
            }
            pipe.disconnect();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(b: &mut Book, q: &str, now: i64) -> Value {
        b.run(&json!({"q":q}), now).unwrap()
    }
    #[test]
    fn clock_minutes_and_invalid_suffixes() {
        let now = Local::now().timestamp();
        for (time, minute) in [
            ("九点十五分", 15),
            ("九点零五分", 5),
            ("9：07", 7),
            ("九点钟", 0),
            ("九点半", 30),
        ] {
            let (due, title, _) = calendar(&format!("明天{time}提醒我出门"), now).unwrap();
            assert_eq!(
                Local
                    .timestamp_opt(due, 0)
                    .unwrap()
                    .format("%M")
                    .to_string(),
                format!("{minute:02}")
            );
            assert_eq!(title, "出门");
        }
        for bad in [
            "明天9:提醒我出门",
            "明天9:001提醒我喝水",
            "明天九点六十分提醒我出门",
            "明天九点左右提醒我出门",
            "明天上午15点提醒我出门",
            "每天九点提醒我",
        ] {
            assert!(calendar(bad, now).is_none(), "{bad}");
        }
    }
    #[test]
    fn edit_limits_leave_task_unchanged() {
        let now = Local::now().timestamp();
        let mut b = Book::default();
        run(&mut b, "计时31536000秒", now);
        let original = serde_json::to_value(&b).unwrap();
        for q in [
            "再加1秒",
            "改期2099-10-01 15:00",
            "改期每天九点",
            "改期明天9:01随便",
        ] {
            assert!(b.run(&json!({"q":q}), now).is_err(), "{q}");
            assert_eq!(serde_json::to_value(&b).unwrap(), original);
        }
    }
    #[test]
    fn timer_story() {
        let mut b = Book::default();
        run(&mut b, "20 分钟后提醒我关火", 0);
        run(&mut b, "再加十分钟", 180);
        run(&mut b, "放岛上", 240);
        assert_eq!(b.expire(1200), 0);
        assert_eq!(b.expire(1800), 1);
        assert_eq!(b.expire(1801), 0);
        assert!(b.run(&json!({"q":"完成","id":1,"rev":1}), 1810).is_err());
        run(&mut b, "五分钟后再叫我", 1860);
        assert_eq!(b.expire(2160), 1);
        run(&mut b, "完成", 2161);
        assert!(!b.tasks[0].active());
        assert_eq!(b.log.len(), 2)
    }
    #[test]
    fn pause_restore_and_total() {
        let mut b = Book::default();
        run(&mut b, "计时20分钟", 0);
        run(&mut b, "暂停", 300);
        let mut b: Book = serde_json::from_slice(&serde_json::to_vec(&b).unwrap()).unwrap();
        assert_eq!(b.expire(1500), 0);
        run(&mut b, "继续", 1800);
        assert_eq!(b.tasks[0].due, 2700);
        run(&mut b, "改成40分钟", 1800);
        assert_eq!(b.tasks[0].due, 3900);
        run(&mut b, "从现在开始计40分钟", 1800);
        assert_eq!(b.tasks[0].due, 4200)
    }
    #[test]
    fn overdue_after_restart_and_stale_selection() {
        let mut b = Book::default();
        let first = run(&mut b, "计时60秒", 0);
        run(&mut b, "计时120秒", 0);
        run(&mut b, "#2 暂停", 10);
        let mut b: Book = serde_json::from_value(serde_json::to_value(b).unwrap()).unwrap();
        assert_eq!(b.expire(86400), 1);
        assert_eq!(b.expire(86401), 0);
        assert_eq!(b.tasks[1].left, Some(110));
        let stale = json!({"q":"取消","id":first["id"],"rev":first["rev"]});
        assert!(b.run(&stale, 86402).is_err());
        assert_eq!(b.tasks[0].state, "待处理");
        run(&mut b, "#2 继续", 86403);
        assert_eq!(b.tasks[1].due, 86513);
    }
    #[test]
    fn disk_replay_and_failure() {
        let p = std::env::temp_dir()
            .join(format!(
                "lumi-timer-{}-{}",
                std::process::id(),
                Local::now().timestamp_nanos_opt().unwrap()
            ))
            .join("tasks.json");
        let mut b = Book {
            version: 1,
            ..Default::default()
        };
        let v = json!({"key":"one","q":"计时20分钟"});
        let r = execute(&mut b, &p, v.clone(), 0).unwrap();
        let mut b: Book = serde_json::from_slice(&std::fs::read(&p).unwrap()).unwrap();
        assert_eq!(execute(&mut b, &p, v, 300).unwrap(), r);
        assert!(execute(&mut b, &p, json!({"key":"one","q":"取消"}), 400).is_err());
        assert!(execute(&mut b, &p.join("bad"), json!({"key":"two","q":"取消"}), 400).is_err());
        assert_eq!(b.tasks.len(), 1);
        assert_eq!(b.tasks[0].state, "运行中");
        let v = json!({"key":"with-space","q":"90秒后提醒我打开 Project A 查看"});
        execute(&mut b, &p, v, 500).unwrap();
        let saved = std::fs::read(&p).unwrap();
        let restored: Book = serde_json::from_slice(&saved).unwrap();
        assert_eq!(restored.tasks[1].title, "打开 Project A 查看");
        execute(&mut b, &p, json!({"key":"read","q":"#2 查看"}), 510).unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), saved);
        b.receipts = (2..130)
            .map(|n| (format!("1-{n}"), Value::Null, Value::Null))
            .collect();
        assert!(execute(&mut b, &p, json!({"key":"one","q":"计时20分钟"}), 600).is_err());
        assert!(execute(&mut b, &p, json!({"key":"1-1","q":"计时20分钟"}), 600).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), saved);
        std::fs::remove_file(p.with_extension("bak")).unwrap();
        std::fs::remove_file(&p).unwrap();
        std::fs::remove_dir(p.parent().unwrap()).unwrap()
    }
    #[test]
    fn replay_eviction_on_disk() {
        let p = std::env::temp_dir().join(format!(
            "lumi-replay-{}.json",
            Local::now().timestamp_nanos_opt().unwrap()
        ));
        let mut b = Book {
            version: 1,
            ..Default::default()
        };
        let req = json!({"key":"55-100","q":"计时20分钟"});
        execute(&mut b, &p, req.clone(), 0).unwrap();
        for n in 101..229 {
            let op = if n % 2 == 1 { "放岛上" } else { "移出岛" };
            execute(&mut b, &p, json!({"key":format!("55-{n}"),"q":op}), n).unwrap();
        }
        let bytes = std::fs::read(&p).unwrap();
        let mut restored: Book = serde_json::from_slice(&bytes).unwrap();
        assert!(execute(&mut restored, &p, req, 300).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), bytes);
        assert_eq!(restored.tasks.len(), 1);
        execute(
            &mut restored,
            &p,
            json!({"key":"55-301","q":"计时20分钟"}),
            301,
        )
        .unwrap();
        assert_eq!(restored.tasks.len(), 2);
        std::fs::remove_file(p.with_extension("bak")).unwrap();
        std::fs::remove_file(p).unwrap();
    }
    #[test]
    fn reserved_40_conflicts_after_reload() {
        for n in 1..=10 {
            let mut b = Book::default();
            run(&mut b, &format!("计时{n}分钟"), 100);
            run(&mut b, "暂停", 110);
            let bytes = serde_json::to_vec(&b).unwrap();
            for q in ["取消", "改成20分钟", "再加五分钟", "完成"] {
                let mut restored: Book = serde_json::from_slice(&bytes).unwrap();
                assert!(restored.run(&json!({"id":1,"rev":1,"q":q}), 120).is_err());
                assert_eq!(serde_json::to_vec(&restored).unwrap(), bytes);
            }
        }
    }
    #[test]
    fn cannot_pause_overdue_before_recovery() {
        let mut b = Book::default();
        run(&mut b, "计时3秒", 100);
        assert!(b.run(&json!({"q":"暂停"}), 104).is_err());
        assert_eq!(b.tasks[0].left, None);
        assert_eq!(b.expire(104), 1);
        assert_eq!(b.expire(105), 0);
    }
    #[test]
    fn calendar_review() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 30, 10, 0, 0)
            .unwrap()
            .timestamp();
        assert_eq!(
            calendar("周三九点提醒我交稿", now).unwrap().0,
            now + 7 * 86400 - 3600
        );
        assert!(calendar("明天晚上十二点提醒我关灯", now).is_none());
        for (q, days, minutes) in [
            ("下周五早上九点一刻提醒我交稿", 9, 15),
            ("月底九点三刻提醒我交稿", 1, 45),
        ] {
            assert_eq!(
                calendar(q, now).unwrap().0,
                now + days * 86400 - 3600 + minutes * 60
            );
        }
        let mut b = Book::default();
        run(&mut b, "每天10:01提醒我交稿", now);
        b.expire(now + 60);
        run(&mut b, "五分钟后再叫我", now + 60);
        b.expire(now + 360);
        run(&mut b, "完成", now + 360);
        assert_eq!(b.tasks[0].due, now + 86460);
    }
    #[test]
    fn calendar_weekdays() {
        let now = Local
            .with_ymd_and_hms(2026, 12, 25, 10, 0, 0)
            .unwrap()
            .timestamp();
        let mut b = Book::default();
        run(&mut b, "每天九点喝水，周末除外", now);
        assert_eq!(
            b.tasks[0].due,
            Local
                .with_ymd_and_hms(2026, 12, 28, 9, 0, 0)
                .unwrap()
                .timestamp()
        );
        assert!(calendar("明天25:70提醒我出门", now).is_none());
        assert!(calendar("周五下午三点提醒我交稿", now).is_some());
    }
    #[test]
    fn automation_once_and_pause() {
        for paused in [true, false] {
            let mut b = Book::default();
            let q = "自动专注 10分钟 后 45分钟";
            assert_eq!(run(&mut b, q, 0)["confirm"], true);
            assert!(b.tasks.is_empty());
            b.run(&json!({"q":q,"confirmed":true}), 0).unwrap();
            b.automation_paused = paused;
            assert!(!b.reconcile(599, None));
            assert!(b.reconcile(600, None));
            assert!(!b.reconcile(601, None));
            assert_eq!(b.expire(3300), usize::from(!paused));
            assert_eq!(b.tasks.len(), 1)
        }
    }
    #[test]
    fn linked_done_cannot_rearm() {
        let mut b = Book::default();
        run(&mut b, "计时1分钟", 0);
        b.tasks[0].link = Some((7, "abc".into()));
        let mut c = AppConfig::default();
        c.widgets.todos.push(lumi_core::desktop_layout::Todo {
            id: "abc".into(),
            text: "同名".into(),
            done: true,
        });
        assert!(b.reconcile(59, Some(&c)));
        c.widgets.todos[0].done = false;
        assert!(!b.reconcile(61, Some(&c)));
        assert_eq!(b.expire(62), 0)
    }
}

#[cfg(test)]
mod transport_tests {
    use super::*;
    #[test]
    #[ignore = "需要独立临时目录，配合桌面验收客户端使用"]
    fn desktop_host() {
        assert!(std::env::var_os("LUMI_TEST_DESKTOP_HOST").is_some());
        assert!(
            AppConfig::data_dir()
                .join(".assistant-desktop-test")
                .is_file()
        );
        AppConfig::default()
            .save(&AppConfig::path().unwrap())
            .unwrap();
        start(EventSink::new(0));
        println!("desktop-ready");
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if line == "resume" {
                resumed();
                println!("receipt true");
            }
            if line == "notice" {
                println!("receipt {}", json!(notice()));
            }
        }
    }
    #[test]
    fn assistant_client() {
        let Ok(name) = std::env::var("LUMI_TEST_ASSISTANT_PIPE") else {
            return;
        };
        let mut pipe = Pipe::open(&name, None).unwrap();
        let timeout = Duration::from_secs(5);
        let payload = json!({"key":"retry","q":"20分钟后提醒我关火"});
        pipe.send(&Message::call(Some(1), "assistant.v1", payload), timeout)
            .unwrap();
        if std::env::var_os("LUMI_TEST_DISCONNECT").is_none() {
            let Message::Success(result) = pipe.receive(timeout).unwrap() else {
                panic!()
            };
            assert_eq!(result.result["id"], 1)
        }
    }
    #[test]
    fn assistant_cross_process_disconnect() {
        let name = format!("{}-test-{}", management_name().unwrap(), std::process::id());
        let mut pipe = Pipe::listen(&name).unwrap();
        let timeout = Duration::from_secs(10);
        let path = std::env::temp_dir().join(format!(
            "lumi-assistant-pipe-{}.json",
            Local::now().timestamp_nanos_opt().unwrap()
        ));
        let mut book = Book {
            version: 1,
            ..Default::default()
        };
        for disconnect in [true, false] {
            let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", "assistant::transport_tests::assistant_client"])
                .env("LUMI_TEST_ASSISTANT_PIPE", &name);
            if disconnect {
                cmd.env("LUMI_TEST_DISCONNECT", "1");
            }
            let mut child = cmd.spawn().unwrap();
            let pid = pipe.accept(timeout).unwrap();
            assert_eq!(pid, child.id());
            verify_management_peer(pid).unwrap();
            let Message::Call(c) = pipe.receive(timeout).unwrap() else {
                panic!()
            };
            let r = execute(&mut book, &path, c.params, 0).unwrap();
            if !disconnect {
                pipe.send(&Message::success(1, r), timeout).unwrap()
            }
            assert!(child.wait().unwrap().success());
            pipe.disconnect();
        }
        assert_eq!(book.tasks.len(), 1);
        std::fs::remove_file(path).unwrap()
    }
}
