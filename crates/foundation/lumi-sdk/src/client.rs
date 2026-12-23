use std::{io, time::Duration};

use serde_json::{Value, json};

use crate::{
    PROTOCOL_VERSION, invalid,
    pipe::Pipe,
    rpc::{self, HelloResult, HostSnapshot, Message},
};

const IO_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Client {
    pipe: Pipe,
    next_id: u64,
    pub generation: u64,
    pub snapshot: HostSnapshot,
}

impl Client {
    pub fn from_host_args(plugin_id: &str) -> io::Result<Self> {
        let mut pipe_name = None;
        let mut host_pid = None;
        for arg in std::env::args().skip(1) {
            if let Some(name) = arg.strip_prefix("--aether-pipe=") {
                pipe_name = Some(name.to_owned());
            } else if let Some(pid) = arg.strip_prefix("--aether-host-pid=") {
                host_pid = pid.parse().ok();
            }
        }
        Self::connect(
            &pipe_name.ok_or_else(|| invalid("missing --aether-pipe"))?,
            host_pid.ok_or_else(|| invalid("missing --aether-host-pid"))?,
            plugin_id,
        )
    }

    pub fn connect(name: &str, host_pid: u32, plugin_id: &str) -> io::Result<Self> {
        let mut pipe = Pipe::open(name, Some(host_pid))?;
        pipe.send(
            &Message::call(
                Some(1),
                rpc::HELLO,
                json!({
                    "plugin_id": plugin_id,
                    "protocol": PROTOCOL_VERSION,
                }),
            ),
            IO_TIMEOUT,
        )?;
        let hello: HelloResult = serde_json::from_value(pipe.receive(IO_TIMEOUT)?.result(1)?)?;
        if hello.protocol != PROTOCOL_VERSION {
            return Err(invalid("unsupported host protocol"));
        }
        let Message::Call(snapshot) = pipe.receive(IO_TIMEOUT)? else {
            return Err(invalid("missing initial snapshot"));
        };
        if snapshot.method != rpc::SNAPSHOT || snapshot.id.is_some() {
            return Err(invalid("missing initial snapshot"));
        }
        Ok(Self {
            pipe,
            next_id: 2,
            generation: hello.generation,
            snapshot: serde_json::from_value(snapshot.params)?,
        })
    }

    /// Send after applying the initial snapshot. Match the response while continuing to handle host calls.
    pub fn ready(&mut self) -> io::Result<u64> {
        self.request(rpc::READY, Value::Null)
    }

    /// 发起单轮 AI 文本生成请求并返回 RPC 请求 ID；调用方需在主循环中继续处理宿主消息并按 ID 匹配回复。
    pub fn ai_generate(&mut self, request: &rpc::AiGenerateRequest) -> io::Result<u64> {
        if !request.valid() {
            return Err(invalid("invalid ai.generate request"));
        }
        self.request(rpc::AI_GENERATE, serde_json::to_value(request)?)
    }

    /// 发起插件独立多轮 AI 对话请求并返回 RPC 请求 ID；会话历史由插件自行维护，宿主不读写陪伴记忆。
    pub fn ai_chat(&mut self, request: &rpc::AiChatRequest) -> io::Result<u64> {
        if !request.valid() {
            return Err(invalid("invalid ai.chat request"));
        }
        self.request(rpc::AI_CHAT, serde_json::to_value(request)?)
    }

    /// 开始流式会话，按 request_id 接收 ai.delta 通知，最后用完整响应替换预览。
    pub fn ai_stream(&mut self, request: &rpc::AiChatRequest) -> io::Result<u64> {
        if !request.valid() {
            return Err(invalid("invalid ai.chat request"));
        }
        self.request(rpc::AI_STREAM, serde_json::to_value(request)?)
    }

    pub fn request(&mut self, method: &str, params: Value) -> io::Result<u64> {
        let id = self.next_id;
        self.next_id = id
            .checked_add(1)
            .ok_or_else(|| invalid("RPC IDs exhausted"))?;
        self.pipe
            .send(&Message::call(Some(id), method, params), IO_TIMEOUT)?;
        Ok(id)
    }

    pub fn notify(&mut self, method: &str, params: Value) -> io::Result<()> {
        self.pipe
            .send(&Message::call(None, method, params), IO_TIMEOUT)
    }

    pub fn receive(&mut self, timeout: Duration) -> io::Result<Message> {
        self.pipe.receive(timeout)
    }

    pub fn reply(&mut self, id: u64, result: Value) -> io::Result<()> {
        self.pipe.send(&Message::success(id, result), IO_TIMEOUT)
    }

    pub fn reject(&mut self, id: u64, code: i32, message: &str) -> io::Result<()> {
        self.pipe
            .send(&Message::failure(id, code, message), IO_TIMEOUT)
    }
}
