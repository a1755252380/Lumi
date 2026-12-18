//! 编辑器与正式会话共用同一次请求的预算、用量记账和展示，不共享消息。
use lumi_core::{
    ai::{ChatReply, Message},
    ai_usage::{UsageKind, global as usage_ledger},
    chat_context::{format_summary_block, select_with_summary},
};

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
    let ctx = select_with_summary(system, summary_block.as_deref(), history, q, 2000)?;
    let reservation = usage_ledger().reserve(UsageKind::Chat, ctx.estimated, 200)?;
    let reply = ask(&ctx.messages)?;
    reservation.commit(reply.input, reply.output);
    if reply.text.trim().is_empty() || reply.text.len() > 16384 {
        return Err("回复为空或过长，请重试".into());
    }
    let input = reply.input.map_or_else(
        || format!("约 {}（估算）", ctx.estimated),
        |v| v.to_string(),
    );
    let output = reply
        .output
        .map_or_else(|| "未知".into(), |v| v.to_string());
    let summary_tag = if ctx.used_summary {
        " · 含前情摘要"
    } else {
        ""
    };
    Ok((
        reply.text,
        format!(
            "本次 Token · 输入 {input} · 输出 {output} · 携带 {} 轮历史{summary_tag}",
            ctx.included_turns
        ),
    ))
}
