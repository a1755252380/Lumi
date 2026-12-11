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
