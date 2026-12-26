use super::{AiOptions, Message};
use serde_json::Value;

// 人格分析与场景台词使用结构化输出。仅官方渠道附加专有参数，避免兼容接口拒绝请求。
pub(super) fn structured_payload(
    url: &str,
    model: &str,
    system: &str,
    data: &str,
    options: AiOptions,
    json: bool,
) -> serde_json::Value {
    let mut body = super::message_payload(
        model,
        &[Message::System(system), Message::User(data)],
        options.max_tokens,
        options.temperature,
    );
    let url = url.trim().trim_end_matches('/');
    let base = url.strip_suffix("/chat/completions").unwrap_or(url);
    if json
        && matches!(
            base,
            "https://api.deepseek.com" | "https://api.deepseek.com/v1"
        )
    {
        body["response_format"] = serde_json::json!({"type":"json_object"});
        if model.starts_with("deepseek-v4")
            || (model == "deepseek-flash"
                && matches!(
                    options.source,
                    crate::ai_usage::UsageKind::ImportAnalysis
                        | crate::ai_usage::UsageKind::LineGen
                ))
        {
            body["thinking"] = serde_json::json!({"type":"disabled"});
        }
    }
    body
}

// 仅使用最终答案，绝不以推理内容代替结果，也不在错误中回显服务响应和聊天原文。
pub(super) fn check_choice_safety(response: &Value) -> Result<(), String> {
    let choice = &response["choices"][0];
    if choice["finish_reason"].as_str() == Some("content_filter") {
        return Err("模型未通过内容过滤，请检查样本后再试".into());
    }
    let msg = &choice["message"];
    if msg["refusal"].as_str().is_some_and(|v| !v.is_empty()) {
        return Err("模型拒绝了本次请求，请检查样本后再试".into());
    }
    Ok(())
}

pub(super) fn check_choice(response: &Value) -> Result<(), String> {
    let choice = &response["choices"][0];
    if choice["finish_reason"].as_str() == Some("length") {
        return Err("模型达到输出上限，结果被截断。请缩短样本或改用非推理模型".into());
    }
    check_choice_safety(response)
}

pub(super) fn structured_answer(response: &Value) -> Result<Value, String> {
    check_choice(response)?;
    let choice = &response["choices"][0];
    let msg = &choice["message"];
    let text = match &msg["content"] {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Array(parts) => parts
            .iter()
            .filter(|v| v["type"] == "text" || v["type"] == "output_text")
            .filter_map(|v| v["text"].as_str())
            .collect::<String>(),
        v if v.is_object() => v.to_string(),
        serde_json::Value::Null if choice.is_object() => String::new(),
        _ => return Err("接口缺少聊天回答，请检查模型是否兼容 Chat Completions".into()),
    };
    if text.trim().is_empty() {
        if msg["reasoning_content"]
            .as_str()
            .is_some_and(|v| !v.is_empty())
        {
            return Err("模型只返回了推理内容，没有最终答案。请切换非推理模型后重试".into());
        }
        return Err("模型返回了空白答案，请重试或切换模型".into());
    }
    let mut answer = text.as_str();
    for (open, close) in [("<think>", "</think>"), ("<thought>", "</thought>")] {
        if let Some((_, tail)) = answer.rsplit_once(close) {
            answer = tail;
        }
        if answer.trim_start().starts_with(open) {
            return Err("模型只返回了推理内容".into());
        }
    }
    let obj = parse_json_object(answer).ok_or_else(|| {
        let incomplete = answer.find('{').is_some_and(|start| {
            serde_json::from_str::<serde_json::Value>(&answer[start..]).is_err_and(|e| e.is_eof())
        });
        if incomplete {
            "模型返回的 JSON 不完整，请重试或切换模型"
        } else {
            "模型回答未包含有效的 JSON 对象，请重试或切换模型"
        }
    })?;
    Ok(obj)
}

/// 兼容 Markdown 围栏及模型在对象前后的说明文字。
pub fn parse_json_object(raw: &str) -> Option<Value> {
    let trimmed = raw
        .trim()
        .trim_start_matches("```json")
        .trim_start_matches("```")
        .trim_end_matches("```")
        .trim();
    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
        return v.is_object().then_some(v);
    }
    let start = trimmed.find('{')?;
    let end = trimmed.rfind('}')?;
    if end < start {
        return None;
    }
    serde_json::from_str::<Value>(&trimmed[start..=end])
        .ok()
        .filter(Value::is_object)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_arrays_and_unfinished_reasoning() {
        for content in [
            r#"[{"a":1}]"#,
            r#"<think>{"a":1}"#,
            r#"<thought>{"a":1}</thought>"#,
        ] {
            assert!(
                structured_answer(
                    &serde_json::json!({"choices":[{"message":{"content":content}}]})
                )
                .is_err()
            );
        }
    }

    #[test]
    fn structured_persona_response() {
        let options = AiOptions::new(crate::ai_usage::UsageKind::ImportAnalysis, 4096, 60000)
            .temperature(0.25);
        let payload = structured_payload(
            "https://api.deepseek.com/v1/",
            "deepseek-v4-pro",
            "JSON",
            "sample",
            options,
            true,
        );
        assert_eq!(payload["response_format"]["type"], "json_object");
        assert_eq!(payload["thinking"]["type"], "disabled");
        let flash = structured_payload(
            "https://api.deepseek.com",
            "deepseek-flash",
            "JSON",
            "sample",
            options,
            true,
        );
        assert_eq!(flash["thinking"]["type"], "disabled");
        let custom = structured_payload(
            "https://example.com",
            "deepseek-v4-pro",
            "JSON",
            "sample",
            options,
            true,
        );
        assert!(custom.get("thinking").is_none() && custom.get("response_format").is_none());
        let answer = |reason: &str, content: &str| {
            structured_answer(
                &serde_json::json!({"choices":[{"finish_reason":reason,"message":{"reasoning_content":"private","content":content}}]}),
            )
        };
        assert!(answer("length", "{").unwrap_err().contains("截断"));
        assert!(answer("stop", "").unwrap_err().contains("推理"));
        assert!(
            answer("stop", r#"{"profile":{}"#)
                .unwrap_err()
                .contains("不完整")
        );
        assert!(
            structured_answer(&serde_json::json!({"choices":[{"message":{"content":"   "}}]}))
                .unwrap_err()
                .contains("空白")
        );
        assert!(!answer("stop", "private").unwrap_err().contains("private"));
        assert_eq!(
            answer("stop", r#"<think>{example}</think>{"speech":50}"#).unwrap(),
            serde_json::json!({"speech":50})
        );
    }
}
