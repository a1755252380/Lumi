//! L4 宿主受管 AI 精译与回复润色提示词构造（经 ai.stream / ai.generate 调用）

use lumi_sdk::rpc::{AiChatMessage, AiChatRequest};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiTaskKind {
    RefineTranslation,
    PolishReply,
}

pub fn build_ai_request(
    kind: AiTaskKind,
    source_text: &str,
    src_is_zh: bool,
    context_text: Option<&str>,
) -> AiChatRequest {
    let (system, user_prompt) = match kind {
        AiTaskKind::RefineTranslation => {
            let dir = if src_is_zh {
                "将以下中文精准、地道地翻译为英文"
            } else {
                "将以下英文精准、自然地翻译为简体中文"
            };
            (
                "你是专业桌面翻译助手。只输出最终译文，不要解释、不要加引号、保留代码路径与错误码原样。",
                format!("{dir}：\n{source_text}"),
            )
        }
        AiTaskKind::PolishReply => {
            let target_lang = if src_is_zh { "英文" } else { "简体中文" };
            let ctx = context_text.unwrap_or("").trim();
            let prompt = if ctx.is_empty() {
                format!("请将以下回复内容翻译并润色为自然得体的{target_lang}：\n{source_text}")
            } else {
                format!(
                    "对方原文参考：\n{ctx}\n\n请将我的回复草稿翻译并润色为自然得体的{target_lang}（只输出最终回复正文）：\n{source_text}"
                )
            };
            (
                "你是专业双语沟通助手。结合对方上下文润色回复，只输出最终可直接发送的正文，不要多余寒暄或解释。",
                prompt,
            )
        }
    };

    AiChatRequest::new(system, vec![AiChatMessage::user(user_prompt)], 768)
}

pub fn classify_ai_error(code: i64, message: &str) -> (bool, String) {
    match code {
        -32003 => (
            true,
            "未授权宿主 AI，请在「配置中心 → AI 调度 → 插件 AI 权限」授权".into(),
        ),
        -32029 => (false, "宿主 AI 并发已满或触发限频，请稍后再试".into()),
        -32020 => (false, format!("宿主 AI 调用失败：{message}")),
        -32602 => (false, "AI 请求参数超限（输入需 ≤ 32 KB）".into()),
        _ => (false, format!("AI 通道异常 ({code})：{message}")),
    }
}
