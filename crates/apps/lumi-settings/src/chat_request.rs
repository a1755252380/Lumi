//! 编辑器与正式会话共用同一次请求的预算、用量记账和展示，不共享消息。
use lumi_core::{
    ai::{ChatReply, Message},
    ai_usage::{UsageKind, global as usage_ledger},
    chat_context::{
        audit_and_clean_reply, clean_wechat_markdown, format_summary_block, select_wechat_context,
        select_with_summary,
    },
};

const TRIAL_CHAT_INPUT_BUDGET: usize = 2_000;
const DEFAULT_CHAT_OUTPUT_RESERVE: u32 = 600;

pub(crate) fn send(
    system: &str,
    history: &[(String, String)],
    q: &str,
    ask: impl FnOnce(&[Message<'_>]) -> Result<ChatReply, String>,
) -> Result<(String, String), String> {
    send_with_summary(system, None, history, q, ask)
}

pub(crate) fn send_with_summary(
    system: &str,
    summary: Option<&str>,
    history: &[(String, String)],
    q: &str,
    ask: impl FnOnce(&[Message<'_>]) -> Result<ChatReply, String>,
) -> Result<(String, String), String> {
    let summary_block = summary
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(format_summary_block);
    let ctx = select_with_summary(
        system,
        summary_block.as_deref(),
        history,
        q,
        TRIAL_CHAT_INPUT_BUDGET,
    )?;
    let reservation =
        usage_ledger().reserve(UsageKind::Chat, ctx.estimated, DEFAULT_CHAT_OUTPUT_RESERVE)?;
    let reply = ask(&ctx.messages)?;
    reservation.commit(reply.input, reply.output);
    format_reply(
        reply,
        ctx.estimated,
        ctx.included_turns,
        ctx.used_summary,
        0,
        false,
    )
}

/// 微信式陪伴连续对话发送：
/// 支持按模型自适应预算、稳定前缀缓存、时间间隔锚点、较早长文静默折叠，
/// 以及非流式防出戏（Anti-OOC）质检与最多 1 次静默纠偏重试。
#[allow(clippy::too_many_arguments)]
pub(crate) fn send_wechat(
    system: &str,
    anchor_block: Option<&str>,
    history: &[(String, String)],
    times: &[i64],
    q: &str,
    now_ms: i64,
    input_budget: usize,
    forbidden: &str,
    ooc_retry_enabled: bool,
    mut ask: impl FnMut(&[Message<'_>]) -> Result<ChatReply, String>,
) -> Result<(String, String), String> {
    let formatted_anchor = anchor_block
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(format_summary_block);
    let budget = input_budget.clamp(3_000, 16_000);
    let ctx = select_wechat_context(
        system,
        formatted_anchor.as_deref(),
        history,
        times,
        q,
        now_ms,
        budget,
    )?;
    let reservation =
        usage_ledger().reserve(UsageKind::Chat, ctx.estimated, DEFAULT_CHAT_OUTPUT_RESERVE)?;
    let msgs = ctx.messages();
    let mut reply = ask(&msgs)?;
    reservation.commit(reply.input, reply.output);

    let audit = audit_and_clean_reply(&reply.text, forbidden);
    let mut retried = false;
    if ooc_retry_enabled && audit.needs_retry {
        let mut retry_msgs = msgs;
        let bad_reply = audit.cleaned.clone();
        let hint = audit.retry_hint.clone();
        retry_msgs.push(Message::Assistant(&bad_reply));
        retry_msgs.push(Message::User(&hint));
        let retry_est = ctx.estimated + lumi_core::chat_context::estimate_cost(&bad_reply)
            + lumi_core::chat_context::estimate_cost(&hint);
        if let Ok(r2) = usage_ledger().reserve(UsageKind::Chat, retry_est, DEFAULT_CHAT_OUTPUT_RESERVE)
            && let Ok(second) = ask(&retry_msgs)
        {
            r2.commit(second.input, second.output);
            let second_clean = clean_wechat_markdown(&second.text);
            if !second_clean.trim().is_empty() {
                reply.text = second_clean;
                reply.input = match (reply.input, second.input) {
                    (Some(a), Some(b)) => Some(a + b),
                    (a, b) => b.or(a),
                };
                reply.output = match (reply.output, second.output) {
                    (Some(a), Some(b)) => Some(a + b),
                    (a, b) => b.or(a),
                };
                retried = true;
            } else {
                reply.text = audit.cleaned;
            }
        } else {
            reply.text = audit.cleaned;
        }
    } else {
        reply.text = audit.cleaned;
    }

    format_reply(
        reply,
        ctx.estimated,
        ctx.included_turns,
        ctx.used_summary,
        ctx.folded_turns,
        retried,
    )
}

fn format_reply(
    reply: ChatReply,
    estimated: usize,
    included_turns: usize,
    used_summary: bool,
    folded_turns: usize,
    retried: bool,
) -> Result<(String, String), String> {
    if reply.text.trim().is_empty() || reply.text.len() > 32_768 {
        return Err("回复为空或过长，请重试".into());
    }
    let input = reply
        .input
        .map_or_else(|| format!("约 {estimated}（估算）"), |v| v.to_string());
    let output = reply
        .output
        .map_or_else(|| "未知".into(), |v| v.to_string());
    let summary_tag = if used_summary {
        " · 含前情记忆"
    } else {
        ""
    };
    let fold_tag = if folded_turns > 0 {
        format!(" · 折叠 {folded_turns} 段长文")
    } else {
        String::new()
    };
    let retry_tag = if retried { " · 已防出戏纠偏" } else { "" };
    Ok((
        reply.text,
        format!(
            "本次 Token · 输入 {input} · 输出 {output} · 携带 {included_turns} 轮历史{summary_tag}{fold_tag}{retry_tag}"
        ),
    ))
}
