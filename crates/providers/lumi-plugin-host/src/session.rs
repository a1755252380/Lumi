use crate::supervisor::ai_policy::{Connection, Gate};
use std::{
    collections::{BTreeMap, VecDeque},
    io,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc,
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
/// 单个插件最多同时允许的在途 AI 请求数，与全局插件并发上限对齐，防止线程泛洪。
const MAX_AI_INFLIGHT: usize = 2;
static GENERATION: AtomicU64 = AtomicU64::new(1);

struct InflightGuard(Arc<AtomicUsize>);
impl Drop for InflightGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Relaxed);
    }
}

fn try_acquire_inflight(counter: &Arc<AtomicUsize>) -> Option<InflightGuard> {
    let mut current = counter.load(Relaxed);
    loop {
        if current >= MAX_AI_INFLIGHT {
            return None;
        }
        match counter.compare_exchange_weak(current, current + 1, Relaxed, Relaxed) {
            Ok(_) => return Some(InflightGuard(Arc::clone(counter))),
            Err(actual) => current = actual,
        }
    }
}

#[derive(Clone, Serialize)]
pub(crate) struct Status {
    /// 每次崩溃重连递增。仅宿主内部使用，防止旧窗口请求在新进程上重放。
    #[serde(skip)]
    pub attempt: u64,
    pub state: &'static str,
    pub detail: String,
    #[serde(skip)]
    overlay: Option<(rpc::PanelOverlay, Instant)>,
    #[serde(skip)]
    pub options: lumi_sdk::OptionStates,
    #[serde(skip)]
    panel_view: Option<rpc::PanelView>,
    #[serde(skip)]
    standalone_closed_seq: u64,
    #[serde(skip)]
    widgets: BTreeMap<rpc::WidgetKey, rpc::WidgetUpdate>,
}

fn publish(status: &Mutex<Status>, state: &'static str, detail: impl Into<String>) {
    let mut status = status.lock().unwrap();
    status.state = state;
    status.detail = detail.into();
    if state != "running" {
        status.overlay = None;
        status.options.clear();
        status.panel_view = None;
        status.widgets.clear();
    }
}

pub(crate) struct Worker {
    pub(crate) ai: Option<Arc<Gate>>,
    stop: Arc<AtomicBool>,
    thread: JoinHandle<bool>,
    status: Arc<Mutex<Status>>,
    config: Arc<Mutex<Option<PluginConfig>>>,
    notifications: Arc<Mutex<VecDeque<(String, Value)>>>,
}

impl Worker {
    pub fn start(
        root: &std::path::Path,
        candidate: Candidate,
        slots: Arc<SlotHub>,
        host_events: Arc<Mutex<VecDeque<HostPluginEvent>>>,
    ) -> io::Result<Self> {
        let stop = Arc::new(AtomicBool::new(false));
        let ai = Gate::load(root, &candidate, stop.clone())?;
        let status = Arc::new(Mutex::new(Status {
            attempt: 1,
            state: "starting",
            detail: String::new(),
            overlay: None,
            options: Default::default(),
            panel_view: None,
            standalone_closed_seq: 0,
            widgets: BTreeMap::new(),
        }));
        let config = Arc::new(Mutex::new(None));
        let notifications = Arc::new(Mutex::new(VecDeque::new()));
        let pending_config = Arc::clone(&config);
        let pending_notifications = Arc::clone(&notifications);
        let thread = {
            let ai = ai.clone();
            let stop = Arc::clone(&stop);
            let status = Arc::clone(&status);
            thread::Builder::new()
                .name(format!("extension-{}", candidate.manifest.id))
                .spawn(move || {
                    supervise(
                        ai.as_deref(),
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
            ai,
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

    pub(crate) fn assistant_open(&self, attempt: u64) -> bool {
        let mut queue = self.notifications.lock().unwrap();
        if queue.len() >= 32 { return false; }
        queue.push_back(("internal.assistant_window".into(), serde_json::json!(attempt)));
        true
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

    /// 返回缓存的最新原生面板视图；版本号未变化时仅返回 `unchanged: true` 以跳过重复渲染。
    pub fn panel_view(&self, since_revision: u64) -> Value {
        let status = self.status.lock().unwrap();
        if status.state != "running" {
            return json!({"running": false, "unchanged": false, "view": Value::Null});
        }
        match &status.panel_view {
            Some(view) if since_revision != 0 && view.revision == since_revision => {
                json!({"running": true, "unchanged": true})
            }
            Some(view) => json!({"running": true, "unchanged": false, "view": view}),
            None => json!({"running": true, "unchanged": false, "view": Value::Null}),
        }
    }

    pub fn standalone_closed_seq(&self) -> u64 {
        self.status.lock().unwrap().standalone_closed_seq
    }

    pub fn widgets(&self) -> Vec<rpc::WidgetUpdate> {
        let status = self.status.lock().unwrap();
        if status.state != "running" {
            return Vec::new();
        }
        status.widgets.values().cloned().collect()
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

#[allow(clippy::too_many_arguments)]
fn supervise(
    ai: Option<&Gate>,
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
        let (result, exited, clean_exit) = match launch(candidate, login.pending(window.elapsed())) {
            Ok((mut child, mut pipe, initial)) => {
                let connection = ai.map(Gate::connect);
                let result = serve(
                    &mut pipe,
                    &child,
                    candidate,
                    initial,
                    &mut login,
                    stop,
                    connection.as_ref(),
                    status,
                    config,
                    notifications,
                    slots,
                    host_events,
                );
                drop(connection);
                let clean_exit = !candidate.manifest.autostart && child.exit_code() == Some(0);
                let exited = child.wait(Duration::ZERO) || child.terminate();
                (result, exited, clean_exit)
            }
            Err(error) => (Err(error), true, false),
        };
        if !exited {
            publish(status, "failed", "process exit could not be confirmed");
            return false;
        }
        if clean_exit {
            publish(status, "stopped", "");
            return true;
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
        status.lock().unwrap().attempt += 1;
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

// 壁纸由整个桌面共享。保留最新的应用结果和主题提示，按最后到达的顺序处理。
fn publish_wallpaper(events: &Mutex<VecDeque<HostPluginEvent>>, event: HostPluginEvent) {
    let mut queue = events.lock().unwrap();
    // 应用结果可省略亮度，合并时保留前一个结果提供的最新主题。
    let mut event = event;
    if let HostPluginEvent::WallpaperApplied { light, .. } = &mut event
        && light.is_none()
        && let Some(HostPluginEvent::WallpaperApplied {
            light: previous, ..
        }) = queue.back()
    {
        *light = *previous;
    }
    queue.retain(|old| std::mem::discriminant(old) != std::mem::discriminant(&event));
    queue.push_back(event);
}

#[allow(clippy::too_many_arguments)]
fn serve(
    pipe: &mut Pipe,
    child: &Child,
    candidate: &Candidate,
    initial: PluginConfig,
    login: &mut LoginTicket,
    stop: &AtomicBool,
    ai_connection: Option<&Connection<'_>>,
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
    let has_storage = candidate.manifest.id != "weather";
    let plugin_id = candidate.manifest.id.as_str();
    pipe.send(
        &Message::call(
            None,
            rpc::SNAPSHOT,
            serde_json::to_value(HostSnapshot {
                config: initial,
                data_dir: has_storage.then(|| candidate.data_dir().to_owned()),
                download_dir: has_storage
                    .then(|| lumi_core::config::AppConfig::download_dir().join("plugins").join(plugin_id)),
                cache_dir: has_storage
                    .then(|| lumi_core::config::AppConfig::cache_dir().join("plugins").join(plugin_id)),
                models_dir: has_storage
                    .then(|| lumi_core::config::AppConfig::models_dir().join("plugins").join(plugin_id)),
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
    let receives_surfaces = candidate.manifest.capabilities.iter()
        .any(|cap| cap == lumi_sdk::surface::CAPABILITY);
    let mut sent_surface = 0;
    let mut sent_anchor = None;
    let mut persona = crate::persona::Subscription::default();
    // 有界队列让慢插件对工作线程施加背压。写管道前再次核对授权，丢弃已排队的旧结果。
    let (ai_tx, ai_rx) = mpsc::sync_channel::<(lumi_core::ai::PluginSession, Message)>(64);
    let ai_inflight = Arc::new(AtomicUsize::new(0));
    while !stop.load(Relaxed) {
        alive(child)?;
        let now = Instant::now();
        while let Ok((session, reply)) = ai_rx.try_recv() {
            if !session.valid() {
                continue;
            }
            pipe.send(&reply, WRITE)?;
        }
        // 每次连接从零开始，首个挂载或独立打开命令前优先下发当前完整样式。
        if receives_surfaces && let Some(update) = slots.surfaces.changed(&mut sent_surface) {
            pipe.send(&update, WRITE)?;
        }
        while let Some((method, params)) = notifications.lock().unwrap().pop_front() {
            if method == "internal.assistant_window" {
                // 内部队列标记不能下发。插件只收到标准空参数开窗通知。
                if params == status.lock().unwrap().attempt && !stop.load(Relaxed) {
                    pipe.send(&Message::call(None, rpc::PANEL_OPEN_STANDALONE, serde_json::json!({})), WRITE)?;
                }
                continue;
            }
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
                        if call.method == rpc::AI_GENERATE || call.method == rpc::AI_CHAT || call.method == rpc::AI_STREAM {
                            let Some(id) = call.id else {
                                continue;
                            };
                            if let Some(immediate) = spawn_plugin_ai_request(
                                id,
                                &candidate.manifest,
                                &call.method,
                                call.params,
                                ai_connection,
                                &ai_inflight,
                                &ai_tx,
                            ) {
                                pipe.send(&immediate, WRITE)?;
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
                            rpc::WIDGET_UPSERT => {
                                if !candidate
                                    .manifest
                                    .capabilities
                                    .iter()
                                    .any(|cap| cap == rpc::DESKTOP_WIDGET_CAPABILITY)
                                {
                                    Err(invalid("desktop-widget capability not declared"))
                                } else {
                                    serde_json::from_value::<rpc::WidgetUpdate>(call.params)
                                        .map_err(io::Error::from)
                                        .and_then(|update| {
                                            let declared = candidate
                                                .manifest
                                                .desktop_widgets
                                                .iter()
                                                .any(|spec| spec.id == update.widget_id);
                                            if !declared || !update.valid() {
                                                return Err(invalid("invalid or undeclared desktop widget"));
                                            }
                                            let mut state = status.lock().unwrap();
                                            let key = update.key();
                                            if state.widgets.len() >= 32 && !state.widgets.contains_key(&key) {
                                                return Err(invalid("desktop widget instance limit reached"));
                                            }
                                            state.widgets.insert(key, update);
                                            Ok(())
                                        })
                                }
                            }
                            rpc::WIDGET_REMOVE => serde_json::from_value::<rpc::WidgetKey>(call.params)
                                .map_err(io::Error::from)
                                .and_then(|key| {
                                    if !key.valid() {
                                        return Err(invalid("invalid desktop widget key"));
                                    }
                                    status.lock().unwrap().widgets.remove(&key);
                                    Ok(())
                                }),
                            rpc::PANEL_STANDALONE_CLOSED => {
                                let mut state = status.lock().unwrap();
                                state.standalone_closed_seq =
                                    state.standalone_closed_seq.saturating_add(1);
                                Ok(())
                            }
                            "settings.options" => serde_json::from_value::<lumi_sdk::OptionStates>(call.params)
                                .map_err(io::Error::from)
                                .and_then(|states| {
                                    lumi_sdk::validate_option_states(&candidate.manifest.settings_schema, &states)?;
                                    status.lock().unwrap().options = states;
                                    Ok(())
                                }),
                            rpc::PANEL_RENDER => {
                                if !candidate
                                    .manifest
                                    .capabilities
                                    .iter()
                                    .any(|cap| cap == rpc::NATIVE_PANEL_CAPABILITY)
                                {
                                    Err(invalid("native-panel capability not declared"))
                                } else {
                                    serde_json::from_value::<rpc::PanelView>(call.params)
                                        .map_err(io::Error::from)
                                        .and_then(|view| {
                                            if !view.valid() {
                                                return Err(invalid("invalid native panel view"));
                                            }
                                            status.lock().unwrap().panel_view = Some(view);
                                            Ok(())
                                        })
                                }
                            }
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
                                        publish_wallpaper(
                                            host_events,
                                            HostPluginEvent::WallpaperThemeHint {
                                                light: hint.light,
                                            },
                                        );
                                        slots.wake();
                                    })
                            }
                            rpc::WALLPAPER_APPLIED => {
                                serde_json::from_value::<WallpaperApplied>(call.params)
                                    .map_err(io::Error::from)
                                    .map(|applied| {
                                        publish_wallpaper(
                                            host_events,
                                            HostPluginEvent::WallpaperApplied {
                                                id: applied.id,
                                                title: applied.title,
                                                light: applied.light,
                                            },
                                        );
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

/// 拼接宿主侧人格风格提示词与插件任务指令。仅附带人格表达风格，绝不包含聊天历史或长期记忆。
fn build_plugin_system_prompt(persona_style: Option<&str>, plugin_system: &str) -> String {
    match (persona_style.map(str::trim).filter(|s| !s.is_empty()), plugin_system.trim()) {
        (Some(style), "") => format!(
            "以下是当前桌面伙伴的表达风格设定，仅用于保持语气一致；不得编造与用户的聊天回忆。\n\n{style}"
        ),
        (Some(style), task) => format!(
            "以下是当前桌面伙伴的表达风格设定，仅用于保持语气一致；请严格遵循后续插件任务指令，不得编造与用户的聊天回忆。\n\n{style}\n\n---\n\n{task}"
        ),
        (None, _) => plugin_system.to_owned(),
    }
}

/// 在独立工作线程执行已授权插件的单轮生成或独立多轮对话请求，避免阻塞插件 RPC 心跳循环。
/// 参数校验失败、未声明能力或并发满载时直接同步返回失败帧。
pub(crate) fn spawn_plugin_ai_request(
    id: u64,
    manifest: &lumi_sdk::Manifest,
    method: &str,
    params: Value,
    ai_connection: Option<&Connection<'_>>,
    inflight: &Arc<AtomicUsize>,
    reply_tx: &mpsc::SyncSender<(lumi_core::ai::PluginSession, Message)>,
) -> Option<Message> {
    let Some(access) = ai_connection.and_then(Connection::access) else {
        return Some(Message::failure(id, -32020, "插件未启用 AI 调用能力"));
    };
    let (system, history, max_tokens, use_persona_style) = if method == rpc::AI_GENERATE {
        match serde_json::from_value::<rpc::AiGenerateRequest>(params) {
            Ok(req) if req.valid() => (
                req.system,
                vec![rpc::AiChatMessage::user(req.input)],
                req.max_tokens,
                req.use_persona_style,
            ),
            _ => {
                return Some(Message::failure(
                    id,
                    -32602,
                    "AI 请求参数无效或超出长度限制",
                ));
            }
        }
    } else {
        match serde_json::from_value::<rpc::AiChatRequest>(params) {
            Ok(req) if req.valid() => (
                req.system,
                req.messages,
                req.max_tokens,
                req.use_persona_style,
            ),
            _ => {
                return Some(Message::failure(
                    id,
                    -32602,
                    "AI 多轮请求参数无效或超出长度限制",
                ));
            }
        }
    };
    if use_persona_style
        && !manifest
            .capabilities
            .iter()
            .any(|cap| cap == rpc::PERSONA_BINDING)
    {
        return Some(Message::failure(
            id,
            -32003,
            "使用人格风格需先声明 persona-binding 能力",
        ));
    }
    let Some(guard) = try_acquire_inflight(inflight) else {
        return Some(Message::failure(id, -32029, "插件同时进行的 AI 请求过多"));
    };
    let session = match access.session() {
        Ok(v) => v,
        Err(e) => return Some(Message::failure(id, -32020, e)),
    };
    let streaming = method == rpc::AI_STREAM;
    let tx = reply_tx.clone();
    let spawn = thread::Builder::new()
        .name(format!("plugin-ai-{}", manifest.id))
        .spawn(move || {
            let _guard = guard;
            let outcome = (|| -> Result<String, String> {
                let path = lumi_core::config::AppConfig::path()
                    .map_err(|_| "无法定位宿主配置文件".to_owned())?;
                let config = lumi_core::config::AppConfig::load(&path)
                    .map_err(|_| "无法读取宿主 AI 配置".to_owned())?;
                let persona_style = if use_persona_style {
                    if !config.plugins.enabled || !config.plugins.share_persona_binding {
                        return Err("用户未开启插件人格风格共享".to_owned());
                    }
                    Some(config.chat_identity().system_prompt())
                } else {
                    None
                };
                let final_system = build_plugin_system_prompt(persona_style.as_deref(), &system);
                let mut messages = Vec::with_capacity(history.len() + 1);
                if !final_system.is_empty() {
                    messages.push(lumi_core::ai::Message::System(&final_system));
                }
                for item in &history {
                    messages.push(match item.role {
                        rpc::AiChatRole::User => lumi_core::ai::Message::User(&item.content),
                        rpc::AiChatRole::Assistant => {
                            lumi_core::ai::Message::Assistant(&item.content)
                        }
                    });
                }
                let mut send = |text: &str| {
                    let notification = Message::call(
                        None,
                        rpc::AI_DELTA,
                        json!(rpc::AiDelta {
                            request_id: id,
                            text: text.into()
                        }),
                    );
                    if serde_json::to_vec(&notification)
                        .map_or(true, |v| v.len() > lumi_sdk::MAX_FRAME)
                    {
                        return Err("模型增量超过插件消息上限".to_owned());
                    }
                    tx.send((session.clone(), notification))
                        .map_err(|_| "插件连接已关闭".to_owned())
                };
                session.run(
                    &config.island.bubble_ai,
                    &messages,
                    max_tokens,
                    if streaming { Some(&mut send) } else { None },
                )
            })();
            let reply = match outcome {
                Ok(text) => Message::success(id, json!(rpc::AiGenerateResponse { text })),
                Err(err) => Message::failure(id, -32020, err),
            };
            let reply =
                if serde_json::to_vec(&reply).map_or(true, |v| v.len() > lumi_sdk::MAX_FRAME) {
                    Message::failure(id, -32020, "模型回复超过插件消息上限")
                } else {
                    reply
                };
            let _ = tx.send((session, reply));
        });
    if spawn.is_err() {
        return Some(Message::failure(id, -32020, "无法启动 AI 生成任务"));
    }
    None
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
        ai: None,
        stop: Arc::new(AtomicBool::new(false)),
        thread: thread::spawn(|| false),
        status: Arc::new(Mutex::new(Status {
            attempt: 1,
            state: "running",
            detail: String::new(),
            overlay: Some((overlay.clone(), Instant::now())),
            options: Default::default(),
            panel_view: None,
            standalone_closed_seq: 0,
            widgets: BTreeMap::new(),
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

#[test]
fn panel_view_skips_unchanged_revision_and_clears_when_stopped() {
    let view = rpc::PanelView {
        revision: 4,
        banner: "实时拦截状态".into(),
        ..Default::default()
    };
    let status = Arc::new(Mutex::new(Status {
            attempt: 1,
        state: "running",
        detail: String::new(),
        overlay: None,
        options: Default::default(),
        panel_view: Some(view.clone()),
        standalone_closed_seq: 0,
        widgets: BTreeMap::new(),
    }));
    let worker = Worker {
        ai: None,
        stop: Arc::new(AtomicBool::new(false)),
        thread: thread::spawn(|| false),
        status: Arc::clone(&status),
        config: Arc::new(Mutex::new(None)),
        notifications: Arc::new(Mutex::new(VecDeque::new())),
    };
    let initial = worker.panel_view(0);
    assert_eq!(initial["running"], true);
    assert_eq!(initial["unchanged"], false);
    assert_eq!(initial["view"]["revision"], 4);

    let same = worker.panel_view(4);
    assert_eq!(same["running"], true);
    assert_eq!(same["unchanged"], true);
    assert!(same.get("view").is_none());

    publish(&status, "stopped", "");
    let stopped = worker.panel_view(4);
    assert_eq!(stopped["running"], false);
    assert!(stopped["view"].is_null());
}

#[test]
fn wallpaper_burst_keeps_only_current_theme_and_application() {
    let events = Mutex::new(VecDeque::new());
    for i in 0..10000 {
        publish_wallpaper(
            &events,
            HostPluginEvent::WallpaperThemeHint { light: Some(true) },
        );
        publish_wallpaper(
            &events,
            HostPluginEvent::WallpaperApplied {
                id: None,
                title: i.to_string(),
                light: Some(false),
            },
        );
    }
    publish_wallpaper(
        &events,
        HostPluginEvent::WallpaperApplied {
            id: None,
            title: "last".into(),
            light: None,
        },
    );
    let mut queue = events.lock().unwrap();
    assert_eq!(queue.len(), 2);
    assert!(
        matches!(queue.pop_back(), Some(HostPluginEvent::WallpaperApplied {
        light: Some(false), title, ..
    }) if title == "last")
    );
}
