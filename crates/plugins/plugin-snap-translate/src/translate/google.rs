//! L1 Google 免费网页端点（1.5s 短超时，遵循宿主注入的系统代理环境变量）

use crate::translate::TranslateError;
use serde_json::Value;
use std::time::Duration;

pub fn translate(text: &str, src_is_zh: bool) -> Result<String, TranslateError> {
    let sl = if src_is_zh { "zh-CN" } else { "en" };
    let tl = if src_is_zh { "en" } else { "zh-CN" };
    let url = format!(
        "https://translate.googleapis.com/translate_a/single?client=gtx&sl={sl}&tl={tl}&dt=t&q={}",
        urlencoding::encode(text)
    );

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_millis(1500))
        .timeout_read(Duration::from_millis(2000))
        .build();

    let resp = agent.get(&url).call().map_err(TranslateError::from_ureq)?;
    let data: Value = resp
        .into_json()
        .map_err(|e| TranslateError::Other(format!("Google JSON 解析失败: {e}")))?;

    let mut out = String::new();
    if let Some(segments) = data.get(0).and_then(|v| v.as_array()) {
        for seg in segments {
            if let Some(piece) = seg.get(0).and_then(|v| v.as_str()) {
                out.push_str(piece);
            }
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        return Err(TranslateError::Other("Google 返回空译文".into()));
    }
    Ok(trimmed)
}
