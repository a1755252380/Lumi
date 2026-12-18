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
        let clipped: String = clean.chars().take(48).collect();
        if seen.insert(clipped.clone()) {
            items.push(clipped);
        }
    };

    if let Some(prev) = previous {
        for line in prev.lines() {
            push_unique(line, &mut items, &mut seen);
        }
    }

    // 第一轮优先保留含锚点词的用户陈述，避免丢掉姓名、项目名与约定。
    let mut anchored = Vec::new();
    let mut fallback = Vec::new();
    for (q, _) in turns {
        let trimmed = q.trim();
        if trimmed.chars().count() < 4 {
            continue;
        }
        if ANCHORS.iter().any(|k| trimmed.contains(k)) {
            anchored.push(trimmed);
        } else {
            fallback.push(trimmed);
        }
    }
    for line in anchored {
        push_unique(line, &mut items, &mut seen);
    }
    if items.len() < 4 {
        for line in fallback.into_iter().rev().take(3) {
            push_unique(line, &mut items, &mut seen);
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
}
