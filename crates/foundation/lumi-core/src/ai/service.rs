//! 仅供第一方工作线程使用。每次调用借用本次消息，不保存人格、历史或响应。
use super::{ChatReply, Message};
use crate::{
    ai_usage::{UsageKind, global, shared::Ticket},
    chat_context::estimate_cost,
    config::{AiTask, BubbleAi},
};

use super::{
    diagnostic::{self, Failure},
    structured::{structured_answer, structured_payload},
};
use serde_json::Value;

/// 单次请求参数。来源由第一方调用方指定，仅供本地记账，不发送给模型。
#[derive(Clone, Copy)]
pub struct AiOptions {
    pub source: UsageKind,
    pub max_tokens: u32,
    pub timeout_ms: i32,
    pub temperature: f32,
}

impl AiOptions {
    pub fn new(source: UsageKind, max_tokens: u32, timeout_ms: i32) -> Self {
        Self {
            source,
            max_tokens,
            timeout_ms,
            temperature: 0.85,
        }
    }

    pub fn temperature(mut self, value: f32) -> Self {
        self.temperature = value;
        self
    }

    fn validate(self) -> Result<(), String> {
        if self.max_tokens == 0 || self.timeout_ms <= 0 || !(0.0..=2.0).contains(&self.temperature)
        {
            return Err("输出上限和超时必须为正数，温度须在 0 到 2 之间".into());
        }
        Ok(())
    }
}

/// 兼容设置中心现有的渠道检测与模型工具。业务生成请求使用 AiService。
pub fn validate_credentials(config: &BubbleAi) -> Result<(String, String, String), String> {
    let base_url = config.resolved_base_url().trim().to_owned();
    if base_url.is_empty() {
        return Err("请先填写自定义 Base URL".into());
    }
    super::parse_endpoint_for(&base_url, "/chat/completions")?;
    let model = config.resolved_model().trim().to_owned();
    if model.is_empty() {
        return Err("请先选择推荐模型或填写自定义模型名称".into());
    }
    let api_key = config
        .resolved_api_key()
        .ok_or_else(|| "请先填写 API Key（或配置 Windows 凭据 bubble_ai_api_key）".to_owned())?;
    Ok((base_url, model, api_key))
}

/// 单次任务的渠道快照。含凭据，不派生 Debug，不通过插件协议传递。
pub struct AiService {
    url: String,
    model: String,
    key: String,
}

impl AiService {
    /// 先按任务选渠道，再读取该渠道凭据，禁止跨渠道回退。
    pub fn for_task(config: &BubbleAi, task: AiTask) -> Result<Self, String> {
        Self::from_selected(&config.for_task(task)?)
    }

    /// 已在调度阶段选定渠道时使用，凭据读取仍须在工作线程执行。
    pub fn from_selected(config: &BubbleAi) -> Result<Self, String> {
        let (url, model, key) = validate_credentials(config)?;
        Ok(Self { url, model, key })
    }

    /// 模型发现发生在选定模型之前，只要求渠道地址和凭据。
    pub fn fetch_models(config: &BubbleAi, timeout_ms: i32) -> Result<Vec<String>, String> {
        if timeout_ms <= 0 {
            return Err("超时必须为正数".into());
        }
        let base_url = config.resolved_base_url().trim().to_owned();
        if base_url.is_empty() {
            return Err("请先填写该渠道的自定义 Base URL".into());
        }
        let api_key = config.resolved_api_key().ok_or_else(|| {
            "请先填写该渠道的 API Key（或配置 Windows 凭据 bubble_ai_api_key）".to_owned()
        })?;
        let body_text = diagnostic::run(timeout_ms, |left| {
            super::request_once(&base_url, "/models", &api_key, None, left)
        })?;
        let parsed: Value =
            serde_json::from_str(&body_text).map_err(|_| "解析模型列表 JSON 失败")?;
        let mut models: Vec<String> = parsed
            .get("data")
            .and_then(Value::as_array)
            .map(|arr| {
                arr.iter()
                    .filter_map(|item| item.get("id").and_then(Value::as_str))
                    .map(|id| id.trim().trim_start_matches("models/").to_owned())
                    .filter(|id| !id.is_empty())
                    .collect()
            })
            .unwrap_or_default();
        models.sort();
        models.dedup();
        models.truncate(80);
        if models.is_empty() {
            return Err("接口已返回，但未解析到可用模型（可点击「官方列表 ↗」查看）".into());
        }
        Ok(models)
    }

    /// 单轮请求在此统一预留并结算额度。失败由预留对象释放。
    pub fn generate(
        &self,
        kind: UsageKind,
        system: &str,
        input: &str,
        max_tokens: u32,
        timeout_ms: i32,
    ) -> Result<ChatReply, String> {
        self.generate_with(system, input, AiOptions::new(kind, max_tokens, timeout_ms))
    }

    /// 自定义温度的独立文本任务，不接受其他会话的历史。
    ///
    /// ```no_run
    /// use lumi_core::{ai::{AiOptions, AiService}, ai_usage::UsageKind, config::{AiTask, BubbleAi}};
    /// fn bubble(config: &BubbleAi, event: &str) -> Result<String, String> {
    ///     let ai = AiService::for_task(config, AiTask::Live)?;
    ///     let options = AiOptions::new(UsageKind::L3, 64, 1200).temperature(0.7);
    ///     Ok(ai.generate_with("生成一句简短的中文提醒", event, options)?.text)
    /// }
    /// ```
    pub fn generate_with(
        &self,
        system: &str,
        input: &str,
        options: AiOptions,
    ) -> Result<ChatReply, String> {
        let response = self.request(system, input, options, false)?;
        super::structured::check_choice(&response)?;
        let reply = super::reply_from_value(&response)?;
        if reply.text.is_empty() {
            return Err("模型返回了空白答案".into());
        }
        Ok(reply)
    }

    /// 要求最终答案为 JSON 对象，业务字段与取值范围仍由调用方校验。
    ///
    /// ```no_run
    /// use lumi_core::{ai::{AiOptions, AiService}, ai_usage::UsageKind, config::{AiTask, BubbleAi}};
    /// fn lines(config: &BubbleAi, event: &str) -> Result<Vec<String>, String> {
    ///     let ai = AiService::for_task(config, AiTask::Persona)?;
    ///     let options = AiOptions::new(UsageKind::LineGen, 512, 15000).temperature(0.25);
    ///     let obj = ai.generate_json("仅输出含 lines 字符串数组的 JSON 对象", event, options)?;
    ///     serde_json::from_value(obj["lines"].clone()).map_err(|_| "台词格式错误".into())
    /// }
    /// ```
    pub fn generate_json(
        &self,
        system: &str,
        input: &str,
        options: AiOptions,
    ) -> Result<Value, String> {
        structured_answer(&self.request(system, input, options, true)?)
    }

    fn request(
        &self,
        system: &str,
        input: &str,
        options: AiOptions,
        json: bool,
    ) -> Result<Value, String> {
        options.validate()?;
        let estimated = estimate_cost(system) + estimate_cost(input);
        let body = structured_payload(&self.url, &self.model, system, input, options, json);
        diagnostic::run(options.timeout_ms, |left| {
            let reservation = global().reserve(options.source, estimated, options.max_tokens)?;
            let ticket = Ticket::builtin(options.source, estimated)?;
            self.post_metered(&body, left, ticket, Some(reservation))
                .map_err(|err| {
                    if options.source == UsageKind::ConnectionTest {
                        err.for_test()
                    } else {
                        err
                    }
                })
        })
    }

    // 计费成功与答案能否解析是两个独立结果。插件使用独立预留，不占用陪伴进程预算。
    fn post_metered(
        &self,
        body: &Value,
        timeout_ms: i32,
        ticket: Ticket,
        local: Option<crate::ai_usage::UsageReservation>,
    ) -> Result<Value, Failure> {
        let raw = super::post_payload(&self.url, &self.key, body, timeout_ms)?;
        Self::settle_reply(raw, ticket, local)
    }

    fn settle_reply(
        raw: String,
        ticket: Ticket,
        local: Option<crate::ai_usage::UsageReservation>,
    ) -> Result<Value, Failure> {
        // 服务端已返回成功，即使内容不符合业务格式，也应按实报或估算结算。
        let parsed = serde_json::from_str::<Value>(&raw);
        let usage = parsed.as_ref().ok().map(|v| &v["usage"]);
        let input = usage.and_then(|v| v["prompt_tokens"].as_u64());
        let output = usage.and_then(|v| v["completion_tokens"].as_u64());
        if let Some(reservation) = local {
            reservation.commit(input, output);
        }
        // 服务商可能已经扣费，不因汇总写入失败丢弃有效回复或诱发重试。
        if ticket.finish(input, output).is_err() {
            eprintln!("AI 共享用量未能结算，今日统计可能不完整");
        }
        parsed.map_err(|_| "AI 服务返回的响应无法解析，请检查接口地址和代理".into())
    }

    /// 聊天、重试和摘要在外层按各自上下文预留并结算，此处不得重复记账。
    pub fn send_reserved(
        &self,
        messages: &[Message<'_>],
        max_tokens: u32,
        timeout_ms: i32,
        temperature: f32,
    ) -> Result<ChatReply, String> {
        self.send_reserved_for(
            UsageKind::Chat,
            messages,
            max_tokens,
            timeout_ms,
            temperature,
        )
    }

    /// 标明已由业务预留的来源，摘要不占用聊天专属并发槽。
    pub fn send_reserved_for(
        &self,
        kind: UsageKind,
        messages: &[Message<'_>],
        max_tokens: u32,
        timeout_ms: i32,
        temperature: f32,
    ) -> Result<ChatReply, String> {
        let estimate = messages
            .iter()
            .map(|m| match m {
                Message::System(t) | Message::User(t) | Message::Assistant(t) => estimate_cost(t),
            })
            .sum();
        let ticket = Ticket::builtin(kind, estimate)?;
        let payload = super::message_payload(&self.model, messages, max_tokens, temperature);
        let response = self
            .post_metered(&payload, timeout_ms, ticket, None)
            .map_err(|e| e.message)?;
        super::reply_from_value(&response)
    }

    pub(super) fn plugin_request(
        &self,
        messages: &[Message<'_>],
        max_tokens: u32,
        ticket: Ticket,
        timeout: i32,
        emit: Option<&mut super::stream::Emit<'_>>,
    ) -> Result<ChatReply, Failure> {
        let mut payload = super::message_payload(&self.model, messages, max_tokens, 0.85);
        let mut had_reasoning = false;
        let response = if let Some(emit) = emit {
            payload["stream"] = Value::Bool(true);
            let mut stream = super::stream::Stream::default();
            let bytes = serde_json::to_vec(&payload).map_err(|_| "无法编码请求")?;
            match super::transport(
                &self.url,
                "/chat/completions",
                &self.key,
                Some(&bytes),
                timeout,
                Some((&mut stream, emit)),
            ) {
                Ok(raw) => {
                    had_reasoning = stream.had_reasoning;
                    Self::settle_reply(raw, ticket, None)?
                }
                Err(mut err) => {
                    // 已开始生成时即使断流或撤权也可能计费，保守结算且禁止重发。
                    if stream.accepted {
                        err.prevent_retry();
                        let _ = ticket.finish(None, None);
                    }
                    #[cfg(not(test))]
                    diagnostic::log(&err, true);
                    return Err(err);
                }
            }
        } else {
            self.post_metered(&payload, timeout, ticket, None)?
        };
        // 插件自由文本（含流式）允许在达到 max_tokens 时保留已生成的有效正文，
        // 避免丢弃已推流且已计费的内容；但推理耗尽导致无正文、内容过滤或拒答仍必须报错。
        super::structured::check_choice_safety(&response)?;
        let choice = &response["choices"][0];
        let truncated = choice["finish_reason"].as_str() == Some("length");
        had_reasoning |= choice["message"]["reasoning_content"]
            .as_str()
            .is_some_and(|s| !s.is_empty());
        let reply = super::reply_from_value(&response)?;
        let trimmed = reply.text.trim_start();
        let unfinished_thinking =
            trimmed.starts_with("<think>") || trimmed.starts_with("<thought>");
        if reply.text.is_empty() || unfinished_thinking {
            if truncated {
                return Err(
                    "模型达到输出上限前未生成最终正文，请改用非推理模型或缩短输入后重试".into(),
                );
            }
            if had_reasoning || unfinished_thinking {
                return Err("模型只返回了推理内容，没有最终答案。请切换非推理模型后重试".into());
            }
            return Err("模型返回了空白答案".into());
        }
        Ok(reply)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::BubbleAiProviderProfile;
    use serde_json::{Value, json};
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
        thread,
        time::Duration,
    };

    #[test]
    fn explicit_route_never_uses_default_key() {
        let mut config = BubbleAi {
            api_key: "default-test".into(),
            ..Default::default()
        };
        config.routes.persona = "custom".into();
        assert!(AiService::for_task(&config, AiTask::Persona).is_err());
        config.profiles.insert(
            "custom".into(),
            BubbleAiProviderProfile {
                api_key: "selected-test".into(),
                model: "selected".into(),
                base_url: "http://127.0.0.1".into(),
                ..Default::default()
            },
        );
        let service = AiService::for_task(&config, AiTask::Persona).unwrap();
        assert_eq!(service.key, "selected-test");
        assert_eq!(service.model, "selected");
    }

    #[test]
    fn invalid_options_and_private_error_details() {
        let options = AiOptions::new(UsageKind::L2, 128, 1000);
        for value in [f32::NAN, -0.1, 2.1] {
            assert!(options.temperature(value).validate().is_err());
        }
        assert!(AiOptions::new(UsageKind::L2, 0, 1000).validate().is_err());
        assert!(AiOptions::new(UsageKind::L2, 1, 0).validate().is_err());
        for status in [401, 429] {
            assert!(
                !diagnostic::http("example.org", status, "private", None)
                    .message
                    .contains("private")
            );
        }
    }

    #[test]
    fn connection_test_releases_rejected_attempt_and_only_bills_success() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = AiService {
            url: format!("http://{}", listener.local_addr().unwrap()),
            model: "test".into(),
            key: "fake".into(),
        };
        let server = thread::spawn(move || {
            for (status, body) in [
                (
                    "429 Too Many Requests",
                    r#"{"error":{"code":"rate_limit_exceeded","message":"private"}}"#,
                ),
                (
                    "200 OK",
                    r#"{"choices":[{"message":{"content":"OK"}}],"usage":{"prompt_tokens":4,"completion_tokens":1}}"#,
                ),
            ] {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut len = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(length) = line.to_ascii_lowercase().strip_prefix("content-length:")
                    {
                        len = length.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; len]).unwrap();
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let source = UsageKind::ConnectionTest;
        let before = global().snapshot().stats(source);
        let reply = service.generate(source, "test", "ping", 32, 6000).unwrap();
        assert_eq!(reply.text, "OK");
        server.join().unwrap();
        let after = global().snapshot().stats(source);
        assert_eq!(after.requests, before.requests + 1);
        assert_eq!(after.counted_tokens(), before.counted_tokens() + 5);
    }

    #[test]
    fn single_turn_does_not_inherit_chat_history_or_temperature() {
        // 同一渠道先聊天再生成气泡，核对实际发出的请求，不访问外部模型。
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let service = AiService {
            url: format!("http://{}", listener.local_addr().unwrap()),
            model: "test".into(),
            key: "fake".into(),
        };
        let server = thread::spawn(move || {
            let mut bodies = Vec::new();
            for index in 0..6 {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut size = None;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        size = Some(value.trim().parse::<usize>().unwrap());
                    }
                }
                let mut body = vec![0; size.unwrap()];
                reader.read_exact(&mut body).unwrap();
                bodies.push(serde_json::from_slice::<Value>(&body).unwrap());
                let reply = if index == 2 || index == 5 {
                    r#"{"choices":[{"message":{"content":{"result":42}}}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#
                } else {
                    r#"{"choices":[{"message":{"content":"ok"}}],"usage":{"prompt_tokens":3,"completion_tokens":1}}"#
                };
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    reply.len(),
                    reply
                )
                .unwrap();
            }
            bodies
        });
        service
            .send_reserved(
                &[
                    Message::System("persona"),
                    Message::Assistant("history"),
                    Message::User("chat"),
                ],
                600,
                5000,
                0.5,
            )
            .unwrap();
        let before = global().snapshot().stats(UsageKind::L3);
        service
            .generate(UsageKind::L3, "bubble", "event", 64, 5000)
            .unwrap();
        let options = AiOptions::new(UsageKind::L2, 256, 5000).temperature(0.25);
        let initial = global().snapshot().stats(UsageKind::L2);
        assert_eq!(
            service.generate_json("JSON", "question", options).unwrap(),
            json!({"result":42})
        );
        assert!(service.generate_json("JSON", "bad", options).is_err());
        let stats = global().snapshot().stats(UsageKind::L2);
        assert_eq!(stats.requests, initial.requests + 2);
        assert_eq!(stats.counted_tokens(), initial.counted_tokens() + 8);
        let access = super::super::PluginAccess::new(
            "example.mock",
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .unwrap();
        assert!(access.generate(&service, "plugin", "input", 32).is_err());
        access.authorize(1000, 1).unwrap();
        assert_eq!(
            access.generate(&service, "plugin", "input", 32).unwrap(),
            "ok"
        );
        assert!(
            access
                .generate(&service, "plugin", "input", 32)
                .unwrap_err()
                .contains("频繁")
        );
        let assistant = UsageKind::Assistant;
        let previous = global().snapshot().stats(assistant);
        let parsed = service.generate_json("timer", "one minute", AiOptions::new(assistant, 64, 5000)).unwrap();
        assert_eq!(parsed, json!({"result":42}));
        let current = global().snapshot().stats(assistant);
        assert_eq!(current.requests, previous.requests + 1);
        assert_eq!(current.counted_tokens(), previous.counted_tokens() + 4);
        let daily = crate::ai_usage::shared::today().unwrap();
        assert_eq!(daily.sources[assistant.label()].tokens, 4);
        assert_eq!(daily.sources["plugin:example.mock"].tokens, 4);
        let bodies = server.join().unwrap();
        assert_eq!(
            bodies[5]["messages"],
            json!([{"role":"system","content":"timer"},{"role":"user","content":"one minute"}])
        );
        assert_eq!(
            bodies[4]["messages"],
            json!([{"role":"system","content":"plugin"},{"role":"user","content":"input"}])
        );
        assert_eq!(bodies[2]["temperature"], 0.25);
        assert_eq!(bodies[2]["max_tokens"], 256);
        assert_eq!(bodies[0]["messages"][1]["content"], "history");
        assert_eq!(bodies[0]["temperature"], 0.5);
        assert_eq!(
            bodies[1]["messages"],
            json!([{"role":"system","content":"bubble"},{"role":"user","content":"event"}])
        );
        assert_eq!(bodies[1]["max_tokens"], 64);
        assert_eq!(bodies[1]["temperature"], json!(0.85_f32));
        let after = global().snapshot().stats(UsageKind::L3);
        assert_eq!(after.requests, before.requests + 1);
        assert_eq!(after.counted_tokens(), before.counted_tokens() + 4);
    }

    #[test]
    fn plugin_request_keeps_truncated_text_and_rejects_reasoning_only_exhaustion() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = crate::config::BubbleAi {
            provider: "custom".into(),
            ..Default::default()
        };
        cfg.profiles.insert(
            "custom".into(),
            BubbleAiProviderProfile {
                api_key: "fake".into(),
                base_url: format!("http://{}", listener.local_addr().unwrap()),
                model: "test-model".into(),
                ..Default::default()
            },
        );
        let server = thread::spawn(move || {
            let responses = [
                // 1. 流式达到输出上限但已输出有效正文：应保留正文而非报错丢弃
                (
                    true,
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"先想一下\"}}]}\n\n\
                     data: {\"choices\":[{\"delta\":{\"content\":\"星语指引正文\"},\"finish_reason\":\"length\"}]}\n\n\
                     data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":20}}\n\n\
                     data: [DONE]\n\n",
                ),
                // 2. 流式思考耗尽上限且无正文：应明确提示改用非推理模型
                (
                    true,
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"很长的推理过程\"},\"finish_reason\":\"length\"}]}\n\n\
                     data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":960}}\n\n\
                     data: [DONE]\n\n",
                ),
                // 3. 非流式未闭合 <think> 且达到上限：绝不把推理标签当作正文返回
                (
                    false,
                    r#"{"choices":[{"finish_reason":"length","message":{"content":"<think>仍在思考中"}}],"usage":{"prompt_tokens":10,"completion_tokens":960}}"#,
                ),
                // 4. 内容过滤仍须拦截
                (
                    false,
                    r#"{"choices":[{"finish_reason":"content_filter","message":{"content":"被过滤"}}],"usage":{"prompt_tokens":10,"completion_tokens":5}}"#,
                ),
            ];
            for (sse, body) in responses {
                let (mut socket, _) = listener.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut len = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                reader.read_exact(&mut vec![0; len]).unwrap();
                let ct = if sse {
                    "text/event-stream"
                } else {
                    "application/json"
                };
                write!(
                    socket,
                    "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });

        let access = std::sync::Arc::new(
            super::super::PluginAccess::new(
                "test.tarot.trunc",
                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            )
            .unwrap(),
        );
        access.authorize_route(100_000, 10, "custom").unwrap();
        let session = access.session().unwrap();
        let messages = [Message::User("请解牌")];

        let mut chunks = Vec::new();
        let ok_text = session
            .run(
                &cfg,
                &messages,
                960,
                Some(&mut |delta| {
                    chunks.push(delta.to_owned());
                    Ok(())
                }),
            )
            .unwrap();
        assert_eq!(ok_text, "星语指引正文");
        assert_eq!(chunks, ["星语指引正文"]);

        let err_reasoning = session
            .run(&cfg, &messages, 960, Some(&mut |_| Ok(())))
            .unwrap_err();
        assert!(
            err_reasoning.contains("输出上限")
                && err_reasoning.contains("非推理模型")
                && !err_reasoning.contains("样本"),
            "{err_reasoning}"
        );

        let err_think = session.run(&cfg, &messages, 960, None).unwrap_err();
        assert!(
            err_think.contains("输出上限") && !err_think.contains("<think>"),
            "{err_think}"
        );

        let err_filter = session.run(&cfg, &messages, 960, None).unwrap_err();
        assert!(err_filter.contains("内容过滤"), "{err_filter}");

        server.join().unwrap();
    }
}
