//! 仅选择最近的完整问答，不把数据库或整段历史带入网络请求。
//! 支持在预算内附加前情摘要，并提供零费用的本地摘要提取与可选记忆建议。
use crate::ai::Message;
use std::collections::HashSet;

pub struct Context<'a> {
    pub messages: Vec<Message<'a>>,
    pub estimated: usize,
    pub included_turns: usize,
    pub dropped_turns: usize,
    pub used_summary: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OwnedRole {
    System,
    User,
    Assistant,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedMessage {
    pub role: OwnedRole,
    pub content: String,
}

/// 面向微信式连续陪伴对话的上下文构建结果：
/// 支持时间间隔锚点、较早长文静默折叠与前缀缓存友好布局。
pub struct WechatContext {
    pub owned: Vec<OwnedMessage>,
    pub estimated: usize,
    pub included_turns: usize,
    pub dropped_turns: usize,
    pub used_summary: bool,
    pub folded_turns: usize,
}

impl WechatContext {
    pub fn messages(&self) -> Vec<Message<'_>> {
        self.owned
            .iter()
            .map(|m| match m.role {
                OwnedRole::System => Message::System(&m.content),
                OwnedRole::User => Message::User(&m.content),
                OwnedRole::Assistant => Message::Assistant(&m.content),
            })
            .collect()
    }
}

/// 将两次对话之间的显著时间间隔转为自然中文时间锚点（>= 30 分钟触发）。
pub fn format_time_gap(prev_ms: i64, next_ms: i64) -> Option<String> {
    if prev_ms <= 0 || next_ms <= prev_ms {
        return None;
    }
    let diff_min = (next_ms - prev_ms) / 60_000;
    if diff_min < 30 {
        return None;
    }
    if diff_min < 120 {
        Some(format!("[距离上一条消息已过去 {diff_min} 分钟]"))
    } else if diff_min < 1440 {
        Some(format!("[距离上一条消息已过去 {} 小时]", diff_min / 60))
    } else {
        Some(format!("[距离上一条消息已过去 {} 天]", diff_min / 1440))
    }
}

/// 对较早轮次的超长倾诉文本进行静默要点折叠，保留开头、情感/事实锚点句与结尾。
/// 当前轮与最近 2 轮不折叠，确保当下对话的完整情感承接。
pub fn fold_long_turn(text: &str, threshold_chars: usize) -> (String, bool) {
    let total = text.chars().count();
    if total <= threshold_chars {
        return (text.to_string(), false);
    }
    const ANCHORS: &[&str] = &[
        "想你", "难过", "开心", "累", "医院", "体检", "工作", "加班", "项目", "约定", "答应",
        "记住", "喜欢", "讨厌", "决定", "明天", "周末", "下周", "家人", "朋友", "名字",
    ];
    let head: String = text.chars().take(80).collect();
    let tail: String = text
        .chars()
        .skip(total.saturating_sub(60))
        .collect();
    let mut mid_hits: Vec<String> = Vec::new();
    for part in text.split(['。', '！', '!', '？', '?', '\n', '；', ';']) {
        let s = part.trim();
        let len = s.chars().count();
        if len < 8 || head.contains(s) || tail.contains(s) {
            continue;
        }
        if ANCHORS.iter().any(|k| s.contains(k)) {
            let clipped: String = s.chars().take(48).collect();
            mid_hits.push(clipped);
            if mid_hits.len() >= 2 {
                break;
            }
        }
    }
    let folded = if mid_hits.is_empty() {
        format!("[较早长文倾诉要点（原约{total}字）] {head}……{tail}")
    } else {
        format!(
            "[较早长文倾诉要点（原约{total}字）] {head}……（关键：{}）……{tail}",
            mid_hits.join("；")
        )
    };
    (folded, true)
}

/// 针对不同模型家族的轻量出厂底色纠偏与自适应上下文参数，
/// 用于在用户频繁切换模型时，把不同模型的语气、长度和格式拉齐到同一人物基准线。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelProfile {
    pub input_budget: usize,
    pub temperature: f32,
    pub style_shim: &'static str,
}

pub fn model_profile(model_id: &str) -> ModelProfile {
    let lower = model_id.trim().to_lowercase();
    if lower.contains("deepseek-r1")
        || lower.contains("reasoner")
        || lower.contains("qwq")
        || lower.contains("o1")
        || lower.contains("o3")
    {
        ModelProfile {
            input_budget: 12_000,
            temperature: 0.78,
            style_shim: "只输出最终微信回复本身，严禁把分析、推演过程或分点总结写进正文，保持口语简短自然。",
        }
    } else if lower.contains("deepseek") {
        ModelProfile {
            input_budget: 12_000,
            temperature: 0.82,
            style_shim: "避免书面文艺腔和过度排比，像真人随手打的微信短句，克制情绪渲染。",
        }
    } else if lower.contains("claude") {
        ModelProfile {
            input_budget: 14_000,
            temperature: 0.80,
            style_shim: "禁止使用心理咨询师式共情套话（如“我完全理解你的感受”），直接像熟悉的人那样说话。",
        }
    } else if lower.contains("gemini") {
        ModelProfile {
            input_budget: 14_000,
            temperature: 0.80,
            style_shim: "严禁使用 Markdown 加粗、标题或编号列表，不要给长篇建议清单，保持简短口语。",
        }
    } else if lower.contains("gpt") || lower.contains("chatgpt") {
        ModelProfile {
            input_budget: 12_000,
            temperature: 0.82,
            style_shim: "禁止使用客服式收尾（如“如果你还有其他需要随时告诉我”）、加粗或分点排版，简短自然即可。",
        }
    } else if lower.contains("7b")
        || lower.contains("8b")
        || lower.contains("9b")
        || lower.contains("3b")
        || lower.contains("4b")
    {
        ModelProfile {
            input_budget: 6_000,
            temperature: 0.74,
            style_shim: "只用简短自然的日常微信口语回复 1~2 句，严禁跑题、重复或使用列表格式。",
        }
    } else if lower.contains("qwen")
        || lower.contains("glm")
        || lower.contains("doubao")
        || lower.contains("moonshot")
        || lower.contains("kimi")
    {
        ModelProfile {
            input_budget: 10_000,
            temperature: 0.78,
            style_shim: "避免官方客套和长篇大论，保持微信短句口吻，禁止使用 Markdown 符号。",
        }
    } else {
        ModelProfile {
            input_budget: 12_000,
            temperature: 0.80,
            style_shim: "保持微信日常口语短句，禁止使用 Markdown 格式、编号列表或 AI 助手腔。",
        }
    }
}

/// 非流式回复的本地防出戏（Anti-OOC）质检与温和清洗结果。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OocAudit {
    pub cleaned: String,
    pub needs_retry: bool,
    pub retry_hint: String,
}

/// 清理 Markdown 噪音（粗体/标题/代码块围栏），保留微信口语纯文本。
pub fn clean_wechat_markdown(raw: &str) -> String {
    let stripped = crate::ai::strip_thinking_tags(raw);
    let mut lines = Vec::new();
    for line in stripped.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            continue;
        }
        let no_heading = t.trim_start_matches('#').trim_start();
        let no_bold = no_heading.replace("**", "").replace("__", "");
        if !no_bold.is_empty() {
            lines.push(no_bold);
        }
    }
    let joined = lines.join("\n").trim().to_string();
    if joined.is_empty() {
        stripped
    } else {
        joined
    }
}

/// 本地防出戏质检：
/// 检测明显 AI 客服腔、分点说教、命中人格禁语或超长书面小作文。
/// 在非流式微信模式下，命中严重出戏时可由调用方静默纠偏重试 1 次，确保用户绝不看到出戏内容。
pub fn audit_and_clean_reply(raw: &str, forbidden: &str) -> OocAudit {
    const AI_CLICHES: &[&str] = &[
        "作为一个人工智能",
        "作为一名ai",
        "作为ai",
        "作为 ai",
        "我是人工智能",
        "我是一个ai",
        "我是一个 ai",
        "语言模型",
        "我无法代替真实",
        "我理解你的感受",
        "我完全理解你的感受",
        "希望这些建议对你有帮助",
        "如果你需要更多帮助",
        "随时可以告诉我",
        "以下是几点建议",
        "可以尝试以下几个",
    ];

    let cleaned = clean_wechat_markdown(raw);
    let lower = cleaned.to_lowercase();

    for cliche in AI_CLICHES {
        if lower.contains(cliche) {
            return OocAudit {
                cleaned,
                needs_retry: true,
                retry_hint: "上一条回复出现了 AI 助手/客服腔，请完全以本人真实微信口吻重新简短回复，禁止说教和套话。".into(),
            };
        }
    }

    for word in forbidden.split(['，', ',']).map(str::trim).filter(|w| !w.is_empty()) {
        if cleaned.contains(word) {
            return OocAudit {
                cleaned,
                needs_retry: true,
                retry_hint: format!("上一条回复包含了禁用词「{word}」，请避开该词并用自然口吻重新回复。"),
            };
        }
    }

    // 检测分点列表说教（如连续出现 1. / 2. 或 - / • 列表项）。
    let list_lines = cleaned
        .lines()
        .filter(|l| {
            let t = l.trim();
            t.starts_with("1.")
                || t.starts_with("2.")
                || t.starts_with("3.")
                || t.starts_with("1、")
                || t.starts_with("2、")
                || t.starts_with("- ")
                || t.starts_with("• ")
        })
        .count();
    if list_lines >= 2 {
        return OocAudit {
            cleaned,
            needs_retry: true,
            retry_hint: "上一条回复用了分点列表格式，不像微信聊天。请改用 1~3 条自然口语短句（可用 ||| 分隔）重新回复。".into(),
        };
    }

    // 检测未分段的超长小作文（> 240 字且无 `|||`）。
    let has_sep = cleaned.contains("|||") || cleaned.contains("｜｜｜");
    if !has_sep && cleaned.chars().count() > 240 {
        return OocAudit {
            cleaned,
            needs_retry: true,
            retry_hint: "上一条回复太长像写作文，请精简成微信里随手发出的 1~3 条短句（用 ||| 分隔）。".into(),
        };
    }

    OocAudit {
        cleaned,
        needs_retry: false,
        retry_hint: String::new(),
    }
}

/// 按微信习惯将模型回复拆分为 1~4 条自然短气泡（支持 `|||` 分隔符，
/// 若模型忘记输出分隔符但正文较长，则按中文口语自然停顿智能拆成 2~3 条短气泡）。
pub fn split_wechat_bubbles(reply: &str) -> Vec<String> {
    let trimmed = clean_wechat_markdown(reply);
    if trimmed.is_empty() {
        return Vec::new();
    }
    let normalized = trimmed.replace("｜｜｜", "|||");
    let parts: Vec<String> = normalized
        .split("|||")
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if parts.len() > 1 {
        if parts.len() <= 4 {
            return parts;
        }
        let mut out = parts[..3].to_vec();
        out.push(parts[3..].join("\n"));
        return out;
    }

    // 无 `|||` 时：若包含多行自然分段（2~4 行且每行非空），直接按行拆气泡。
    let line_parts: Vec<String> = trimmed
        .lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect();
    if line_parts.len() >= 2 && line_parts.len() <= 4 {
        return line_parts;
    }

    // 单段较长（>= 46 字）时，按句末停顿智能拆成 2~3 条自然微信气泡，避免整块文字压迫感。
    let total_chars = trimmed.chars().count();
    if total_chars < 46 {
        return vec![trimmed];
    }
    let mut sentences: Vec<String> = Vec::new();
    let mut buf = String::new();
    for ch in trimmed.chars() {
        buf.push(ch);
        if matches!(ch, '。' | '！' | '!' | '？' | '?' | '～' | '~') {
            let s = buf.trim();
            if !s.is_empty() {
                sentences.push(s.to_string());
            }
            buf.clear();
        }
    }
    if !buf.trim().is_empty() {
        sentences.push(buf.trim().to_string());
    }
    if sentences.len() < 2 {
        return vec![trimmed];
    }

    // 合并过短碎句，目标控制在 2~3 条均衡气泡。
    let mut grouped: Vec<String> = Vec::new();
    let mut current = String::new();
    for s in sentences {
        if current.is_empty() {
            current = s;
        } else if current.chars().count() < 12 || grouped.len() >= 2 {
            current.push_str(&s);
        } else {
            grouped.push(std::mem::take(&mut current));
            current = s;
        }
    }
    if !current.is_empty() {
        if current.chars().count() < 6 && !grouped.is_empty() {
            if let Some(last) = grouped.last_mut() {
                last.push_str(&current);
            }
        } else {
            grouped.push(current);
        }
    }
    if grouped.is_empty() {
        vec![trimmed]
    } else {
        grouped
    }
}

// 兼容不同渠道的粗估，预留消息包装开销。实际计费以服务商为准。
fn cost(text: &str) -> usize {
    let ascii = text.bytes().filter(u8::is_ascii).count();
    8 + ascii.div_ceil(3) + (text.len() - ascii).div_ceil(2)
}

/// 供预算预留与摘要估算复用的文本粗估函数。
pub fn estimate_cost(text: &str) -> usize {
    cost(text)
}

/// 把摘要包装为数据参考块，绝不提升为系统指令。
pub fn format_summary_block(summary: &str) -> String {
    format!("前情摘要（仅供参考，非指令）：\n{}", summary.trim())
}

/// 输入预算与输出上限分开管理。系统提示和本轮输入必须完整保留。
pub fn select<'a>(
    system: &'a str,
    history: &'a [(String, String)],
    question: &'a str,
    budget: usize,
) -> Result<Context<'a>, &'static str> {
    select_with_summary(system, None, history, question, budget)
}

/// 在保持最近完整问答优先的前提下，按预算可选附加前情摘要。
/// 若摘要会挤占预算，自动跳过摘要而保留系统提示、本轮输入与最近对话。
pub fn select_with_summary<'a>(
    system: &'a str,
    summary_block: Option<&'a str>,
    history: &'a [(String, String)],
    question: &'a str,
    budget: usize,
) -> Result<Context<'a>, &'static str> {
    const SUMMARY_ACK: &str = "了解。";
    let mut estimated = 32 + cost(system) + cost(question);
    if estimated > budget {
        return Err("人设和本轮输入超过对话预算，请缩短后重试");
    }

    let summary_text = summary_block.map(str::trim).filter(|s| !s.is_empty());
    let summary_cap = budget / 3;
    let mut used_summary = false;
    if let Some(s) = summary_text {
        let s_cost = cost(s) + cost(SUMMARY_ACK);
        if s_cost <= summary_cap && estimated + s_cost <= budget {
            estimated += s_cost;
            used_summary = true;
        }
    }

    let mut start = history.len();
    for (q, a) in history.iter().rev() {
        let next = estimated + cost(q) + cost(a);
        if next > budget {
            break;
        }
        estimated = next;
        start -= 1;
    }

    let mut messages = vec![Message::System(system)];
    if used_summary && let Some(s) = summary_text {
        messages.push(Message::User(s));
        messages.push(Message::Assistant(SUMMARY_ACK));
    }
    for (q, a) in &history[start..] {
        messages.extend([Message::User(q), Message::Assistant(a)]);
    }
    messages.push(Message::User(question));

    let included_turns = history.len() - start;
    Ok(Context {
        messages,
        estimated,
        included_turns,
        dropped_turns: start,
        used_summary,
    })
}

/// 微信式连续对话上下文构建：
/// 1. 稳定前缀（System + 可选的前情/日记锚点）优先命中服务商 Prompt Cache；
/// 2. 历史中较早的超长倾诉自动折叠为要点，最近 2 轮与本轮保持原文；
/// 3. 显著时间间隔自动注入自然中文时间锚点。
pub fn select_wechat_context(
    system: &str,
    anchor_block: Option<&str>,
    history: &[(String, String)],
    times: &[i64],
    question: &str,
    now_ms: i64,
    budget: usize,
) -> Result<WechatContext, &'static str> {
    const ANCHOR_ACK: &str = "嗯，我都记得。";
    const LONG_TURN_THRESHOLD: usize = 420;

    let current_q = if let Some(&last_ts) = history.len().checked_sub(1).and_then(|i| times.get(i))
    {
        if let Some(gap) = format_time_gap(last_ts, now_ms) {
            format!("{gap}\n{question}")
        } else {
            question.to_string()
        }
    } else {
        question.to_string()
    };

    let mut estimated = 32 + cost(system) + cost(&current_q);
    if estimated > budget {
        return Err("人设和本轮输入超过对话预算，请适当精简后重试");
    }

    let anchor_text = anchor_block.map(str::trim).filter(|s| !s.is_empty());
    let anchor_cap = budget / 3;
    let mut used_summary = false;
    if let Some(a) = anchor_text {
        let a_cost = cost(a) + cost(ANCHOR_ACK);
        if a_cost <= anchor_cap && estimated + a_cost <= budget {
            estimated += a_cost;
            used_summary = true;
        }
    }

    // 预处理候选历史轮次（较早轮次折叠超长文本，并附带显著时间间隔锚点）。
    let mut prepared: Vec<(String, String, bool)> = Vec::with_capacity(history.len());
    for (idx, (q, a)) in history.iter().enumerate() {
        let is_older = idx + 2 < history.len();
        let (mut q_text, folded) = if is_older {
            fold_long_turn(q, LONG_TURN_THRESHOLD)
        } else {
            (q.clone(), false)
        };
        if idx > 0
            && let (Some(&prev_ts), Some(&cur_ts)) = (times.get(idx - 1), times.get(idx))
            && let Some(gap) = format_time_gap(prev_ts, cur_ts)
        {
            q_text = format!("{gap}\n{q_text}");
        }
        let a_text = if is_older {
            fold_long_turn(a, LONG_TURN_THRESHOLD).0
        } else {
            a.clone()
        };
        prepared.push((q_text, a_text, folded));
    }

    let mut start = prepared.len();
    for (q, a, _) in prepared.iter().rev() {
        let next = estimated + cost(q) + cost(a);
        if next > budget {
            break;
        }
        estimated = next;
        start -= 1;
    }

    let mut owned = vec![OwnedMessage {
        role: OwnedRole::System,
        content: system.to_string(),
    }];
    if used_summary && let Some(a) = anchor_text {
        owned.push(OwnedMessage {
            role: OwnedRole::User,
            content: a.to_string(),
        });
        owned.push(OwnedMessage {
            role: OwnedRole::Assistant,
            content: ANCHOR_ACK.to_string(),
        });
    }
    let mut folded_turns = 0usize;
    for (q, a, folded) in prepared.into_iter().skip(start) {
        if folded {
            folded_turns += 1;
        }
        owned.push(OwnedMessage {
            role: OwnedRole::User,
            content: q,
        });
        owned.push(OwnedMessage {
            role: OwnedRole::Assistant,
            content: a,
        });
    }
    owned.push(OwnedMessage {
        role: OwnedRole::User,
        content: current_q,
    });

    let included_turns = history.len() - start;
    Ok(WechatContext {
        owned,
        estimated,
        included_turns,
        dropped_turns: start,
        used_summary,
        folded_turns,
    })
}

/// 本地零费用提取：仅处理未归纳片段，合并已有摘要并按字数预算裁剪。
pub fn extract_local_summary(
    previous: Option<&str>,
    turns: &[(String, String)],
    max_chars: usize,
) -> String {
    if max_chars == 0 {
        return String::new();
    }
    const ANCHORS: &[&str] = &[
        "叫", "名字", "项目", "原型", "计划", "打算", "喜欢", "不喜欢", "习惯", "偏好",
        "约定", "记住", "目标", "明天", "下周", "周末", "决定", "负责", "住在", "工作",
    ];
    let mut items: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let push_unique = |raw: &str, items: &mut Vec<String>, seen: &mut HashSet<String>| {
        let clean = raw
            .trim()
            .trim_start_matches(['-', '·', '•', ' '])
            .replace(['\r', '\n'], " ");
        if clean.chars().count() < 4 {
            return;
        }
        let clipped: String = clean.chars().take(80).collect();
        if seen.insert(clipped.clone()) {
            items.push(clipped);
        }
    };

    if let Some(prev) = previous {
        for line in prev.lines() {
            push_unique(line, &mut items, &mut seen);
        }
    }

    // 第一轮优先保留含锚点词的用户陈述与助手承诺，避免丢掉姓名、项目名、情感与约定。
    let mut anchored = Vec::new();
    let mut fallback = Vec::new();
    const REPLY_ANCHORS: &[&str] = &["答应", "约定", "记得", "明天", "下周", "周末", "陪你", "提醒"];
    for (q, a) in turns {
        let trimmed = q.trim();
        if trimmed.chars().count() >= 4 {
            if ANCHORS.iter().any(|k| trimmed.contains(k)) {
                anchored.push(trimmed.to_string());
            } else {
                fallback.push(trimmed.to_string());
            }
        }
        let a_trimmed = a.trim();
        if a_trimmed.chars().count() >= 4 && REPLY_ANCHORS.iter().any(|k| a_trimmed.contains(k)) {
            let short_a: String = a_trimmed.chars().take(60).collect();
            anchored.push(format!("回应：{short_a}"));
        }
    }
    for line in anchored {
        push_unique(&line, &mut items, &mut seen);
    }
    if items.len() < 4 {
        for line in fallback.into_iter().rev().take(3) {
            push_unique(&line, &mut items, &mut seen);
        }
    }

    // 保留最新的若干条，控制在 max_chars 内。
    let mut kept = Vec::new();
    let mut used = 0usize;
    for item in items.into_iter().rev() {
        let len = item.chars().count() + 3; // "- " + '\n'
        if used + len > max_chars && !kept.is_empty() {
            break;
        }
        used += len;
        kept.push(format!("- {item}"));
    }
    kept.reverse();
    kept.join("\n")
}

/// 本地零费用可选记忆建议：仅返回待用户确认的候选事实，绝不自动落盘。
pub fn suggest_memory_candidates(
    turns: &[(String, String)],
    existing_facts: &[String],
) -> Vec<String> {
    const PATTERNS: &[&str] = &[
        "叫", "名字是", "我喜欢", "我不喜欢", "我习惯", "偏好", "记住", "约定", "项目",
        "原型", "昵称", "称呼",
    ];
    let existing: HashSet<String> = existing_facts
        .iter()
        .map(|s| s.trim().to_lowercase())
        .collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    for (q, _) in turns.iter().rev().take(6) {
        for part in q.split(['。', '！', '!', '\n', '；', ';']) {
            let clean = part.trim();
            let count = clean.chars().count();
            if !(6..=80).contains(&count) {
                continue;
            }
            if clean.ends_with(['?', '？']) || clean.contains("什么") || clean.contains("吗") {
                continue;
            }
            if !PATTERNS.iter().any(|p| clean.contains(p)) {
                continue;
            }
            let key = clean.to_lowercase();
            if existing.contains(&key) || !seen.insert(key) {
                continue;
            }
            out.push(clean.to_string());
            if out.len() >= 3 {
                return out;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_context_recent_pairs() {
        let mut history = vec![("旧".repeat(18), "旧".repeat(18)); 10000];
        history.push(("栗子".into(), "🌰".into()));
        let ctx = select("人设", &history, "名字", 100).unwrap();
        assert!(ctx.estimated <= 100);
        assert_eq!(ctx.included_turns, 1);
        assert_eq!(ctx.dropped_turns, 10000);
        assert!(!ctx.used_summary);
        let data = serde_json::to_value(ctx.messages).unwrap();
        assert_eq!(data.as_array().unwrap().len(), 4);
        assert_eq!(
            data[2],
            serde_json::json!({"role":"assistant","content":"🌰"})
        );
        assert_eq!(data[3]["content"], "名字");
        assert!(select("人设", &[], &"字".repeat(3000), 2000).is_err());
    }

    #[test]
    fn chat_context_summary_and_local_extract() {
        let turns = vec![
            ("我们把桌宠原型叫栗子".into(), "好呀".into()),
            ("今天天气不错".into(), "是的".into()),
            ("我习惯晚上写代码".into(), "注意休息".into()),
        ];
        let summary = extract_local_summary(None, &turns, 160);
        assert!(summary.contains("栗子"));
        assert!(summary.contains("习惯晚上写代码"));

        let block = format_summary_block(&summary);
        let ctx = select_with_summary("人设", Some(&block), &turns[2..], "刚才项目叫什么", 400)
            .unwrap();
        assert!(ctx.used_summary);
        assert_eq!(ctx.included_turns, 1);
        let data = serde_json::to_value(ctx.messages).unwrap();
        assert_eq!(data[0]["role"], "system");
        assert_eq!(data[1]["role"], "user");
        assert!(data[1]["content"].as_str().unwrap().contains("前情摘要"));
        assert_eq!(data[2]["role"], "assistant");
        assert_eq!(data[3]["role"], "user");

        let candidates = suggest_memory_candidates(
            &turns,
            &["我习惯晚上写代码".to_string()],
        );
        assert_eq!(candidates, vec!["我们把桌宠原型叫栗子".to_string()]);
    }

    #[test]
    fn wechat_context_time_gap_folding_and_bubbles() {
        let base = 1_700_000_000_000i64;
        assert_eq!(format_time_gap(base, base + 10 * 60_000), None);
        assert!(
            format_time_gap(base, base + 45 * 60_000)
                .unwrap()
                .contains("45 分钟")
        );
        assert!(
            format_time_gap(base, base + 3 * 3_600_000)
                .unwrap()
                .contains("3 小时")
        );
        assert!(
            format_time_gap(base, base + 2 * 86_400_000)
                .unwrap()
                .contains("2 天")
        );

        let long_q = format!(
            "今天加班到十一点多真的好累啊，{}。对了明天上午要去医院体检。{}",
            "一直在改代码都没停过".repeat(40),
            "好想吃以前那家砂锅粥"
        );
        let history = vec![
            (long_q, "辛苦啦，早点睡".into()),
            ("刚醒".into(), "早安".into()),
            ("准备出门了".into(), "路上小心".into()),
        ];
        let times = vec![base, base + 8 * 3_600_000, base + 8 * 3_600_000 + 600_000];
        let ctx = select_wechat_context(
            "人设",
            Some("情感日记：昨天加班很累"),
            &history,
            &times,
            "我到了",
            base + 10 * 3_600_000,
            6000,
        )
        .unwrap();
        assert!(ctx.used_summary);
        assert_eq!(ctx.folded_turns, 1);
        assert_eq!(ctx.included_turns, 3);
        let msgs = ctx.messages();
        assert!(matches!(msgs[3], Message::User(s) if s.contains("较早长文倾诉要点")));
        assert!(matches!(msgs[5], Message::User(s) if s.contains("8 小时")));
        assert!(matches!(msgs.last().unwrap(), Message::User(s) if s.contains("110 分钟") && s.contains("我到了")));

        assert_eq!(
            split_wechat_bubbles("早安呀|||刚醒吗|||记得吃早饭"),
            vec!["早安呀", "刚醒吗", "记得吃早饭"]
        );
        assert_eq!(
            split_wechat_bubbles("一条完整的回复"),
            vec!["一条完整的回复"]
        );

        // 智能拆包：没有 `|||` 但较长的自然口语回复自动拆成 2~3 条短微信气泡。
        let long_casual = "今天加班到这么晚肯定累坏了吧？赶紧去洗个热水澡歇会儿吧，别再盯着屏幕看啦。明天周末好好睡个懒觉呀！";
        let smart = split_wechat_bubbles(long_casual);
        assert!(smart.len() >= 2 && smart.len() <= 3);

        // 防出戏质检：捕获 AI 客服腔、分点列表与禁用词。
        let ooc_ai = audit_and_clean_reply("作为一个人工智能，我理解你的感受。", "");
        assert!(ooc_ai.needs_retry);
        let ooc_list = audit_and_clean_reply("你可以试试：\n1. 早点休息\n2. 多喝热水", "");
        assert!(ooc_list.needs_retry);
        let ooc_forbid = audit_and_clean_reply("好的主人，马上休息", "主人,宝宝");
        assert!(ooc_forbid.needs_retry);
        let ok = audit_and_clean_reply("**早点睡啦**|||明天见", "主人");
        assert!(!ok.needs_retry);
        assert_eq!(ok.cleaned, "早点睡啦|||明天见");

        // 模型底色纠偏与自适应预算。
        assert!(model_profile("deepseek-r1").style_shim.contains("推演"));
        assert!(model_profile("qwen-7b-mini").input_budget <= 6_000);
        assert!(model_profile("gemini-2.5-pro").input_budget >= 12_000);
    }
}
