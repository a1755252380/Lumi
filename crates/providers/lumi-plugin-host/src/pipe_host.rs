use std::{
    collections::{BTreeMap, VecDeque},
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::{Arc, Mutex, mpsc::{self, Receiver, SyncSender}},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_core::event::{
    LumiEvent, MediaProgress, MediaSessionInfo, PluginDockWidget, PluginIslandCard, PluginToast,
    PluginUiPayload,
};
use serde_json::{Value, json};
use windows::{
    Win32::{
        Foundation::{ERROR_IO_PENDING, ERROR_NO_DATA, ERROR_PIPE_CONNECTED, HANDLE, WAIT_OBJECT_0},
        Storage::FileSystem::{
            FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX, ReadFile, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED},
            Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT},
            Threading::{CreateEventW, INFINITE, SetEvent, WaitForMultipleObjects},
        },
    },
    core::{PCWSTR, Result as WinResult},
};

use crate::protocol::{MAX_LINE_BYTES, Request, RpcError, dispatch_line, notification};

pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\lumi-plugin-v1";
const CLIENTS: usize = 4;
const REGISTRATIONS: usize = 32;
const TOASTS: usize = 16;
const COMMAND_CAPACITY: usize = 16;
const WRITE_TIMEOUT_MS: u32 = 1_000;
const MAX_LINES_PER_SECOND: usize = 120;
const MAX_BYTES_PER_SECOND: usize = 512 * 1024;
const MAX_REQUESTS_PER_SECOND: usize = 240;

type Media = (MediaSessionInfo, Option<MediaProgress>);

#[derive(Default)]
pub struct Updates {
    /// Outer None means unchanged. Inner None means the owner released playback.
    pub media: Option<Option<Media>>,
    pub ui: Vec<LumiEvent>,
    pub next_expiration: Option<Instant>,
}

pub struct PipeHost {
    shared: Arc<Shared>,
    workers: Vec<JoinHandle<()>>,
}

struct Shared {
    stop: OwnedHandle,
    signals: Vec<OwnedHandle>,
    state: Mutex<State>,
    post: Box<dyn Fn() -> bool + Send + Sync>,
}

#[derive(Default)]
struct State {
    clients: [Option<Client>; CLIENTS],
    generation: u64,
    media: Option<(u64, Media)>,
    media_dirty: bool,
    widgets: BTreeMap<String, Entry<PluginDockWidget>>,
    cards: BTreeMap<String, Entry<PluginIslandCard>>,
    ui_dirty: bool,
    toasts: VecDeque<PluginToast>,
    posted: bool,
}

struct Client {
    id: u64,
    commands: SyncSender<Vec<u8>>,
}

struct Entry<T> {
    value: T,
    owner: Option<u64>,
    ephemeral: bool,
    expires: Option<Instant>,
}

impl PipeHost {
    pub fn start(post: impl Fn() -> bool + Send + Sync + 'static) -> io::Result<Self> {
        Self::start_with_name(DEFAULT_PIPE_NAME, post)
    }

    pub fn start_with_name(name: &str, post: impl Fn() -> bool + Send + Sync + 'static) -> io::Result<Self> {
        if !name.starts_with(r"\\.\pipe\") || name.contains('\0') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid local pipe name"));
        }
        let name: Vec<_> = name.encode_utf16().chain([0]).collect();
        let instances: Vec<_> = (0..CLIENTS)
            .map(|slot| Ok((create_pipe(&name, slot == 0)?, create_event(true)?, create_event(true)?)))
            .collect::<io::Result<_>>()?;
        let shared = Arc::new(Shared {
            stop: create_event(true)?,
            signals: (0..CLIENTS).map(|_| create_event(false)).collect::<io::Result<_>>()?,
            state: Mutex::new(State::default()),
            post: Box::new(post),
        });
        let mut host = Self { shared, workers: Vec::with_capacity(CLIENTS) };
        for (slot, (pipe, read, write)) in instances.into_iter().enumerate() {
            let shared = Arc::clone(&host.shared);
            let worker = thread::Builder::new().name(format!("aether-plugin-{slot}"))
                .spawn(move || listen(&pipe, &read, &write, &shared, slot))?;
            host.workers.push(worker);
        }
        Ok(host)
    }

    pub fn take_updates(&self) -> Updates {
        let mut state = self.shared.state.lock().unwrap();
        state.posted = false;
        state.expire(Instant::now());
        let mut updates = Updates::default();
        if std::mem::take(&mut state.media_dirty) {
            updates.media = Some(state.media.as_ref().map(|(_, value)| value.clone()));
        }
        if std::mem::take(&mut state.ui_dirty) {
            updates.ui.push(LumiEvent::PluginPayload(PluginUiPayload::Registrations {
                widgets: state.widgets.values().map(|entry| entry.value.clone()).collect(),
                cards: state.cards.values().map(|entry| entry.value.clone()).collect(),
            }));
        }
        updates.ui.extend(state.toasts.drain(..).map(|toast| LumiEvent::PluginPayload(PluginUiPayload::Toast(toast))));
        updates.next_expiration = state.cards.values().filter_map(|entry| entry.expires).min();
        updates
    }

    pub fn seek(&self, seconds: f64) -> bool {
        seconds.is_finite() && self.send("media.seek", json!({"position_secs":seconds}))
    }

    pub fn toggle(&self) -> bool { self.send("media.toggle", json!({})) }
    pub fn next(&self) -> bool { self.send("media.next", json!({})) }
    pub fn previous(&self) -> bool { self.send("media.prev", json!({})) }

    fn send(&self, method: &str, params: Value) -> bool {
        let state = self.shared.state.lock().unwrap();
        let Some((owner, _)) = state.media.as_ref() else { return false };
        state.clients.iter().enumerate().find_map(|(slot, client)| {
            let client = client.as_ref().filter(|client| client.id == *owner)?;
            Some(client.commands.try_send(notification(method, params.clone())).is_ok()
                && unsafe { SetEvent(raw(&self.shared.signals[slot])) }.is_ok())
        }).unwrap_or(false)
    }
}

impl Drop for PipeHost {
    fn drop(&mut self) {
        let _ = unsafe { SetEvent(raw(&self.shared.stop)) };
        for worker in self.workers.drain(..) {
            let _ = worker.join();
        }
    }
}

impl State {
    fn connect(&mut self, slot: usize, commands: SyncSender<Vec<u8>>) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        let id = self.generation;
        self.clients[slot] = Some(Client { id, commands });
        id
    }

    fn disconnect(&mut self, slot: usize, id: u64) {
        self.clients[slot] = None;
        self.clear_media(id);
        self.ui_dirty |= detach(&mut self.widgets, id) | detach(&mut self.cards, id);
    }

    fn clear_media(&mut self, id: u64) {
        if self.media.as_ref().is_some_and(|(owner, _)| *owner == id) {
            self.media = None;
            self.media_dirty = true;
        }
    }

    fn expire(&mut self, now: Instant) {
        let before = self.cards.len();
        self.cards.retain(|_, entry| entry.expires.is_none_or(|deadline| now < deadline));
        self.ui_dirty |= before != self.cards.len();
    }

    fn apply(&mut self, id: u64, request: Request) -> Result<(), RpcError> {
        let now = Instant::now();
        self.expire(now);
        let entry = |ephemeral, expires| (Some(id), ephemeral, expires);
        match request {
            Request::MediaUpdate(info, progress) => {
                self.media = Some((id, (info, progress)));
                self.media_dirty = true;
            }
            Request::MediaClear => self.clear_media(id),
            Request::RegisterDock(value, ephemeral) => {
                let (owner, ephemeral, expires) = entry(ephemeral, None);
                register(&mut self.widgets, value.id.clone(), Entry {value, owner, ephemeral, expires})?;
                self.ui_dirty = true;
            }
            Request::RegisterCard(value, ephemeral, ttl) => {
                let (owner, ephemeral, expires) = entry(ephemeral, ttl.map(|ttl| now + ttl));
                register(&mut self.cards, value.id.clone(), Entry {value, owner, ephemeral, expires})?;
                self.ui_dirty = true;
            }
            Request::UnregisterDock(key) => self.ui_dirty |= remove(&mut self.widgets, &key, id)?,
            Request::UnregisterCard(key) => self.ui_dirty |= remove(&mut self.cards, &key, id)?,
            Request::Toast(toast) => {
                if self.toasts.len() == TOASTS {
                    return Err(RpcError::Capacity);
                }
                self.toasts.push_back(toast);
            }
        }
        Ok(())
    }
}

fn register<T>(entries: &mut BTreeMap<String, Entry<T>>, key: String, value: Entry<T>) -> Result<(), RpcError> {
    if let Some(old) = entries.get(&key) {
        if old.owner.is_some() && old.owner != value.owner {
            return Err(RpcError::Ownership);
        }
    } else if entries.len() == REGISTRATIONS {
        return Err(RpcError::Capacity);
    }
    entries.insert(key, value);
    Ok(())
}

fn remove<T>(entries: &mut BTreeMap<String, Entry<T>>, key: &str, id: u64) -> Result<bool, RpcError> {
    if entries.get(key).and_then(|entry| entry.owner).is_some_and(|owner| owner != id) {
        return Err(RpcError::Ownership);
    }
    Ok(entries.remove(key).is_some())
}

fn detach<T>(entries: &mut BTreeMap<String, Entry<T>>, id: u64) -> bool {
    let before = entries.len();
    entries.retain(|_, entry| {
        if entry.owner == Some(id) {
            entry.owner = None;
            !entry.ephemeral
        } else {
            true
        }
    });
    entries.len() != before
}

impl Shared {
    fn post_updates(&self, state: &mut State) {
        if !state.posted && (state.media_dirty || state.ui_dirty || !state.toasts.is_empty()) {
            state.posted = (self.post)();
        }
    }
}

fn create_pipe(name: &[u16], first: bool) -> io::Result<OwnedHandle> {
    let mut mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
    if first {
        mode |= FILE_FLAG_FIRST_PIPE_INSTANCE;
    }
    let pipe = unsafe {
        CreateNamedPipeW(PCWSTR(name.as_ptr()), mode,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            CLIENTS as u32, 4096, 4096, 0, None)
    };
    if pipe.is_invalid() {
        Err(io::Error::last_os_error())
    } else {
        Ok(unsafe { OwnedHandle::from_raw_handle(pipe.0) })
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn create_event(manual_reset: bool) -> io::Result<OwnedHandle> {
    let event = unsafe { CreateEventW(None, manual_reset, false, PCWSTR::null()) }
        .map_err(io::Error::other)?;
    // CreateEventW returns an owned handle on success.
    Ok(unsafe { OwnedHandle::from_raw_handle(event.0) })
}

// The calling thread must keep the operation and its buffer alive until completion,
// including when CancelIoEx races with a successful completion.
fn cancel(pipe: HANDLE, operation: &OVERLAPPED) {
    let mut bytes = 0;
    unsafe {
        let _ = CancelIoEx(pipe, Some(operation));
        let _ = GetOverlappedResult(pipe, operation, &mut bytes, true);
    }
}

fn complete(pipe: HANDLE, operation: &OVERLAPPED) -> WinResult<u32> {
    let mut bytes = 0;
    unsafe { GetOverlappedResult(pipe, operation, &mut bytes, false) }?;
    Ok(bytes)
}

fn overlapped(event: HANDLE) -> OVERLAPPED {
    OVERLAPPED {
        hEvent: event,
        ..Default::default()
    }
}

fn wait_io(
    pipe: HANDLE,
    operation: &OVERLAPPED,
    started: WinResult<()>,
    stop: HANDLE,
    timeout: u32,
) -> Option<u32> {
    match started {
        Ok(()) => complete(pipe, operation).ok(),
        Err(error) if error.code() == ERROR_IO_PENDING.to_hresult() => {
            if unsafe { WaitForMultipleObjects(&[stop, operation.hEvent], false, timeout) }.0
                == WAIT_OBJECT_0.0 + 1
            {
                complete(pipe, operation).ok()
            } else {
                cancel(pipe, operation);
                None
            }
        }
        Err(_) => None,
    }
}


fn listen(pipe: &OwnedHandle, event: &OwnedHandle, write: &OwnedHandle, shared: &Shared, slot: usize) {
    let pipe = raw(pipe);
    let event = raw(event);
    let stop = raw(&shared.stop);
    loop {
        if unsafe { WaitForMultipleObjects(&[stop], false, 0) } == WAIT_OBJECT_0 {
            break;
        }
        let mut connect = overlapped(event);
        let started = unsafe { ConnectNamedPipe(pipe, Some(&mut connect)) };
        match started {
            Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult() => {}
            Err(error) if error.code() == ERROR_NO_DATA.to_hresult() => {
                let _ = unsafe { DisconnectNamedPipe(pipe) };
                continue;
            }
            started => {
                if wait_io(pipe, &connect, started, stop, INFINITE).is_none() {
                    break;
                }
            }
        }
        if unsafe { WaitForMultipleObjects(&[stop], false, 0) } == WAIT_OBJECT_0 {
            break;
        }
        let (sender, receiver) = mpsc::sync_channel(COMMAND_CAPACITY);
        let id = shared.state.lock().unwrap().connect(slot, sender);
        Session { pipe, read: event, write: raw(write), shared, slot, id }.run(&receiver);
        {
            let mut state = shared.state.lock().unwrap();
            state.disconnect(slot, id);
            shared.post_updates(&mut state);
        }
        let _ = unsafe { DisconnectNamedPipe(pipe) };
        if unsafe { WaitForMultipleObjects(&[stop], false, 0) } == WAIT_OBJECT_0 {
            break;
        }
    }
}

struct Session<'a> {
    pipe: HANDLE,
    read: HANDLE,
    write: HANDLE,
    shared: &'a Shared,
    slot: usize,
    id: u64,
}

impl Session<'_> {
    fn write_line(&self, line: &[u8]) -> bool {
        let mut operation = overlapped(self.write);
        let started = unsafe { WriteFile(self.pipe, Some(line), None, Some(&mut operation)) };
        wait_io(self.pipe, &operation, started, raw(&self.shared.stop), WRITE_TIMEOUT_MS) == Some(line.len() as u32)
    }

    fn reverse(&self, receiver: &Receiver<Vec<u8>>) -> bool {
        receiver.try_iter().take(COMMAND_CAPACITY).all(|packet| {
            let owner = self.shared.state.lock().unwrap().media.as_ref().map(|(id, _)| *id);
            owner != Some(self.id) || self.write_line(&packet)
        })
    }

    fn run(&self, commands: &Receiver<Vec<u8>>) {
        let handles = [raw(&self.shared.stop), self.read, raw(&self.shared.signals[self.slot])];
        let mut lines = Lines::default();
        let mut bytes = [0; 4096];
        let mut quota = Quota::new();
        loop {
            if !self.reverse(commands) {
                return;
            }
            let mut operation = overlapped(self.read);
            let started = unsafe { ReadFile(self.pipe, Some(&mut bytes), None, Some(&mut operation)) };
            if let Err(error) = started {
                if error.code() != ERROR_IO_PENDING.to_hresult() {
                    return;
                }
                loop {
                    match unsafe { WaitForMultipleObjects(&handles, false, INFINITE) }.0 {
                        1 => break,
                        2 if self.reverse(commands) => {}
                        _ => {
                            cancel(self.pipe, &operation);
                            return;
                        }
                    }
                }
            }
            let Ok(count) = complete(self.pipe, &operation) else { return };
            if count == 0 || unsafe { WaitForMultipleObjects(&handles[..1], false, 0) } == WAIT_OBJECT_0 {
                return;
            }
            quota.refresh();
            quota.bytes += count as usize;
            if quota.bytes > MAX_BYTES_PER_SECOND {
                return;
            }
            if !lines.push(&bytes[..count as usize], |line| {
                quota.lines += 1;
                if quota.lines > MAX_LINES_PER_SECOND {
                    return false;
                }
                let Some(line) = line else { return true };
                let reply = dispatch_line(line, |request| {
                    quota.requests += 1;
                    if quota.requests > MAX_REQUESTS_PER_SECOND {
                        return Err(RpcError::Capacity);
                    }
                    let mut state = self.shared.state.lock().unwrap();
                    let result = state.apply(self.id, request);
                    self.shared.post_updates(&mut state);
                    result
                });
                quota.requests <= MAX_REQUESTS_PER_SECOND && reply.is_none_or(|reply| self.write_line(&reply))
            }) {
                return;
            }
        }
    }
}

struct Quota {
    began: Instant,
    bytes: usize,
    lines: usize,
    requests: usize,
}

impl Quota {
    fn new() -> Self {
        Self { began: Instant::now(), bytes: 0, lines: 0, requests: 0 }
    }

    fn refresh(&mut self) {
        if self.began.elapsed() >= Duration::from_secs(1) {
            *self = Self::new();
        }
    }
}

#[derive(Default)]
struct Lines {
    line: Vec<u8>,
    oversized: bool,
}

impl Lines {
    fn push(&mut self, bytes: &[u8], mut visit: impl FnMut(Option<&[u8]>) -> bool) -> bool {
        for chunk in bytes.split_inclusive(|&byte| byte == b'\n') {
            let body = chunk.strip_suffix(b"\n").unwrap_or(chunk);
            if !self.oversized {
                if self.line.len() + body.len() > MAX_LINE_BYTES {
                    self.line.clear();
                    self.oversized = true;
                } else {
                    self.line.extend_from_slice(body);
                }
            }
            if chunk.len() != body.len() {
                if !visit((!self.oversized).then_some(self.line.as_slice())) {
                    return false;
                }
                self.line.clear();
                self.oversized = false;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::{File, OpenOptions},
        io::{BufRead, BufReader, Write},
        sync::atomic::{AtomicUsize, Ordering},
    };

    const WAIT: Duration = Duration::from_secs(5);

    fn open(name: &str) -> File {
        OpenOptions::new().read(true).write(true).open(name).unwrap()
    }

    fn endpoint() -> String {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        format!(r"\\.\pipe\aether-plugin-test-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed))
    }

    #[test]
    fn active_client_receives_reverse_commands_with_another_client_connected() {
        let name = endpoint();
        let (tx, rx) = mpsc::channel();
        let host = PipeHost::start_with_name(&name, move || tx.send(()).is_ok()).unwrap();
        assert!(PipeHost::start_with_name(&name, || true).is_err());
        let mut media = open(&name);
        let mut widget = open(&name);
        writeln!(media, "{}", json!({"jsonrpc":"2.0","method":"media.update","params":{"title":"Track","is_playing":true}})).unwrap();
        rx.recv_timeout(WAIT).unwrap();
        assert!(matches!(host.take_updates().media, Some(Some((media, _))) if media.title == "Track"));
        writeln!(widget, "{}", json!({"jsonrpc":"2.0","method":"register_island_card","params":{"id":"card","title":"Card"}})).unwrap();
        rx.recv_timeout(WAIT).unwrap();
        assert!(matches!(&host.take_updates().ui[..], [LumiEvent::PluginPayload(PluginUiPayload::Registrations { cards, .. })] if cards.len() == 1));
        drop(widget);
        rx.recv_timeout(WAIT).unwrap();
        let update = host.take_updates();
        assert!(update.media.is_none());
        assert!(matches!(&update.ui[..], [LumiEvent::PluginPayload(PluginUiPayload::Registrations { cards, .. })] if cards.is_empty()));
        assert!(host.seek(42.0));
        assert!(host.toggle());
        assert!(host.next());
        assert!(host.previous());
        let (reply_tx, replies) = mpsc::channel();
        let reader = thread::spawn(move || {
            let mut media = BufReader::new(media);
            for _ in 0..4 {
                let mut line = String::new();
                media.read_line(&mut line).unwrap();
                reply_tx.send(serde_json::from_str::<Value>(&line).unwrap()).unwrap();
            }
        });
        for (method, params) in [
            ("media.seek", json!({"position_secs":42.0})),
            ("media.toggle", json!({})),
            ("media.next", json!({})),
            ("media.prev", json!({})),
        ] {
            assert_eq!(replies.recv_timeout(WAIT).unwrap(), json!({"jsonrpc":"2.0","method":method,"params":params}));
        }
        reader.join().unwrap();
        rx.recv_timeout(WAIT).unwrap();
        assert!(matches!(host.take_updates().media, Some(None)));
        assert!(!host.toggle());
    }

    #[test]
    fn ownership_caps_expiry_and_persistence_are_bounded() {
        let mut state = State::default();
        let card = |id| PluginIslandCard {
            id, title: "Title".into(), body: String::new(), progress: None, badge: None, accent_rgb: None,
        };
        for index in 0..REGISTRATIONS {
            state.apply(1, Request::RegisterCard(card(format!("card{index}")), index != 0, Some(Duration::from_secs(1)))).unwrap();
        }
        assert_eq!(state.apply(2, Request::UnregisterCard("card0".into())), Err(RpcError::Ownership));
        assert_eq!(state.apply(1, Request::RegisterCard(card("extra".into()), true, None)), Err(RpcError::Capacity));
        state.disconnect(0, 1);
        assert_eq!(state.cards.len(), 1);
        state.expire(Instant::now() + Duration::from_secs(2));
        assert!(state.cards.is_empty());
    }

    #[test]
    fn framing_recovers_from_an_oversized_fragment() {
        let mut frame = Lines::default();
        assert!(frame.push(&vec![b'x'; MAX_LINE_BYTES], |_| panic!("no newline")));
        let mut replies = Vec::new();
        assert!(frame.push(b"x\nvalid\n", |line| {
            replies.push(line.map(<[u8]>::to_vec));
            true
        }));
        assert_eq!(replies, [None, Some(b"valid".to_vec())]);
    }

    #[test]
    fn shutdown_interrupts_idle_clients_and_listeners() {
        let name = endpoint();
        let host = PipeHost::start_with_name(&name, || true).unwrap();
        let _client = open(&name);
        let (sender, receiver) = mpsc::channel();
        let shutdown = thread::spawn(move || {
            drop(host);
            sender.send(()).unwrap();
        });
        receiver.recv_timeout(WAIT).unwrap();
        shutdown.join().unwrap();
        assert!(PipeHost::start_with_name(&name, || true).is_ok());
    }
}
