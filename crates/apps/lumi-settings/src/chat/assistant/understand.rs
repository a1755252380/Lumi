//! 本地理解只处理本轮用户输入。模型输出、插件描述、历史消息不进入此入口。
use super::*;
use regex::Regex;
use std::sync::LazyLock;

#[derive(Debug, PartialEq)]
pub(super) enum Decision {
    Chat,
    ClarifyApproval,
    Run(String),
    Ask(String, String),
    Info(String),
    Suggest(String, String),
    PlanPreview(super::plan::TwoStepPlan),
    OpenPrefs,
}
use Decision::*;

fn minutes(n: &str) -> Option<u32> {
    let n = n.trim_end_matches('个');
    if let Ok(i) = n.parse() {
        return Some(i);
    }
    let digit = |s: &str| {
        "零一二三四五六七八九"
            .chars()
            .position(|c| s == c.to_string())
            .map(|x| x as u32)
    };
    if n == "两" {
        return Some(2);
    }
    if let Some((a, b)) = n.split_once('十') {
        return Some(
            (if a.is_empty() { 1 } else { digit(a)? }) * 10
                + if b.is_empty() { 0 } else { digit(b)? },
        );
    }
    digit(n)
}
static SPAN: LazyLock<Regex> = LazyLock::new(|| {
    // 从大单位到小单位一次匹配，避免截取“1小时20分钟”的最后一段。
    Regex::new(concat!(
        r"半个?小时|一刻钟|([0-9一二三四五六七八九十两]+)个?",
        r"(?:半小时|(?:[.．]([0-9]{1,3}))?(小时|分钟|秒钟|秒)",
        r"(?:[零〇]?([0-9一二三四五六七八九十两]+)分(?:钟)?)?",
        r"(?:[零〇]?([0-9一二三四五六七八九十两]+)秒(?:钟)?)?)"
    ))
    .unwrap()
});
fn seconds(m: &regex::Captures<'_>) -> Option<u32> {
    match &m[0] {
        "半小时" | "半个小时" => return Some(1800),
        "一刻钟" => return Some(900),
        _ => (),
    }
    let whole = minutes(&m[1])?;
    let Some(unit) = m.get(3) else {
        return whole.checked_mul(3600)?.checked_add(1800);
    };
    let scale = match unit.as_str() {
        "小时" => 3600,
        "分钟" => 60,
        _ => 1,
    };
    let base = whole.checked_mul(scale)?;
    if let Some(frac) = m.get(2) {
        if m.get(4).is_some() || m.get(5).is_some() {
            return None;
        }
        // 只接受能精确换算成整秒的小数。
        let divisor = 10u32.pow(frac.len() as u32);
        let scaled = frac.as_str().parse::<u32>().ok()?.checked_mul(scale)?;
        if scaled % divisor != 0 {
            return None;
        }
        return base.checked_add(scaled / divisor);
    }
    let part = |i: usize, factor: u32| match m.get(i) {
        None => Some(0),
        Some(x) if scale > factor => minutes(x.as_str()).filter(|n| *n < 60).map(|n| n * factor),
        _ => None,
    };
    base.checked_add(part(4, 60)?)?.checked_add(part(5, 1)?)
}

pub(super) fn whole_duration(text: &str) -> Option<u32> {
    let m = SPAN.captures(text)?;
    if &m[0] != text {
        return None;
    }
    seconds(&m).filter(|s| (1..=31536000).contains(s))
}

pub(super) fn clock_reply(q: &str) -> Option<&str> {
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"^(?:早上|上午|下午|晚上)?[0-9一二三四五六七八九十两]+(?:点(?:半|一刻|三刻|钟|[0-9]{1,2}分?|[零〇一二三四五六七八九十两]+分)?|[:：][0-9]{2})$"
    ).unwrap()
    });
    // 两段都必须是独立钟点，禁止从任意聊天文本中取最后一个时间。
    for marker in ["，哦不，", "，不对，", "，改成", ",哦不,", ",不对,"] {
        if let Some((old, new)) = q.split_once(marker) {
            return (CLOCK.is_match(old) && CLOCK.is_match(new)).then_some(new);
        }
    }
    CLOCK.is_match(q).then_some(q)
}
// 意图识别使用紧凑文本，事项按原文尾部恢复空格。推断出的标题没有原文时保留推断值。
fn original_title<'a>(raw: &'a str, title: &'a str) -> &'a str {
    let source = raw.trim();
    let mut positions = source.char_indices().rev().filter(|(_, c)| *c != ' ');
    let mut start = source.len();
    for expected in title.chars().rev() {
        let Some((i, c)) = positions.next() else {
            return title;
        };
        if c != expected {
            return title;
        }
        start = i;
    }
    &source[start..]
}

fn trim(s: &str) -> &str {
    s.trim_matches([' ', '，', ',', '。', '！', '!', '吧', '啦', '呀', '哦'])
}
pub(super) fn understand(raw: &str, ctx: &Local, v: &Vault) -> Decision {
    if raw.len() > 1500
        && (super::local(raw)
            || raw.contains("备忘")
            || raw.contains("提醒")
            || raw.contains("计时")
            || raw.contains("待办"))
    {
        return Info("请精简为单条请求，内容未发送。".into());
    }
    // 先判定表达目的。带问号的操作、未决指代与转述只在本机澄清。
    let compact = raw.replace(' ', "");
    let task = [
        "叫我",
        "计时",
        "专注",
        "延后",
        "推迟",
        "待办",
        "改期",
        "定闹钟",
        "再加",
        "改成",
        "暂停",
        "提醒",
    ]
    .iter()
    .any(|x| compact.contains(x));
    if task && v.assistant_local && compact.contains(['“', '”', '‘', '’', '「', '」', '"'])
    {
        return Info("引用的内容没有执行，也没有发送。请单独输入指令。".into());
    }
    if task
        && (compact.contains(['？', '?'])
            || compact.ends_with('吗')
            || [
                "请勿",
                "勿在",
                "没说",
                "未说",
                "同事说",
                "说要",
                "怎么说",
                "什么意思",
                "想知道",
                "推迟一点",
                "先别",
                "别设置",
                "能否",
                "可不可以",
            ]
            .iter()
            .any(|s| compact.contains(s)))
    {
        return Info("没有执行。请单独说明要做的事、时间和任务。".into());
    }
    if task
        && (compact.contains("晚上十二点")
            || compact.contains("晚上12点")
            || compact.contains("晚上12:")
            || compact.contains("晚上12："))
    {
        return Info("请明确是哪一天的零点，例如「后天0:00提醒我关灯」。".into());
    }
    if task
        && (["顺便", "另加", "然后再", "再帮我", "同时把"]
            .iter()
            .any(|s| compact.contains(s))
            || compact.contains("提醒我")
                && compact.contains("待办")
                && compact.contains(['，', ',']))
    {
        match super::plan::parse_compound_reminder_todo(raw) {
            Some(super::plan::CompoundParse::Ready(draft)) => return PlanPreview(draft),
            Some(super::plan::CompoundParse::AskClock { key, prompt }) => return Ask(key, prompt),
            None => return Info("这句话包含多个操作，请分开发送。尚未执行。".into()),
        }
    }
    if raw.len() > 1500
        || raw.contains(['\n', '\r', '“', '”', '‘', '’', '"', '「', '」', '？', '?'])
        || [
            "假如",
            "如果",
            "举例",
            "比如",
            "他说",
            "她说",
            "他说过",
            "别人说",
            "朋友说",
            "我问过",
            "别设置",
            "别定",
            "我说过",
            "说过",
            "说了",
            "不想",
            "不需要",
            "不希望",
            "不用再",
            "不必",
            "无需",
            "不打算",
            "别在",
            "用不着",
            "别帮我",
            "别再",
            "别叫我",
            "假装",
            "示范",
            "例如",
            "我昨天说",
            "不要",
            "别给我",
            "不用提醒",
            "别提醒",
            "不要执行",
            "测试一下",
            "假设",
            "能不能举例",
        ]
        .iter()
        .any(|x| raw.contains(x))
    {
        return if raw.contains("记一下")
            || raw.starts_with("记住")
            || raw.contains("备忘")
            || raw.starts_with("AI解析 ")
            || raw.starts_with("更正记忆")
            || raw.starts_with("忘记")
        {
            Info("请单独发送要保存的内容。".into())
        } else {
            Chat
        };
    }
    if raw.starts_with("AI解析 ")
        || raw.starts_with('#')
        || raw.starts_with("关联待办 ")
        || raw.starts_with("自动专注 ")
    {
        return Run(raw.into());
    }

    let mut q = if compact.contains("提醒我") {
        compact.trim()
    } else {
        trim(&compact)
    };
    for prefix in [
        "小微",
        "微光",
        "Lumi",
        "麻烦你",
        "请你",
        "请",
        "帮我",
        "给我",
    ] {
        if let Some(rest) = q.strip_prefix(prefix) {
            q = if rest.contains("提醒我") {
                rest
            } else {
                trim(rest)
            }
        }
    }
    let recent = ctx.target.is_some_and(|x| x.2.elapsed().as_secs() < 300);
    let preview = ctx
        .preview
        .as_ref()
        .filter(|x| x.2.elapsed().as_secs() < 120);
    let expired = ctx.target.is_some() && !recent
        || ctx.preview.is_some() && preview.is_none()
        || ctx
            .follow
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed().as_secs() >= 300)
            && preview.is_none();
    if expired
        && !q.starts_with('#')
        && ([
            "改成",
            "改期",
            "改到",
            "再加",
            "延长",
            "再多给我",
            "算了，再多",
            "缩短",
            "从现在开始计",
            "再给我",
            "再延长",
        ]
        .iter()
        .any(|s| q.starts_with(s))
            || q.ends_with("后再叫我")
            || matches!(
                q,
                "暂停"
                    | "暂停计时"
                    | "暂停一下"
                    | "先停一下"
                    | "继续"
                    | "继续计时"
                    | "恢复"
                    | "恢复计时"
                    | "完成"
                    | "取消"
                    | "取消计时"
                    | "取消刚才的计时"
                    | "把它停了"
                    | "跳过本次"
                    | "放岛上"
                    | "移出岛"
                    | "这个帮我挂在上面"
                    | "把这个放岛上"
                    | "挂到岛上"
                    | "把它放到灵动岛上"
                    | "在灵动岛上显示"
                    | "删除任务"
            ))
        && preview.is_none()
    {
        return Info("原任务或预览已过期，请从任务与提醒重新选择。".into());
    }
    // 过期的答复仍然属于原来的对话，不能落入对另一条计时的取消操作。
    if preview.is_none()
        && (ctx.preview.is_some()
            || ctx
                .follow
                .as_ref()
                .is_some_and(|(_, at)| at.elapsed().as_secs() >= 300))
        && matches!(
            q,
            "取消"
                | "算了"
                | "确认"
                | "确认执行"
                | "确定"
                | "好"
                | "可以"
                | "好的"
                | "行"
                | "开始"
                | "就这样"
                | "就这么办"
                | "不用了"
                | "先不"
        )
    {
        return Info("上次请求已过期，未执行任何操作。请重新说明。".into());
    }
    if let Some((pending, _, _)) = preview {
        if matches!(
            q,
            "好的" | "好" | "行" | "确定" | "确认" | "可以" | "就这样" | "就这么办" | "开始"
        ) {
            // 口语应答可以接受本地专注预览。外发、开窗及持久化授权必须明确确认。
            if q != "确认"
                && (pending.starts_with("AI解析 ")
                    || pending.starts_with("插件窗口:")
                    || pending.starts_with("偏好:")
                    || pending.starts_with("记住")
                    || pending.ends_with(" 删除")
                    || ctx.channel["proposal"].is_string())
            {
                return ClarifyApproval;
            }
            return Run("确认执行".into());
        }
        if matches!(q, "算了" | "取消" | "先不" | "不用了") {
            return Info("已取消这次预览。".into());
        }
        if let Some(plan) = pending.strip_prefix("专注") {
            let length = plan.trim_end_matches("，隐藏天气");
            if matches!(q, "音乐留着" | "音乐继续放" | "别关音乐") {
                return Run(pending.clone());
            }
            if let Some((verb, value)) = ["再加", "再多给我", "延长", "改成", "改为", "缩短"]
                .iter()
                .find_map(|verb| q.strip_prefix(verb).map(|value| (*verb, value)))
            {
                let revised = whole_duration(length)
                    .zip(whole_duration(value))
                    .and_then(|(old, n)| match verb {
                        "改成" | "改为" => Some(n),
                        "缩短" => old.checked_sub(n),
                        _ => old.checked_add(n),
                    })
                    .filter(|s| (1..=31536000).contains(s));
                let Some(total) = revised else {
                    return Info("没有确定新的专注时长。请重新说明专注计划，未修改计时。".into());
                };
                let weather = if pending.ends_with("隐藏天气") {
                    "，隐藏天气"
                } else {
                    ""
                };
                return Run(format!("专注{total}秒{weather}"));
            }
            if matches!(q, "天气留着" | "保留天气" | "别隐藏天气" | "不用藏天气")
            {
                return Run(format!("专注{length}"));
            }
            if matches!(q, "天气也藏起来" | "把天气藏起来" | "隐藏天气") {
                return Run(format!("专注{length}，隐藏天气"));
            }
        }
    }
    if let Some((key, at)) = &ctx.follow
        && at.elapsed().as_secs() < 300
    {
        if matches!(q, "算了" | "取消") {
            return Info("好，这次不设置。".into());
        }
        if key == "focus"
            && let Some(n) = whole_duration(q)
        {
            return Run(format!("专注{n}秒"));
        }
        if key.starts_with("plan-clock:")
            && let Some(draft) = super::plan::complete_clock_followup(key, q)
        {
            return PlanPreview(draft);
        }
        if let Some(h) = clock_reply(q) {
            if let Some(day) = key.strip_prefix("move:") {
                if !recent {
                    return Info("请从任务与提醒重新选择要改期的任务。".into());
                }
                return Run(format!("改期{day}{h}"));
            }
            if let Some((day, what)) = key
                .strip_prefix("date:")
                .and_then(|rest| rest.split_once('|'))
            {
                return Run(format!("{day}{h}提醒我{what}"));
            }
        }
    }
    if let Some(active_plan) = &ctx.plan
        && active_plan.created_at.elapsed().as_secs() < 300
        && let Some(res) = super::plan::revise_pending_plan(active_plan, raw)
    {
        return match res {
            Ok(updated) => PlanPreview(updated),
            Err(msg) => Info(msg),
        };
    }
    match q {
        "取消刚才的计时" if recent => return Run("取消".into()),
        "取消刚才的计时" => return Info("请从任务与提醒选择要取消的计时。".into()),
        "助手设置" | "查看助手偏好" => return OpenPrefs,
        "你能做什么" | "助手能做什么" => {
            return Info(format!(
                "可以提醒你、管理待办、调整桌面、安排专注，也可以打开插件。\n{} · {} · 习惯建议{} · 主动建议{}\n说「助手设置」打开偏好面板，或直接说「仅本机处理」「开启习惯建议」「开启主动建议」等。",
                if v.assistant_local {
                    "仅本机处理助手请求"
                } else {
                    "联网解析前询问"
                },
                if v.assistant_no_plugins {
                    "插件已禁用"
                } else {
                    "打开插件前询问"
                },
                if v.assistant_learn {
                    "开启"
                } else {
                    "关闭"
                },
                if v.assistant_suggest {
                    "开启"
                } else {
                    "关闭"
                }
            ));
        }
        "仅本机处理" | "允许询问AI" | "禁止打开插件" | "允许打开插件" | "开启习惯建议"
        | "关闭习惯建议" | "开启主动建议" | "关闭主动建议" | "清除专注偏好" => {
            return Suggest(
                format!("偏好:{q}"),
                format!("要为当前人格保存「{q}」吗？关闭习惯建议会清除学习记录，保留手动默认时长。"),
            );
        }
        "我忙完了" | "忙完了" | "结束这次专注" | "不专注了" => {
            return Run("结束专注".into());
        }
        "现在还有多久" | "还要多久" | "还剩多少时间" | "还有多长时间" | "现在还剩多久" =>
        {
            return Run("还剩多久".into());
        }
        "今天有什么安排" | "我有哪些提醒" | "看看我的提醒" | "看看我的任务" =>
        {
            return Run("任务与提醒".into());
        }
        "撤销刚才的修改" | "把刚才的设置改回来" => return Run("撤销设置".into()),
        "有哪些插件" | "查看可用插件" | "能打开哪些插件" => {
            return Run("插件窗口:".into());
        }
        "切到深色模式" | "换成深色模式" => return Run("切换深色".into()),
        "切到浅色模式" | "换成浅色模式" => return Run("切换浅色".into()),
        "把这个放岛上"
        | "这个帮我挂在上面"
        | "挂到岛上"
        | "把它放到灵动岛上"
        | "在灵动岛上显示" => return Run("放岛上".into()),
        "先停一下" | "暂停一下" | "暂停计时" => return Run("暂停".into()),
        "恢复计时" | "继续计时" => return Run("继续".into()),
        "算了" | "继续" | "取消" | "完成" | "恢复" if !recent => return Chat,
        _ => (),
    }
    if q.starts_with("记住")
        || q.starts_with("记一下")
        || q.starts_with("更正记忆")
        || q.starts_with("忘记")
        || q.starts_with("删除备忘")
    {
        return Run(if super::local(raw) {
            raw.to_owned()
        } else {
            q.to_owned()
        });
    }
    if let Some(content) = q
        .strip_prefix("对了，")
        .filter(|s| s.starts_with("我不喜欢") || s.starts_with("我喜欢"))
    {
        return Suggest(
            format!("记住，{content}"),
            format!("要把「{content}」记在当前人格的个人记忆里吗？"),
        );
    }
    if let Some(rest) = q
        .strip_prefix("上次那个提醒改到")
        .or_else(|| q.strip_prefix("把刚才的提醒改到"))
        .or_else(|| q.strip_prefix("改到"))
    {
        if !rest.is_empty()
            && !rest.contains(['点', ':', '：'])
            && (matches!(rest, "今天" | "明天" | "后天")
                || rest.starts_with('周')
                || rest.starts_with("下周")
                || rest == "月底")
        {
            return Ask(format!("move:{rest}"), format!("{rest}几点提醒你？"));
        }
        if !recent {
            return Info("请从任务与提醒重新选择要改期的任务。".into());
        }
        return Run(format!("改期{rest}"));
    }
    if matches!(
        q,
        "这个时钟有点太大了" | "时钟太大了" | "把时钟缩小一点" | "时钟小一点"
    ) {
        return Run("调整时钟:缩小".into());
    }
    if matches!(q, "时钟大一点" | "把时钟放大一点" | "这个时钟太小了") {
        return Run("调整时钟:放大".into());
    }
    if matches!(
        q,
        "最近桌面看着有点乱，帮我收拾一下" | "整理桌面" | "桌面有点乱，收拾一下"
    ) {
        return Run("精简桌面".into());
    }
    if let Some(name) = q
        .strip_prefix("打开")
        .or_else(|| q.strip_prefix("启动插件"))
        .or_else(|| q.strip_prefix("调出插件"))
    {
        let name = name.trim_start_matches("插件").trim_end_matches("的窗口");
        if !name.is_empty()
            && name.len() <= 90
            && !name.contains(['，', ',', '。', '：', '/', '\\'])
        {
            return Run(format!("插件窗口:{name}"));
        }
    }
    if let Some(text) = raw
        .trim()
        .strip_prefix("帮我")
        .unwrap_or(raw.trim())
        .trim()
        .strip_prefix("把")
        .and_then(|s| {
            s.strip_suffix("加到待办里")
                .or_else(|| s.strip_suffix("加到待办"))
                .or_else(|| s.strip_suffix("加入待办清单"))
                .or_else(|| s.strip_suffix("列入待办"))
        })
    {
        return Run(format!("把{}加到待办", text.trim()));
    }
    // 同句改口只在前后均为完整时长且事项唯一时替换，禁止把第二个时长吞进标题。
    if let Some((initial, revised)) = ["，哦不，", "，不对，", "，改成", ",哦不,", ",不对,"]
        .iter()
        .find_map(|mark| raw.split_once(mark))
        && let Some((d, title)) = initial.split_once("后提醒我")
        && whole_duration(&d.replace(' ', "")).is_some()
        && !title.trim().is_empty()
        && SPAN.find(title).is_none()
        && let Some(n) = whole_duration(&revised.replace(' ', ""))
    {
        return Run(format!("{n}秒后提醒我{}", title.trim()));
    }
    if task && SPAN.find_iter(q).nth(1).is_some() {
        return Info("检测到多个时长，请明确一个时间，尚未执行。".into());
    }
    let span = SPAN.captures(q);
    if let Some(m) = &span
        && let Some(n) = seconds(m)
        && (1..=31536000).contains(&n)
    {
        let hit = m.get(0).unwrap();
        let before = trim(&q[..hit.start()]);
        let after = q[hit.end()..].trim_start_matches(['，', ',']);
        if (before.ends_with(|c: char| "0123456789.．负-−百千万零〇点分之到至~～".contains(c))
            || before.ends_with("或者")
            || before.ends_with("还是"))
            && !before.contains("提醒我")
        {
            return Info(
                "没有确定时长，请给出一个明确的时间，例如「一个半小时后提醒我出门」。".into(),
            );
        }
        if SPAN.find_iter(q).nth(1).is_none() {
            if after.is_empty() && matches!(before, "计时" | "改成" | "从现在开始计") {
                return Run(format!("{before}{n}秒"));
            }
            if matches!(
                before,
                "再多给我" | "再给我" | "延长" | "再加" | "算了，再多给我" | "再延长"
            ) && after.is_empty()
            {
                return Run(format!("再加{n}秒"));
            }
            if matches!(
                before,
                "以后专注都用" | "我每次专注都想用" | "默认专注" | "以后每次专注"
            ) && after.is_empty()
                && n % 60 == 0
                && n <= 14400
            {
                return Suggest(
                    format!("偏好:专注{}", n / 60),
                    format!("以后默认专注 {} 分钟吗？只对当前人格生效。", n / 60),
                );
            }
            if [
                "我想专心写",
                "我想专注",
                "专注",
                "我要写",
                "我想写",
                "开始专注",
                "我想专心工作",
            ]
            .contains(&before)
                && matches!(
                    after,
                    "" | "代码"
                        | "代码，把天气藏起来，结束后叫我休息"
                        | "隐藏天气"
                        | "把天气藏起来"
                        | "结束后叫我休息"
                        | "代码，结束后叫我休息"
                )
            {
                return Run(format!(
                    "专注{n}秒{}",
                    if after.contains("天气") {
                        "，隐藏天气"
                    } else {
                        ""
                    }
                ));
            }
            for marker in [
                "后提醒我",
                "后叫我",
                "后喊我",
                "叫我一下",
                "提醒我一下",
                "以后提醒我",
                "之后提醒我",
                "提醒我",
                "叫我",
                "后再叫我",
                "后再提醒我",
            ] {
                if matches!(marker, "提醒我" | "叫我" | "叫我一下" | "提醒我一下")
                    && !before.ends_with("过")
                    && !before.ends_with("过个")
                    && !before.is_empty()
                {
                    continue;
                }
                if let Some(title) = after.strip_prefix(marker) {
                    if !matches!(
                        before,
                        "" | "过" | "过个" | "过了" | "在" | "等" | "再过" | "请在"
                    ) && !((before.contains("煮")
                        || before.contains("炖")
                        || before.contains("烧水"))
                        && before.ends_with("过个"))
                    {
                        return Info("请单独说明提醒时间和事项，尚未执行。".into());
                    }
                    if marker.contains('再') && title.is_empty() {
                        return Run(format!("{n}秒后再叫我"));
                    }
                    let title = match title {
                        "" | "一下"
                            if before.contains("煮")
                                || before.contains("炖")
                                || before.contains("烧水") =>
                        {
                            "关火"
                        }
                        "" | "一下" if matches!(before, "" | "过" | "过个") => "计时结束",
                        "" | "一下" => before.trim_end_matches(['呢', '，', '过', '个']),
                        text => text,
                    };
                    if !title.is_empty() && !q.contains("别") && !q.contains("不想") {
                        // 语气词也可能属于真实标题（网吧、酒吧），从原文恢复完整尾部。
                        let title = raw
                            .split_once(marker)
                            .map(|(_, s)| s.trim())
                            .filter(|s| !s.is_empty() && *s != "一下")
                            .unwrap_or(title);
                        return Run(format!("{n}秒后提醒我{title}"));
                    }
                }
            }
        }
    }
    if matches!(
        q,
        "我想安静地写会儿代码" | "我想专心工作" | "我想专注一会儿" | "开始专注" | "开始专注模式"
    ) {
        return if let Some(n) = v.assistant_focus {
            Run(format!("专注{n}分钟"))
        } else {
            Ask("focus".into(), "想专注多久？可以直接说「半小时」。".into())
        };
    }
    for day in ["今天", "明天", "后天"] {
        if let Some(what) = q
            .strip_prefix(&format!("提醒我{day}"))
            .or_else(|| q.strip_prefix(&format!("{day}提醒我")))
            .or_else(|| q.strip_prefix(&format!("{day}出门的时候别让我忘了")))
        {
            if !what.is_empty() && !what.contains(['点', ':', '：']) {
                return Ask(
                    format!("date:{day}|{}", original_title(raw, what)),
                    format!("{day}几点提醒你{what}？"),
                );
            }
        }
    }
    if let Some(when) = q.strip_prefix("提醒我")
        && ["明天", "今天", "后天", "月底", "下周", "周"]
            .iter()
            .any(|p| when.starts_with(p))
    {
        static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^((?:今天|明天|后天|月底|下?周[一二三四五六日])(?:早上|上午|下午|晚上)?[0-9一二三四五六七八九十两]+(?:点(?:半|一刻|三刻|钟|[0-9]{1,2}分?|[零〇一二三四五六七八九十两]+分)?|[:：][0-9]{2}))(.*)$").unwrap()
        });
        if let Some(m) = CLOCK.captures(when) {
            let title = m[2].trim();
            if title.is_empty()
                || title.starts_with(|c: char| c.is_ascii_digit() || "分钟半:：".contains(c))
            {
                return Info("请核对钟点和事项，例如「明天九点十五分提醒我出门」。".into());
            }
            return Run(format!("{}提醒我{}", &m[1], original_title(raw, title)));
        }
    }
    // 原有明确语法保持离线可用。带自然语言修饰的模糊请求交给受限规划器。
    let ambiguous = [
        "帮我安排",
        "帮忙安排",
        "记得叫我",
        "到时候喊我",
        "记得提醒",
        "帮我定个",
        "麻烦提醒",
        "帮我规划",
        "放进待办",
        "提醒一下",
        "给我提个醒",
        "叫醒我",
        "喊我一下",
        "别让我忘了",
        "提醒下我",
        "帮我设个",
        "让我专心",
        "开始一段专注",
        "帮我记个待办",
        "多留点时间",
        "计时器往后推",
        "推迟",
        "延后",
        "把刚才那个延长",
    ]
    .iter()
    .any(|x| raw.contains(x));
    if (q.starts_with("下周") || q.starts_with("月底")) && q.contains("提醒我") {
        return Run(if raw.starts_with("下周") || raw.starts_with("月底") {
            raw.into()
        } else {
            q.into()
        });
    }
    if !ambiguous && super::local(raw) && !q.starts_with("提醒我") {
        return Run(raw.into());
    }
    if !ambiguous && super::local(q) && !q.starts_with("提醒我") {
        return Run(q.into());
    }
    if ambiguous
        || [
            "提醒我",
            "叫我一下",
            "安排一个专注",
            "定个闹钟",
            "帮我规划专注",
            "放进待办",
        ]
        .iter()
        .any(|x| q.contains(x))
    {
        return if v.assistant_local {
            Info("当前仅本机处理。请补充时间和事项，例如「明天九点提醒我交稿」。".into())
        } else {
            Run(format!("AI解析 {raw}"))
        };
    }
    if task && v.assistant_local {
        return Info("当前仅本机处理，请明确时间、任务或操作。".into());
    }
    Chat
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn followups_revise_only_the_requested_field() {
        let v = Vault::empty("test");
        let mut ctx = Local::default();
        ctx.follow = Some(("date:明天|带伞".into(), Instant::now()));
        for (q, h) in [
            ("八点半，哦不，九点", "九点"),
            ("8：05", "8：05"),
            ("八点，改成九点十五分", "九点十五分"),
        ] {
            assert_eq!(understand(q, &ctx, &v), Run(format!("明天{h}提醒我带伞")));
        }
        assert_eq!(clock_reply("我约了朋友，改成九点"), None);
        ctx.follow = Some(("move:周五".into(), Instant::now()));
        assert!(matches!(understand("九点", &ctx, &v), Info(_)));
        ctx.target = Some((1, 2, Instant::now()));
        assert_eq!(understand("九点", &ctx, &v), Run("改期周五九点".into()));
        ctx.follow = Some(("focus".into(), Instant::now()));
        assert_eq!(
            understand("一小时二十分", &ctx, &v),
            Run("专注4800秒".into())
        );
        ctx.follow = None;
        ctx.preview = Some(("专注3600秒，隐藏天气".into(), String::new(), Instant::now()));
        for (q, n) in [
            ("再加二十分钟", 4800),
            ("改成二十分钟", 1200),
            ("缩短二十分钟", 2400),
        ] {
            assert_eq!(understand(q, &ctx, &v), Run(format!("专注{n}秒，隐藏天气")));
        }
        for q in [
            "缩短1小时",
            "再加1小时60分钟",
            "再加1小时或20分钟",
            "改成0秒",
            "再加三分钟五分钟",
        ] {
            assert!(matches!(understand(q, &ctx, &v), Info(_)), "{q}");
        }
    }
    #[test]
    fn fixed_cases_300_dev_and_60_reserved() {
        let mut v = Vault::empty("fixed");
        v.assistant_local = true;
        let mut ctx = Local::default();
        let mut dev = 0;
        let mut reserved = 0;
        // 按整类场景分组，改口和缺参不与普通提醒共享模板。
        for n in 1..=20 {
            for (span, secs) in [
                (format!("{n}分钟"), 60 * n),
                (format!("{n}小时"), 3600 * n),
                (format!("{n}秒"), n),
                (format!("{n}小时15分钟"), 3600 * n + 900),
                (format!("{n}分钟30秒"), 60 * n + 30),
            ] {
                let raw = format!("{span}后提醒我核对 Project {n}");
                assert_eq!(
                    understand(&raw, &ctx, &v),
                    Run(format!("{secs}秒后提醒我核对 Project {n}")),
                    "{raw}"
                );
                dev += 1;
            }
            ctx.preview = Some(("专注1800秒，隐藏天气".into(), "p".into(), Instant::now()));
            for (verb, minutes) in [("改成", n), ("缩短", 30 - n), ("再加", 30 + n)] {
                let raw = format!("{verb}{n}分钟");
                assert_eq!(
                    understand(&raw, &ctx, &v),
                    Run(format!("专注{}秒，隐藏天气", minutes * 60)),
                    "{raw}"
                );
                dev += 1;
            }
            ctx.preview = None;
            let Ask(k, _) = understand("明天提醒我带伞", &ctx, &v) else {
                panic!()
            };
            ctx.follow = Some((k, Instant::now()));
            assert_eq!(
                understand(&format!("八点半，哦不，{n}点"), &ctx, &v),
                Run(format!("明天{n}点提醒我带伞"))
            );
            ctx.follow = None;
            reserved += 1;
            for prefix in ["我没说", "请勿在", "同事说", "我只是想知道"] {
                let raw = format!("{prefix}{n}分钟后提醒我核对文件");
                assert!(matches!(understand(&raw, &ctx, &v), Info(_)), "{raw}");
                dev += 1;
            }
            for raw in [
                format!("{n}分钟或半小时后提醒我出门"),
                format!("明天{n}分钟后提醒我带伞"),
            ] {
                assert!(matches!(understand(&raw, &ctx, &v), Info(_)), "{raw}");
                reserved += 1;
            }
        }
        for n in 1..=10 {
            assert!(matches!(
                understand(&format!("明天提醒我交第{n}份材料"), &ctx, &v),
                Ask(..)
            ));
            dev += 1;
            for action in ["todo", "calendar", "extend", "remind", "focus"] {
                assert!(
                    proposal(&json!({"action":action,"id":n,"seconds":60,"title":"核对"})).is_err()
                );
                dev += 1;
            }
        }
        assert_eq!((dev, reserved), (300, 60));
    }
    #[test]
    fn local_latency_sample() {
        let v = Vault::empty("bench");
        let ctx = Local::default();
        let inputs = [
            "明天提醒我带伞",
            "帮我再加十分钟",
            "十分钟后提醒我出门，哦不，二十分钟",
            "请勿在十分钟后提醒我交稿",
            "把 Project A 加到待办里",
            "一小时二十分后提醒我喝水",
        ];
        let measure = |i: usize| {
            let at = Instant::now();
            std::hint::black_box(understand(inputs[i % inputs.len()], &ctx, &v));
            at.elapsed()
        };
        let first = measure(0);
        for i in 0..inputs.len() {
            measure(i);
        }
        let mut times: Vec<_> = (0..1000).map(measure).collect();
        times.sort();
        println!("first={first:?}, warm p95={:?}", times[949]);
    }
    #[test]
    fn review_regressions() {
        let mut v = Vault::empty("test");
        v.assistant_local = true;
        let mut ctx = Local::default();
        for q in [
            "请勿在十分钟后提醒我交稿",
            "同事说十分钟后提醒我交稿是什么意思",
            "我没说十分钟后提醒我交稿",
            "明天晚上十二点提醒我关灯",
            "五分钟后提醒我开会，先别设置",
            "我只是想知道十分钟后提醒我喝水怎么说",
            "把它推迟一点",
            "提醒我明天9点去上海？",
            "能帮我把这条提醒延后吗",
            "明天十分钟后提醒我带伞",
            "明天9点提醒我带伞，顺便把买电池加到待办，再帮我把牛奶加到待办",
        ] {
            assert!(matches!(understand(q, &ctx, &v), Info(_) | Ask(..)), "{q}");
        }
        for q in [
            "十分钟后提醒我出门，顺便把牛奶列入待办",
            "十分钟后提醒我出门，另加待办取快递",
        ] {
            assert!(matches!(understand(q, &ctx, &v), PlanPreview(_)), "{q}");
        }
        for (q, cmd) in [
            ("十分钟后提醒我出门，哦不，二十分钟", "1200秒后提醒我出门"),
            ("十分钟后提醒我去网吧", "600秒后提醒我去网吧"),
            ("把 Project A 加到待办里", "把Project A加到待办"),
        ] {
            assert_eq!(understand(q, &ctx, &v), Run(cmd.into()));
        }
        ctx.target = Some((1, 1, Instant::now() - Duration::from_secs(301)));
        for q in ["暂停", "取消计时", "再加十分钟", "改成二十分钟"] {
            assert!(matches!(understand(q, &ctx, &v), Info(_)));
        }
        ctx.target = None;
        ctx.preview = Some((
            "专注1800秒".into(),
            String::new(),
            Instant::now() - Duration::from_secs(121),
        ));
        assert!(matches!(understand("再加十分钟", &ctx, &v), Info(_)));
    }
    #[test]
    fn duration_matrix() {
        let v = Vault::empty("test");
        let ctx = Local::default();
        let mut failures = vec![];
        for (d, n) in [
            ("十分钟", 600),
            ("1.5小时", 5400),
            ("一刻钟", 900),
            ("半小时", 1800),
            ("一个半小时", 5400),
            ("1小时20分钟", 4800),
            ("两小时零五分钟", 7500),
            ("三分钟十五秒", 195),
            ("1小时2分3秒", 3723),
            ("一小时二十分", 4800),
        ] {
            for (q, cmd) in [
                (format!("{d}后提醒我取快递"), format!("{n}秒后提醒我取快递")),
                (format!("过{d}叫我一下"), format!("{n}秒后提醒我计时结束")),
                (format!("再加{d}"), format!("再加{n}秒")),
                (format!("改成{d}"), format!("改成{n}秒")),
                (format!("从现在开始计{d}"), format!("从现在开始计{n}秒")),
                (format!("计时{d}"), format!("计时{n}秒")),
                (format!("我想专注{d}"), format!("专注{n}秒")),
                (format!("{d}后再叫我"), format!("{n}秒后再叫我")),
                (format!("帮我延长{d}"), format!("再加{n}秒")),
                (format!("我想专心写{d}代码"), format!("专注{n}秒")),
            ] {
                let got = understand(&q, &ctx, &v);
                if got != Run(cmd) {
                    failures.push(format!("{q} => {got:?}"));
                }
            }
        }
        assert!(
            failures.is_empty(),
            "{} / 100 mismatches, first: {:?}",
            failures.len(),
            failures.first()
        );
    }
    #[test]
    fn natural_actions() {
        let v = Vault::empty("test");
        let ctx = Local::default();
        for (input, cmd) in [
            ("我煮着东西呢，过个二十分钟叫我一下", "1200秒后提醒我关火"),
            ("算了，再多给我十分钟", "再加600秒"),
            ("这个帮我挂在上面吧", "放岛上"),
            ("我想专心写一个小时代码", "专注3600秒"),
            (
                "我要写一个小时代码，把天气藏起来，结束后叫我休息",
                "专注3600秒，隐藏天气",
            ),
            ("我忙完了", "结束专注"),
            (
                "1小时20分钟后提醒我打开 Project A 查看",
                "4800秒后提醒我打开 Project A 查看",
            ),
            (
                "提醒我明天九点打开 Project A",
                "明天九点提醒我打开 Project A",
            ),
            ("打开星语", "插件窗口:星语"),
            ("下周五九点提醒我交稿", "下周五九点提醒我交稿"),
            ("提醒我月底早上九点一刻交稿", "月底早上九点一刻提醒我交稿"),
            ("帮我把买牛奶加入待办清单", "把买牛奶加到待办"),
            ("过一刻钟提醒我取快递", "900秒后提醒我取快递"),
            ("明天九点提醒我取快递", "明天九点提醒我取快递"),
            ("20 分钟后提醒我关火", "1200秒后提醒我关火"),
        ] {
            assert_eq!(understand(input, &ctx, &v), Run(cmd.into()), "{input}")
        }
        for q in [
            "今天好累啊，什么都不想干",
            "如果我说十分钟后提醒我",
            "他说‘打开星语’",
            "别提醒我",
            "我想知道你能不能举例",
            "继续",
            "取消",
            "不要打开星语",
            "我不希望十分钟后提醒我睡觉",
            "不必五分钟后提醒我喝水",
        ] {
            assert_eq!(understand(q, &ctx, &v), Chat, "{q}")
        }
    }
    #[test]
    fn durations_are_not_truncated_or_partially_applied() {
        let v = Vault::empty("a");
        let mut ctx = Local::default();
        for q in [
            "1.5小时后提醒我出门",
            "一个半小时后提醒我出门",
            "1．50小时后提醒我出门",
        ] {
            assert_eq!(
                understand(q, &ctx, &v),
                Run("5400秒后提醒我出门".into()),
                "{q}"
            );
        }
        for q in [
            "-5分钟后提醒我出门",
            "一百二十分钟后提醒我出门",
            "5到10分钟后提醒我出门",
            "1.0005小时后提醒我出门",
        ] {
            assert!(matches!(understand(q, &ctx, &v), Info(_)), "{q}");
        }
        assert_eq!(
            understand("提醒我明天九点十五分出门", &ctx, &v),
            Run("明天九点十五分提醒我出门".into())
        );
        for q in ["提醒我明天九点半", "提醒我明天9:001出门"] {
            assert!(matches!(understand(q, &ctx, &v), Info(_)));
        }
        ctx.preview = Some(("专注1800秒".into(), String::new(), Instant::now()));
        assert_eq!(understand("再加半小时", &ctx, &v), Run("专注3600秒".into()));
        assert_eq!(
            understand("再加1小时30分钟", &ctx, &v),
            Run("专注7200秒".into())
        );
        assert!(matches!(understand("再加1小时或30分钟", &ctx, &v), Info(_)));
    }
    #[test]
    fn casual_agreement_is_not_external_consent() {
        let v = Vault::empty("a");
        let mut ctx = Local::default();
        for cmd in [
            "AI解析 帮我安排",
            "插件窗口:星语",
            "偏好:允许打开插件",
            "记住生日",
            "#1 删除",
        ] {
            ctx.preview = Some((cmd.into(), String::new(), Instant::now()));
            assert_eq!(understand("好的", &ctx, &v), ClarifyApproval);
            assert_eq!(understand("确认", &ctx, &v), Run("确认执行".into()));
            assert_eq!(understand("确认执行", &ctx, &v), Run("确认执行".into()));
        }
    }
    #[test]
    fn expired_answer_does_not_cancel_active_timer() {
        let v = Vault::empty("a");
        let mut ctx = Local::default();
        ctx.target = Some((1, 1, Instant::now()));
        ctx.preview = Some((
            "专注1800秒".into(),
            String::new(),
            Instant::now() - Duration::from_secs(121),
        ));
        for q in ["取消", "确认", "好"] {
            assert!(matches!(understand(q, &ctx, &v), Info(_)));
        }
        ctx.preview = None;
        ctx.follow = Some(("focus".into(), Instant::now() - Duration::from_secs(301)));
        assert!(matches!(understand("取消", &ctx, &v), Info(_)));
    }
    #[test]
    fn clarification_and_expiry() {
        let v = Vault::empty("test");
        let mut ctx = Local::default();
        let Ask(k, _) = understand("明天出门的时候别让我忘了带伞", &ctx, &v) else {
            panic!()
        };
        ctx.follow = Some((k, Instant::now()));
        assert_eq!(
            understand("九点吧", &ctx, &v),
            Run("明天九点提醒我带伞".into())
        );
        ctx.follow.as_mut().unwrap().1 -= Duration::from_secs(301);
        assert_eq!(understand("九点吧", &ctx, &v), Chat);
        ctx.preview = Some(("专注3600秒，隐藏天气".into(), "key".into(), Instant::now()));
        assert_eq!(understand("天气留着吧", &ctx, &v), Run("专注3600秒".into()));
        assert_eq!(understand("好", &ctx, &v), Run("确认执行".into()));
    }
    #[test]
    fn unresolved_requests_respect_local_only() {
        let mut v = Vault::empty("a");
        let ctx = Local::default();
        let q = "出门前记得叫我拿上包";
        assert_eq!(understand(q, &ctx, &v), Run(format!("AI解析 {q}")));
        preference(&mut v, "仅本机处理").unwrap();
        assert!(matches!(understand(q, &ctx, &v), Info(_)));
        assert_eq!(understand("我不需要十分钟后提醒我关火", &ctx, &v), Chat);
        assert_eq!(understand("我朋友说十分钟后提醒我开会", &ctx, &v), Chat);
        assert_eq!(
            understand("提醒我明天九点去医院", &ctx, &v),
            Run("明天九点提醒我去医院".into())
        );
    }
    #[test]
    fn habits_are_opt_in() {
        let mut v = Vault::empty("a");
        assert!(!record_focus(&mut v, 45));
        assert!(v.assistant_recent.is_none());
        preference(&mut v, "开启习惯建议").unwrap();
        for expected in [false, false, true, false] {
            assert_eq!(record_focus(&mut v, 45), expected)
        }
        assert!(v.assistant_focus.is_none());
        preference(&mut v, "专注45").unwrap();
        assert_eq!(
            understand("开始专注", &Local::default(), &v),
            Run("专注45分钟".into())
        );
        preference(&mut v, "关闭习惯建议").unwrap();
        assert!(v.assistant_recent.is_none());
        assert_eq!(v.assistant_focus, Some(45));
        assert!(!v.assistant_suggest);
        preference(&mut v, "开启主动建议").unwrap();
        assert!(v.assistant_suggest);
        assert!(!v.assistant_learn);
        preference(&mut v, "关闭主动建议").unwrap();
        assert!(!v.assistant_suggest);
        assert!(Vault::empty("b").assistant_focus.is_none());
    }
}
