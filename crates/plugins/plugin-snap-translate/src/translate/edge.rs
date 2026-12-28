//! L2 Microsoft Edge 免费翻译端点（免 Key 备选）

use crate::translate::TranslateError;
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct CachedToken {
    jwt: String,
    fetched_at: Instant,
}

static EDGE_TOKEN: Mutex<Option<CachedToken>> = Mutex::new(None);

fn get_edge_token(agent: &ureq::Agent) -> Result<String, TranslateError> {
    if let Ok(guard) = EDGE_TOKEN.lock() {
        if let Some(ref cached) = *guard {
            if cached.fetched_at.elapsed() < Duration::from_secs(480) {
                return Ok(cached.jwt.clone());
            }
        }
    }

    let resp = agent
        .get("https://edge.microsoft.com/translate/auth")
        .call()
        .map_err(TranslateError::from_ureq)?;
    let token = resp
        .into_string()
        .map_err(|e| TranslateError::Other(format!("Edge token 读取失败: {e}")))?
        .trim()
        .to_string();
    if token.is_empty() {
        return Err(TranslateError::Other("Edge token 为空".into()));
    }

    if let Ok(mut guard) = EDGE_TOKEN.lock() {
        *guard = Some(CachedToken {
            jwt: token.clone(),
            fetched_at: Instant::now(),
        });
    }
    Ok(token)
}

pub fn translate(text: &str, src_is_zh: bool) -> Result<String, TranslateError> {
    let from = if src_is_zh { "zh-Hans" } else { "en" };
    let to = if src_is_zh { "en" } else { "zh-Hans" };

    let agent = ureq::AgentBuilder::new()
        .try_proxy_from_env(true)
        .timeout_connect(Duration::from_millis(2000))
        .timeout_read(Duration::from_millis(2500))
        .build();

    let token = get_edge_token(&agent)?;
    let url = format!(
        "https://api-edge.cognitive.microsofttranslator.com/translate?from={from}&to={to}&api-version=3.0&includeSentenceLength=false"
    );

    let resp = agent
        .post(&url)
        .set("Authorization", &format!("Bearer {token}"))
        .set("Content-Type", "application/json")
        .send_json(json!([{ "Text": text }]))
        .map_err(TranslateError::from_ureq)?;

    let data: Value = resp
        .into_json()
        .map_err(|e| TranslateError::Other(format!("Edge JSON 解析失败: {e}")))?;

    let out = data
        .get(0)
        .and_then(|v| v.get("translations"))
        .and_then(|v| v.get(0))
        .and_then(|v| v.get("text"))
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();

    if out.is_empty() {
        return Err(TranslateError::Other("Edge 返回空译文".into()));
    }
    Ok(out)
}
