//! 仅解析 OpenAI 兼容 SSE 的正文增量，按字节缓存以容忍跨块 UTF-8。
use super::{Failure, diagnostic};
use serde_json::{Value, json};

pub(super) type Emit<'a> = dyn FnMut(&str) -> Result<(), String> + 'a;

#[derive(Default)]
pub(super) struct Stream {
    offset: usize,
    text: String,
    usage: Value,
    finish: Value,
    data: String,
    pub accepted: bool,
    pub had_reasoning: bool,
    done: bool,
    seen: bool,
}
impl Stream {
    pub fn feed(&mut self, bytes: &[u8], host: &str, emit: &mut Emit<'_>) -> Result<bool, Failure> {
        self.accepted = true;
        while let Some(len) = bytes[self.offset..].iter().position(|b| *b == b'\n') {
            let line = std::str::from_utf8(&bytes[self.offset..self.offset + len])
                .map_err(|_| "模型流编码无效")?
                .trim_end_matches('\r');
            self.offset += len + 1;
            if let Some(value) = line.strip_prefix("data:") {
                if !self.data.is_empty() {
                    self.data.push('\n')
                }
                self.data.push_str(value.trim_start());
            } else if line.is_empty() && !self.data.is_empty() {
                let data = std::mem::take(&mut self.data);
                self.seen = true;
                if data.trim() == "[DONE]" {
                    self.done = true;
                    return Ok(true);
                }
                let v: Value = serde_json::from_str(&data).map_err(|_| "模型流格式无效")?;
                if !v["error"].is_null() {
                    return Err(diagnostic::http(host, 200, &data, None));
                }
                if v["usage"].is_object() {
                    self.usage = v["usage"].clone()
                }
                let choice = &v["choices"][0];
                if !choice["finish_reason"].is_null() {
                    self.finish = choice["finish_reason"].clone()
                }
                if choice["delta"]["reasoning_content"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
                {
                    self.had_reasoning = true;
                }
                if let Some(text) = choice["delta"]["content"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                {
                    emit(text)?;
                    self.text.push_str(text);
                }
            }
        }
        Ok(false)
    }
    pub fn response(&self) -> Result<Option<String>, Failure> {
        if !self.seen {
            return Ok(None);
        }
        if !self.done && !self.finish.is_string() {
            return Err("模型流中断，未收到结束标记".into());
        }
        Ok(Some(json!({"choices":[{"message":{"content":self.text},"finish_reason":self.finish}],"usage":self.usage}).to_string()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fragmented_utf8_usage_and_incomplete_stream() {
        let body = "data: {\"choices\":[{\"delta\":{\"content\":\"你好\",\"reasoning_content\":\"private\"}}]}\r\n\r\ndata: {\"usage\":{\"completion_tokens\":2}}\n\n";
        let mut stream = Stream::default();
        let mut out = String::new();
        for n in 1..=body.len() {
            stream
                .feed(&body.as_bytes()[..n], "local", &mut |s| {
                    out.push_str(s);
                    Ok(())
                })
                .unwrap();
        }
        assert_eq!(out, "你好");
        assert!(stream.response().is_err());
        assert!(
            stream
                .feed(
                    format!("{body}data: [DONE]\n\n").as_bytes(),
                    "local",
                    &mut |_| panic!()
                )
                .unwrap()
        );
        let result: Value = serde_json::from_str(&stream.response().unwrap().unwrap()).unwrap();
        assert_eq!(result["usage"]["completion_tokens"], 2);
    }
}
