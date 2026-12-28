//! L2 MyMemory 公开免费翻译接口（免 Key 备选）

use crate::translate::TranslateError;
use serde_json::Value;
use std::time::Duration;

pub fn translate(text: &str, src_is_zh: bool) -> Result<String, TranslateError> {
    let pair = if src_is_zh { "zh-CN|en" } else { "en|zh-CN" };
    let url = format!(
        "https://api.mymemory.translated.net/get?q={}&langpair={}",
        urlencoding::encode(text),
        urlencoding::encode(pair)
    );

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_millis(2500))
        .timeout_read(Duration::from_millis(3000))
        .build();

    let resp = agent.get(&url).call().map_err(TranslateError::from_ureq)?;
    let data: Value = resp
        .into_json()
        .map_err(|e| TranslateError::Other(format!("MyMemory JSON 解析失败: {e}")))?;

    let out = data
        .get("responseData")
        .and_then(|v| v.get("translatedText"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if out.is_empty() {
        return Err(TranslateError::Other("MyMemory 返回空译文".into()));
    }
    Ok(out)
}
