//! 仅限宿主使用。身份、授权和生命周期来自宿主，绝不反序列化插件自报的权限。
use super::{AiService, Message};
use crate::{ai_usage::shared::Ticket, chat_context::estimate_cost};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

#[derive(Clone)]
struct Limits {
    route: String,
    day: u64,
    rpm: u32,
}

/// 一个实例绑定一次已核验的插件连接。断开或重连前由宿主撤销授权，旧请求不得交付。
pub struct PluginAccess {
    id: String,
    stopped: Arc<AtomicBool>,
    grant: Mutex<Option<Arc<Limits>>>,
}

impl PluginAccess {
    /// stopped 使用宿主 Worker 的停止标记，禁止将此对象交给外部 SDK。
    pub fn new(id: &str, stopped: Arc<AtomicBool>) -> Result<Self, String> {
        if id.is_empty()
            || id.len() > 128
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            return Err("插件标识无效".into());
        }
        Ok(Self {
            id: id.to_owned(),
            stopped,
            grant: Mutex::new(None),
        })
    }

    /// 仅在用户确认后由宿主调用。重设限额使旧授权失效，不清除当日计数。
    pub fn authorize(&self, day: u64, rpm: u32) -> Result<(), String> {
        self.authorize_route(day, rpm, "")
    }
    /// 由宿主固定路由，空值继续跟随默认渠道，指定渠道失效时禁止回退。
    pub fn authorize_route(&self, day: u64, rpm: u32, route: &str) -> Result<(), String> {
        if !route.is_empty()
            && !crate::config::BUBBLE_AI_PRESETS
                .iter()
                .any(|p| p.id == route)
        {
            return Err("指定渠道不可用".into());
        }
        if day == 0 || !(1..=60).contains(&rpm) || self.stopped.load(Ordering::Acquire) {
            return Err("授权条件无效".into());
        }
        *self.grant.lock().map_err(|_| "授权状态不可用")? = Some(Arc::new(Limits {
            day,
            rpm,
            route: route.to_owned(),
        }));
        Ok(())
    }
    pub fn revoke(&self) {
        *self.grant.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn current(&self) -> Result<Arc<Limits>, String> {
        if self.stopped.load(Ordering::Acquire) {
            return Err("插件已停止".into());
        }
        self.grant
            .lock()
            .map_err(|_| "授权状态不可用")?
            .clone()
            .ok_or_else(|| "插件未获 AI 授权".into())
    }
    fn check(&self, grant: &Arc<Limits>) -> Result<(), String> {
        if !Arc::ptr_eq(&self.current()?, grant) {
            return Err("插件授权已变更".into());
        }
        Ok(())
    }

    /// 限制输入、输出及超时。请求仅接受本次文本，不携带聊天上下文、模型地址或密钥。
    pub fn generate(
        &self,
        service: &AiService,
        system: &str,
        input: &str,
        max_tokens: u32,
    ) -> Result<String, String> {
        self.generate_messages(
            service,
            &[Message::System(system), Message::User(input)],
            max_tokens,
        )
    }

    /// 供插件独立多轮会话使用。仅允许宿主组装消息列表（含可选人格风格前缀），不读写宿主聊天记忆。
    pub fn generate_messages(
        &self,
        service: &AiService,
        messages: &[Message<'_>],
        max_tokens: u32,
    ) -> Result<String, String> {
        let grant = self.current()?;
        self.request(&grant, service, messages, max_tokens, None)
    }

    /// 入队时绑定授权版本，重连或换渠道后不能把旧请求交给新授权。
    pub fn session(self: &Arc<Self>) -> Result<PluginSession, String> {
        Ok(PluginSession {
            access: self.clone(),
            grant: self.current()?,
        })
    }

    fn request(
        &self,
        grant: &Arc<Limits>,
        service: &AiService,
        messages: &[Message<'_>],
        max_tokens: u32,
        mut emit: Option<&mut super::stream::Emit<'_>>,
    ) -> Result<String, String> {
        let total_bytes: usize = messages
            .iter()
            .map(|m| match m {
                Message::System(s) | Message::User(s) | Message::Assistant(s) => s.len(),
            })
            .fold(0usize, usize::saturating_add);
        if messages.is_empty()
            || messages.len() > 25
            || total_bytes > 40 * 1024
            || !(1..=2048).contains(&max_tokens)
        {
            return Err("插件请求超出长度限制".into());
        }
        let estimated: usize = messages
            .iter()
            .map(|m| match m {
                Message::System(s) | Message::User(s) | Message::Assistant(s) => estimate_cost(s),
            })
            .fold(0usize, usize::saturating_add);
        super::diagnostic::run(30000, |timeout| {
            self.check(grant)?;
            let ticket = Ticket::plugin(&self.id, estimated, max_tokens, grant.day, grant.rpm)?;
            self.check(grant)?;
            let reply = if let Some(callback) = emit.as_mut() {
                service.plugin_request(
                    messages,
                    max_tokens,
                    ticket,
                    timeout,
                    Some(&mut |delta| {
                        self.check(grant)?;
                        callback(delta)
                    }),
                )?
            } else {
                service.plugin_request(messages, max_tokens, ticket, timeout, None)?
            };
            self.check(grant)?;
            Ok(reply.text)
        })
    }
}

#[derive(Clone)]
pub struct PluginSession {
    access: Arc<PluginAccess>,
    grant: Arc<Limits>,
}
impl PluginSession {
    pub fn valid(&self) -> bool {
        self.access.check(&self.grant).is_ok()
    }
    /// 从同一授权快照选择渠道并完成一次逻辑调用。回调在工作线程执行，禁止直接操作 UI。
    pub fn run(
        &self,
        config: &crate::config::BubbleAi,
        messages: &[Message<'_>],
        max_tokens: u32,
        emit: Option<&mut super::stream::Emit<'_>>,
    ) -> Result<String, String> {
        let result = (|| {
            self.access.check(&self.grant)?;
            let mut selected = config.clone();
            let route = &self.grant.route;
            if !route.is_empty() {
                if !selected.has_configured_key(route) {
                    return Err("指定渠道未配置密钥".into());
                }
                selected.ensure_migrated();
                selected.provider.clone_from(route);
            }
            let service = AiService::from_selected(&selected)?;
            self.access
                .request(&self.grant, &service, messages, max_tokens, emit)
        })();
        crate::ai_usage::shared::plugin_result(&self.access.id, &result);
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn plugin_route_retry_stream_and_usage() {
        use std::{
            io::{BufRead, BufReader, Read, Write},
            net::TcpListener,
            time::Duration,
        };
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut cfg = crate::config::BubbleAi {
            provider: "zhipu".into(),
            ..Default::default()
        };
        cfg.profiles.insert(
            "custom".into(),
            crate::config::BubbleAiProviderProfile {
                api_key: "fake-route".into(),
                base_url: format!("http://{}", server.local_addr().unwrap()),
                model: "selected-plugin".into(),
                ..Default::default()
            },
        );
        let thread = std::thread::spawn(move || {
            for status in ["429 Too Many Requests", "200 OK"] {
                let (mut socket, _) = server.accept().unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(4)))
                    .unwrap();
                let mut reader = BufReader::new(&socket);
                let mut len = 0;
                for line in reader.by_ref().lines() {
                    let line = line.unwrap();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(v) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap()
                    }
                }
                let mut bytes = vec![0; len];
                reader.read_exact(&mut bytes).unwrap();
                let payload: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(payload["model"], "selected-plugin");
                assert_eq!(payload["stream"], true);
                let body = if status.starts_with("429") {
                    r#"{"error":{"code":"rate_limit_exceeded"}}"#
                } else {
                    "data: {\"choices\":[{\"delta\":{\"content\":\"你\"}}]}\n\ndata: {\"choices\":[{\"delta\":{\"content\":\"好\"}}]}\n\ndata: {\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":2}}\n\ndata: [DONE]\n\n"
                };
                write!(
                    socket,
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
        });
        let access =
            Arc::new(PluginAccess::new("test.stream", Arc::new(AtomicBool::new(false))).unwrap());
        access.authorize_route(1024, 2, "custom").unwrap();
        let session = access.session().unwrap();
        let mut chunks = Vec::new();
        let messages = [Message::User("ping")];
        let answer = session
            .run(
                &cfg,
                &messages,
                32,
                Some(&mut |s| {
                    chunks.push(s.to_owned());
                    Ok(())
                }),
            )
            .unwrap();
        assert_eq!(answer, "你好");
        assert_eq!(chunks, ["你", "好"]);
        thread.join().unwrap();
        assert!(
            session
                .run(&cfg, &messages, 32, None)
                .unwrap_err()
                .contains("频繁")
        );
        let data = crate::ai_usage::shared::today().unwrap();
        let stats = &data.sources["plugin:test.stream"];
        assert_eq!(
            (
                stats.tokens,
                stats.requests,
                stats.succeeded,
                stats.failed,
                stats.reserved
            ),
            (7, 1, 1, 1, 0)
        );
        access.authorize_route(1024, 2, "deepseek").unwrap();
        assert!(!session.valid());
        assert!(
            access
                .session()
                .unwrap()
                .run(&cfg, &messages, 32, None)
                .unwrap_err()
                .contains("指定渠道")
        );
    }

    #[test]
    fn stopped_revoked_and_replaced_grants_never_deliver() {
        let stop = Arc::new(AtomicBool::new(false));
        let access = PluginAccess::new("example.test", stop.clone()).unwrap();
        assert!(access.current().is_err());
        assert!(access.authorize(0, 1).is_err());
        assert!(access.authorize(100, 61).is_err());
        access.authorize(100, 1).unwrap();
        let pending = access.current().unwrap();
        access.revoke();
        assert!(access.check(&pending).is_err());
        access.authorize(100, 1).unwrap();
        assert!(access.check(&pending).is_err());
        let current = access.current().unwrap();
        stop.store(true, Ordering::Release);
        assert!(access.check(&current).is_err());
        assert!(access.authorize(100, 1).is_err());
    }
}
