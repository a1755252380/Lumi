use std::{
    collections::VecDeque,
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_sdk::{
    MAX_FRAME, PROTOCOL_VERSION, PluginConfig, invalid,
    pipe::Pipe,
    rpc::{self, Hello, HelloResult, HostSnapshot, Message, WallpaperApplied, WallpaperThemeHint},
    slots::{ACTION_INVOKE, SLOT_REMOVE, SLOT_UPSERT},
};
use serde::Serialize;
use serde_json::{Value, json};

use crate::{
    child::Child,
    dev_config::{Candidate, random_suffix},
    slots::SlotHub,
    supervisor::HostPluginEvent,
};

const POLL: Duration = Duration::from_millis(75);
const WRITE: Duration = Duration::from_millis(500);
const STARTUP: Duration = Duration::from_secs(5);
const HEARTBEAT: Duration = Duration::from_secs(5);
const STOP_TIMEOUT: Duration = Duration::from_secs(2);
static GENERATION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Serialize)]
pub(crate) struct Status {
    pub state: &'static str,
    pub detail: String,
    #[serde(skip)]
    overlay: Option<(rpc::PanelOverlay, Instant)>,
}

fn publish(status: &Mutex<Status>, state: &'static str, detail: impl Into<String>) {
    let mut status = status.lock().unwrap();
    status.state = state;
    status.detail = detail.into();
    if state != "running" {
        status.overlay = None;
    }
}

pub(crate) struct Worker {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<bool>,
    status: Arc<Mutex<Status>>,
    config: Arc<Mutex<Option<PluginConfig>>>,
    notifications: Arc<Mutex<VecDeque<(String, Value)>>>,
}

impl Worker {
    pub fn start(
        candidate: Candidate,
        slots: Arc<SlotHub>,
        host_events: Arc<Mutex<VecDeque<HostPluginEvent>>>,
    ) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let status = Arc::new(Mutex::new(Status {
            state: "starting",
            detail: String::new(),
            overlay: None,
        }));
        let config = Arc::new(Mutex::new(None));
        let notifications = Arc::new(Mutex::new(VecDeque::new()));
        let pending_config = Arc::clone(&config);
        let pending_notifications = Arc::clone(&notifications);
        let thread = {
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            thread::Builder::new()
                .name(format!("extension-{}", candidate.manifest.id))
                .spawn(move || {
                    supervise(
                        &candidate,
                        &stop,
                        &status,
                        &pending_config,
                        &pending_notifications,
                        &slots,
                        &host_events,
                    )
                })?
        };
        Ok(Self {
            stop,
            thread,
            status,
            config,
            notifications,
        })
    }

    pub fn status(&self) -> Status {
        self.status.lock().unwrap().clone()
    }

    pub fn apply(&self, config: PluginConfig) {
        *self.config.lock().unwrap() = Some(config);
    }

    pub fn notify(&self, method: &str, params: Value) {
        let mut queue = self.notifications.lock().unwrap();
        if queue.len() >= 32 {
            queue.pop_front();
        }
        queue.push_back((method.into(), params));
    }

    // 每个会话最多保留一层。只允许与当前令牌匹配的回复，超时和重启均失效。
    pub fn overlay(&self, answer: Option<rpc::OverlayResult>) -> Option<rpc::PanelOverlay> {
        let mut status = self.status.lock().unwrap();
        let (overlay, since) = status.overlay.as_ref()?;
        if since.elapsed() > Duration::from_secs(120) {
            status.overlay = None;
            return None;
        }
        if let Some(mut answer) = answer.filter(|a| a.token == overlay.token) {
            answer.confirmed &= overlay.kind == rpc::OverlayKind::Confirm;
            status.overlay = None;
            drop(status);
            self.notify(rpc::PANEL_OVERLAY_RESULT, json!(answer));
            return None;
        }
        Some(overlay.clone())
    }

    pub fn signal_stop(&self) {
        self.stop.store(true, Relaxed);
    }

    pub fn join(self) -> io::Result<String> {
        self.signal_stop();
        if self.thread.join().unwrap_or(false) {
            Ok(self.status.lock().unwrap().detail.clone())
        } else {
            Err(invalid("plugin exit could not be confirmed"))
        }
    }
}

/// 只有首个序控工作线程可领取登录任务。握手前失败可在原线程重试，
/// ready 已应答后插件可能已开始执行队列，后续崩溃重启或热重载都不能重复执行。
struct LoginTicket(bool);

impl LoginTicket {
    fn claim(claimed: &AtomicBool, eligible: bool) -> Self {
        Self(eligible && !claimed.swap(true, Relaxed))
    }

    fn pending(&self, age: Duration) -> bool {
        self.0 && age < Duration::from_secs(90)
    }

    fn acknowledge(&mut self) {
        self.0 = false;
    }
}

fn supervise(
    candidate: &Candidate,
    stop: &AtomicBool,
    status: &Mutex<Status>,
    config: &Mutex<Option<PluginConfig>>,
    notifications: &Mutex<VecDeque<(String, Value)>>,
    slots: &Arc<SlotHub>,
    host_events: &Mutex<VecDeque<HostPluginEvent>>,
) -> bool {
    static CLAIMED: AtomicBool = AtomicBool::new(false);
    static WINDOW: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    let window = *WINDOW.get_or_init(Instant::now);
    let mut login = LoginTicket::claim(
        &CLAIMED,
        candidate.manifest.id == "startup" && std::env::args_os().any(|a| a == "--lumi-login"),
    );
    let mut failures = 0;
    while !stop.load(Relaxed) {
        publish(status, "starting", "");
        let started = Instant::now();
        let (result, exited) = match launch(candidate, login.pending(window.elapsed())) {
            Ok((mut child, mut pipe, initial)) => {
                let result = serve(
                    &mut pipe,
                    &child,
                    candidate,
                    initial,
                    &mut login,
                    stop,
                    status,
                    config,
                    notifications,
                    slots,
                    host_events,
                );
                let exited = child.wait(Duration::ZERO) || child.terminate();
                (result, exited)
            }
            Err(error) => (Err(error), true),
        };
        if !exited {
            publish(status, "failed", "process exit could not be confirmed");
            return false;
        }
        if stop.load(Relaxed) {
            publish(
                status,
                "stopped",
                result
                    .err()
                    .map_or_else(String::new, |error| error.to_string()),
            );
            return true;
        }
        if started.elapsed() >= Duration::from_secs(60) {
            failures = 0;
        }
        failures += 1;
        let detail = result
            .err()
            .map_or_else(|| "process exited".into(), |error| error.to_string());
        if failures >= 4 {
            publish(status, "failed", detail);
            return true;
        }
        publish(status, "retrying", detail);
        let until = Instant::now() + Duration::from_millis(250 << (failures - 1));
        while !stop.load(Relaxed) && Instant::now() < until {
            thread::sleep(POLL);
        }
    }
    true
}

fn launch(candidate: &Candidate, login: bool) -> io::Result<(Child, Pipe, PluginConfig)> {
    let config = candidate.effective_config()?;
    let name = format!(r"\\.\pipe\lumi-managed-{}", random_suffix()?);
    let pipe = Pipe::listen(&name)?;
    let child = Child::spawn(&candidate.executable, &name, login)?;
    Ok((child, pipe, config))
}

#[allow(clippy::too_many_arguments)]
fn serve(
    pipe: &mut Pipe,
    child: &Child,
    candidate: &Candidate,
    initial: PluginConfig,
    login: &mut LoginTicket,
    stop: &AtomicBool,
    status: &Mutex<Status>,
    config: &Mutex<Option<PluginConfig>>,
    notifications: &Mutex<VecDeque<(String, Value)>>,
    slots: &Arc<SlotHub>,
    host_events: &Mutex<VecDeque<HostPluginEvent>>,
) -> io::Result<()> {
    let deadline = Instant::now() + STARTUP;
    loop {
        alive(child)?;
        startup_budget(stop, deadline)?;
        match pipe.accept(POLL) {
            Ok(pid) if pid == child.pid => {
                alive(child)?;
                break;
            }
            Ok(_) => pipe.disconnect(),
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => return Err(error),
        }
    }
    let Message::Call(call) = startup_receive(pipe, child, stop, deadline)? else {
        return Err(invalid("expected plugin.hello"));
    };
    let request_id = call
        .id
        .ok_or_else(|| invalid("plugin.hello must be a request"))?;
    let hello: Hello = serde_json::from_value(call.params)?;
    if call.method != rpc::HELLO
        || hello.plugin_id != candidate.manifest.id
        || hello.protocol != PROTOCOL_VERSION
    {
        pipe.send(
            &Message::failure(request_id, -32010, "plugin identity or protocol mismatch"),
            WRITE,
        )?;
        return Err(invalid("plugin identity or protocol mismatch"));
    }
    let hello = HelloResult {
        protocol: PROTOCOL_VERSION,
        generation: GENERATION.fetch_add(1, Relaxed),
    };
    pipe.send(
        &Message::success(request_id, serde_json::to_value(&hello)?),
        WRITE,
    )?;
    let mut applied_revision = initial.revision;
    pipe.send(
        &Message::call(
            None,
            rpc::SNAPSHOT,
            serde_json::to_value(HostSnapshot {
                config: initial,
                data_dir: (candidate.manifest.id != "weather").then(|| candidate.data_dir().to_owned()),
            })?,
        ),
        WRITE,
    )?;
    let ready = match startup_receive(pipe, child, stop, deadline) {
        Err(error) if error.kind() == io::ErrorKind::Interrupted => {
            return shutdown(pipe, child, 1);
        }
        result => result?,
    };
    let Message::Call(ready) = ready else {
        return Err(invalid("expected plugin.ready"));
    };
    if ready.method != rpc::READY || !ready.params.is_null() {
        return Err(invalid("expected plugin.ready"));
    }
    let id = ready
        .id
        .ok_or_else(|| invalid("plugin.ready must be a request"))?;
    pipe.send(&Message::success(id, Value::Null), WRITE)?;
    login.acknowledge();
    publish(status, "running", "");
    let slot_session = slots.open(&candidate.manifest, hello.generation, &candidate.package_dir);

    let mut next_ping = Instant::now() + HEARTBEAT;
    let mut next_id = 1;
    let mut pending = None;
    let mut rate_window = Instant::now();
    let mut frames = 0;
    let mut bytes = 0;
    let receives_anchor = candidate.manifest.kind == lumi_sdk::PluginKind::Sidecar
        && candidate.manifest.capabilities.iter().any(|value| value == "sidecar-anchor");
    let mut sent_anchor = None;
    let mut persona = crate::persona::Subscription::default();
    while !stop.load(Relaxed) {
        alive(child)?;
        let now = Instant::now();
        while let Some((method, params)) = notifications.lock().unwrap().pop_front() {
            pipe.send(&Message::call(None, method, params), WRITE)?;
        }
        if let Some(update) = persona.changed(&candidate.manifest.id, &slots.persona) {
            pipe.send(&update, WRITE)?;
        }
        if receives_anchor {
            let anchor = *slots.sidecar_anchor.lock().unwrap();
            if sent_anchor != Some(anchor) {
                pipe.send(&Message::call(None, rpc::SIDECAR_ANCHOR, serde_json::to_value(anchor)?), WRITE)?;
                sent_anchor = Some(anchor);
            }
        }
        if let Some((_, deadline, _, _)) = pending {
            if now >= deadline {
                return Err(invalid("plugin did not acknowledge host request"));
            }
        } else {
            let latest = config
                .lock()
                .unwrap()
                .take()
                .filter(|value| value.revision > applied_revision);
            let (method, params, revision) = if let Some(value) = latest {
                let revision = value.revision;
                (
                    rpc::CONFIG_APPLY,
                    serde_json::to_value(value)?,
                    Some(revision),
                )
            } else if let Some(action) = slot_session.next_action() {
                (ACTION_INVOKE, serde_json::to_value(action)?, None)
            } else if now >= next_ping {
                (rpc::PING, Value::Null, None)
            } else {
                ("", Value::Null, None)
            };
            if !method.is_empty() {
                pipe.send(&Message::call(Some(next_id), method, params), WRITE)?;
                pending = Some((next_id, now + STOP_TIMEOUT, revision, method));
                next_id += 1;
                next_ping = now + HEARTBEAT;
            }
        }
        match pipe.receive(POLL) {
            Ok(message) => {
                if now.duration_since(rate_window) >= Duration::from_secs(1) {
                    rate_window = now;
                    frames = 0;
                    bytes = 0;
                }
                frames += 1;
                bytes += message.encode()?.len();
                if frames > 120 || bytes > 8 * MAX_FRAME {
                    return Err(invalid("plugin exceeded its RPC rate limit"));
                }
                match message {
                    Message::Call(call) => {
                        if call.method == rpc::PERSONA_CURRENT {
                            if let Some(reply) = persona.request(&call, &candidate.manifest, &slots.persona) {
                                pipe.send(&reply, WRITE)?;
                            }
                            continue;
                        }
                        let outcome = match call.method.as_str() {
                            rpc::PING => Ok(()),
                            rpc::PANEL_OVERLAY => serde_json::from_value::<rpc::PanelOverlay>(call.params)
                                .map_err(io::Error::from)
                                .and_then(|overlay| {
                                    if !overlay.valid() {
                                        return Err(invalid("invalid panel overlay"));
                                    }
                                    let mut state = status.lock().unwrap();
                                    if overlay.kind != rpc::OverlayKind::Close {
                                        state.overlay = Some((overlay, Instant::now()));
                                    } else if state.overlay.as_ref().is_some_and(|(o, _)| o.token == overlay.token) {
                                        state.overlay = None;
                                    }
                                    Ok(())
                                }),
                            SLOT_UPSERT => serde_json::from_value(call.params)
                                .map_err(io::Error::from)
                                .and_then(|update| {
                                    slot_session.upsert(&candidate.manifest, update)
                                }),
                            SLOT_REMOVE => serde_json::from_value(call.params)
                                .map_err(io::Error::from)
                                .and_then(|address| slot_session.remove(address)),
                            rpc::WALLPAPER_THEME_HINT => {
                                serde_json::from_value::<WallpaperThemeHint>(call.params)
                                    .map_err(io::Error::from)
                                    .map(|hint| {
                                        host_events
                                            .lock()
                                            .unwrap()
                                            .push_back(HostPluginEvent::WallpaperThemeHint {
                                                light: hint.light,
                                            });
                                        slots.wake();
                                    })
                            }
                            rpc::WALLPAPER_APPLIED => {
                                serde_json::from_value::<WallpaperApplied>(call.params)
                                    .map_err(io::Error::from)
                                    .map(|applied| {
                                        host_events
                                            .lock()
                                            .unwrap()
                                            .push_back(HostPluginEvent::WallpaperApplied {
                                                id: applied.id,
                                                title: applied.title,
                                                light: applied.light,
                                            });
                                        slots.wake();
                                    })
                            }
                            _ => Err(invalid("unknown plugin RPC method")),
                        };
                        if let Some(id) = call.id {
                            let response = match outcome {
                                Ok(()) => Message::success(id, Value::Null),
                                Err(error) => Message::failure(id, -32602, error.to_string()),
                            };
                            pipe.send(&response, WRITE)?;
                        }
                    }
                    response => {
                        let (id, _, revision, method) = pending
                            .take()
                            .ok_or_else(|| invalid("unexpected RPC response"))?;
                        match response.result(id) {
                            Ok(_) => {
                                if let Some(revision) = revision {
                                    applied_revision = revision;
                                    publish(status, "running", "");
                                }
                            }
                            Err(error) if revision.is_some() => {
                                publish(status, "running", format!("config apply: {error}"))
                            }
                            Err(_) if method == ACTION_INVOKE => {}
                            Err(error) => return Err(error),
                        }
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            Err(error) => return Err(error),
        }
    }
    shutdown(pipe, child, next_id)
}

fn alive(child: &Child) -> io::Result<()> {
    if child.wait(Duration::ZERO) {
        Err(io::ErrorKind::BrokenPipe.into())
    } else {
        Ok(())
    }
}

fn startup_budget(stop: &AtomicBool, deadline: Instant) -> io::Result<()> {
    if stop.load(Relaxed) {
        return Err(io::ErrorKind::Interrupted.into());
    }
    if Instant::now() >= deadline {
        Err(io::ErrorKind::TimedOut.into())
    } else {
        Ok(())
    }
}

fn startup_receive(
    pipe: &mut Pipe,
    child: &Child,
    stop: &AtomicBool,
    deadline: Instant,
) -> io::Result<Message> {
    loop {
        alive(child)?;
        startup_budget(stop, deadline)?;
        match pipe.receive(POLL) {
            Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
            result => return result,
        }
    }
}

fn shutdown(pipe: &mut Pipe, child: &Child, id: u64) -> io::Result<()> {
    let deadline = Instant::now() + STOP_TIMEOUT;
    pipe.send(&Message::call(Some(id), rpc::SHUTDOWN, json!({})), WRITE)?;
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match pipe.receive(remaining)? {
            response @ Message::Success(_) => {
                if response.result(id).is_ok() {
                    break;
                }
            }
            Message::Failure(reply) if reply.id == id => {
                return Err(io::Error::other(reply.error.message));
            }
            _ => {}
        }
    }
    if child.wait(deadline.saturating_duration_since(Instant::now())) {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "plugin acknowledged shutdown but did not exit",
        ))
    }
}

#[test]
fn login_retries_until_ready_once_within_window() {
    let claimed = AtomicBool::new(false);
    assert!(!LoginTicket::claim(&claimed, false).pending(Duration::ZERO));
    let mut first = LoginTicket::claim(&claimed, true);
    assert!(first.pending(Duration::ZERO));
    assert!(first.pending(Duration::from_secs(6)));
    assert!(!first.pending(Duration::from_secs(90)));
    first.acknowledge();
    assert!(!first.pending(Duration::from_secs(7)));
    assert!(!LoginTicket::claim(&claimed, true).pending(Duration::from_secs(8)));
}

#[test]
fn overlay_answers_are_scoped_and_consumed_once() {
    let overlay = rpc::PanelOverlay {
        token: 17,
        kind: rpc::OverlayKind::Confirm,
        message: "确认操作".into(),
    };
    let worker = Worker {
        stop: Arc::new(AtomicBool::new(false)),
        thread: thread::spawn(|| false),
        status: Arc::new(Mutex::new(Status {
            state: "running",
            detail: String::new(),
            overlay: Some((overlay.clone(), Instant::now())),
        })),
        config: Arc::new(Mutex::new(None)),
        notifications: Arc::new(Mutex::new(VecDeque::new())),
    };
    let answer = |token| Some(rpc::OverlayResult { token, confirmed: true });
    assert_eq!(worker.overlay(answer(16)), Some(overlay));
    assert!(worker.notifications.lock().unwrap().is_empty());
    assert!(worker.overlay(answer(17)).is_none());
    assert!(worker.overlay(answer(17)).is_none());
    let queue = worker.notifications.lock().unwrap();
    assert_eq!(queue.len(), 1);
    assert_eq!(queue[0].0, rpc::PANEL_OVERLAY_RESULT);
    assert_eq!(queue[0].1, json!({"token":17, "confirmed":true}));
}
