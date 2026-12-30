pub(crate) mod ai_policy;
mod assistant;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use lumi_sdk::{
    PluginConfig, invalid,
    pipe::{Pipe, management_name, verify_management_peer},
    rpc::{self, MediaState, Message, ThemeChanged},
    valid_id,
};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    dev_config::{Candidate, data_root, load_candidates, read_json, write_config},
    session::Worker,
    slots::{SlotHub, SlotOrder, slot_group},
    store,
};

const IO: Duration = Duration::from_millis(500);
/// 插件目录或开发映射变更后的防抖等待时间，避免文件写入未完成时重复重载。
const AUTO_RELOAD_DEBOUNCE: Duration = Duration::from_millis(300);
/// 非后台常驻型插件在关闭窗口或切离面板后的闲置缓冲时间，超时后优雅退出释放图形内存。
const IDLE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);

/// 持久化的插件启停偏好，区分“已安装”与“用户手动停用”。
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
struct PluginStateFile {
    disabled: BTreeSet<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostPluginEvent {
    WallpaperThemeHint {
        light: Option<bool>,
    },
    WallpaperApplied {
        id: Option<String>,
        title: String,
        light: Option<bool>,
    },
}

/// 插件在 `manifest.json` 中声明的全局快捷键信息（供宿主注册与设置中心统一展示）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginHotkeyDecl {
    pub plugin_id: String,
    pub plugin_name: String,
    pub hotkey_id: String,
    pub label: String,
    pub description: String,
    pub default: String,
}

/// 扫描插件根目录的 `manifest.json`，提取全部声明的全局快捷键。
pub fn discover_declared_hotkeys(root: &Path) -> Vec<PluginHotkeyDecl> {
    // 与实际启动使用同一套安装校验和开发映射覆盖规则，排除暂存与备份目录。
    let Ok(candidates) = load_candidates(root) else {
        return Vec::new();
    };
    collect_hotkeys(candidates.values().map(|candidate| &candidate.manifest))
}

fn collect_hotkeys<'a>(
    manifests: impl Iterator<Item = &'a lumi_sdk::Manifest>,
) -> Vec<PluginHotkeyDecl> {
    let mut out = Vec::new();
    for manifest in manifests {
        for hk in &manifest.hotkeys {
            out.push(PluginHotkeyDecl {
                plugin_id: manifest.id.clone(),
                plugin_name: manifest.name.clone(),
                hotkey_id: hk.id.clone(),
                label: hk.label.clone(),
                description: hk.description.clone(),
                default: hk.default.clone(),
            });
        }
    }
    out
}

pub struct DevHost {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    slots: Arc<SlotHub>,
    broadcasts: Arc<Mutex<VecDeque<(String, Value)>>>,
    hotkey_queue: Arc<Mutex<VecDeque<(String, String)>>>,
    declared_hotkeys: Arc<Mutex<Vec<PluginHotkeyDecl>>>,
    host_events: Arc<Mutex<VecDeque<HostPluginEvent>>>,
}

impl DevHost {
    pub fn start() -> io::Result<Self> {
        Self::start_with_slots(|| true)
    }

    pub fn start_with_slots(
        changed: impl Fn() -> bool + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::start_at_with_slots(data_root()?, &management_name()?, changed, None)
    }

    pub fn start_at(root: PathBuf, endpoint: &str) -> io::Result<Self> {
        Self::start_at_with_slots(root, endpoint, || true, None)
    }

    /// 启动管理线程前准备样式，确保登录自启插件首帧也能读取。
    pub fn start_with_theme(
        changed: impl Fn() -> bool + Send + Sync + 'static,
        config: &lumi_core::config::AppConfig,
    ) -> io::Result<Self> {
        Self::start_at_with_slots(data_root()?, &management_name()?, changed, Some(config))
    }

    pub fn sync_surfaces(&self, config: &lumi_core::config::AppConfig) {
        self.slots.surfaces.update(config, lumi_core::theme::is_apps_light_theme());
    }

    fn start_at_with_slots(
        root: PathBuf,
        endpoint: &str,
        changed: impl Fn() -> bool + Send + Sync + 'static,
        initial: Option<&lumi_core::config::AppConfig>,
    ) -> io::Result<Self> {
        let slots = Arc::new(SlotHub::new(changed));
        if let Some(config) = initial {
            slots.surfaces.update(config, lumi_core::theme::is_apps_light_theme());
        }
        let manager_slots = Arc::clone(&slots);
        let broadcasts = Arc::new(Mutex::new(VecDeque::new()));
        let manager_broadcasts = Arc::clone(&broadcasts);
        let hotkey_queue = Arc::new(Mutex::new(VecDeque::new()));
        let manager_hotkeys = Arc::clone(&hotkey_queue);
        let declared_hotkeys = Arc::new(Mutex::new(Vec::new()));
        let manager_declared_hotkeys = Arc::clone(&declared_hotkeys);
        let host_events = Arc::new(Mutex::new(VecDeque::new()));
        let manager_events = Arc::clone(&host_events);
        let pipe = Pipe::listen(endpoint)?;
        let stop = Arc::new(AtomicBool::new(false));
        let cancelled = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("extension-management".into())
            .spawn(move || {
                Manager::new(
                    root,
                    manager_slots,
                    manager_broadcasts,
                    manager_hotkeys,
                    manager_declared_hotkeys,
                    manager_events,
                )
                .run(pipe, &cancelled)
            })?;
        Ok(Self {
            stop,
            thread: Some(thread),
            slots,
            broadcasts,
            hotkey_queue,
            declared_hotkeys,
            host_events,
        })
    }

    pub fn slots_with_icons(&self) -> (Vec<lumi_sdk::slots::PublishedSlot>, crate::SlotIcons) {
        self.slots.snapshot_with_icons()
    }

    pub fn slots(&self) -> Vec<lumi_sdk::slots::PublishedSlot> {
        self.slots.snapshot()
    }

    pub fn slot_action(&self, key: &lumi_sdk::slots::SlotKey) -> bool {
        self.slots.action(key, None)
    }

    pub fn slot_extra_action(&self, key: &lumi_sdk::slots::SlotKey, action: &str) -> bool {
        self.slots.action(key, Some(action))
    }

    /// 在初始配置和热重载时发布一次，避免随渲染帧重复计算。
    pub fn sync_persona(&self, config: &lumi_core::config::AppConfig) {
        self.slots.persona.update(config);
    }

    pub fn set_sidecar_anchor(&self, anchor: Option<lumi_sdk::rpc::SidecarAnchor>) {
        *self.slots.sidecar_anchor.lock().unwrap() = anchor;
    }

    pub fn broadcast_theme(&self, light: bool) {
        if let Ok(params) = serde_json::to_value(ThemeChanged { light }) {
            let mut queue = self.broadcasts.lock().unwrap();
            if queue.len() >= 32 {
                queue.pop_front();
            }
            queue.push_back((rpc::THEME_CHANGED.into(), params));
        }
    }

    pub fn broadcast_media_playing(&self, playing: bool) {
        if let Ok(params) = serde_json::to_value(MediaState { playing }) {
            let mut queue = self.broadcasts.lock().unwrap();
            if queue.len() >= 32 {
                queue.pop_front();
            }
            queue.push_back((rpc::MEDIA_STATE.into(), params));
        }
    }

    /// 返回当前已发现插件声明的全部全局快捷键。
    pub fn declared_hotkeys(&self) -> Vec<PluginHotkeyDecl> {
        self.declared_hotkeys.lock().unwrap().clone()
    }

    /// 向指定运行中插件派发全局快捷键触发通知。
    pub fn send_hotkey(&self, plugin_id: &str, hotkey_id: &str) {
        let mut queue = self.hotkey_queue.lock().unwrap();
        if queue.len() >= 32 {
            queue.pop_front();
        }
        queue.push_back((plugin_id.to_string(), hotkey_id.to_string()));
    }

    pub fn take_host_events(&self) -> Vec<HostPluginEvent> {
        self.host_events.lock().unwrap().drain(..).collect()
    }

    /// 返回托管插件是否存在待消费的插槽或宿主事件更新。
    pub fn has_pending_updates(&self) -> bool {
        self.slots.is_dirty() || !self.host_events.lock().unwrap().is_empty()
    }
}

impl Drop for DevHost {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct Manager {
    root: PathBuf,
    entries: BTreeMap<String, Entry>,
    unconfirmed: BTreeSet<String>,
    state: PluginStateFile,
    diagnostic: String,
    slots: Arc<SlotHub>,
    order: SlotOrder,
    broadcasts: Arc<Mutex<VecDeque<(String, Value)>>>,
    hotkey_queue: Arc<Mutex<VecDeque<(String, String)>>>,
    declared_hotkeys: Arc<Mutex<Vec<PluginHotkeyDecl>>>,
    host_events: Arc<Mutex<VecDeque<HostPluginEvent>>>,
    pending_scan: Arc<Mutex<Option<Instant>>>,
    _watcher: Option<RecommendedWatcher>,
}

struct Entry {
    assistant_preview: Option<(String, Instant, Option<u64>)>,
    candidate: Candidate,
    worker: Option<Worker>,
    error: Option<String>,
    idle_deadline: Option<Instant>,
    last_standalone_closed_seq: u64,
    panel_embedded: bool,
    native_mounted: bool,
}

impl Entry {
    fn new(candidate: Candidate) -> Self {
        Self {
            candidate,
            assistant_preview: None,
            worker: None,
            error: None,
            idle_deadline: None,
            last_standalone_closed_seq: 0,
            panel_embedded: false,
            native_mounted: false,
        }
    }

    fn start(
        &mut self,
        root: &Path,
        slots: &Arc<SlotHub>,
        host_events: &Arc<Mutex<VecDeque<HostPluginEvent>>>,
    ) {
        if let Some(worker) = &self.worker {
            if worker.status().state == "stopped" {
                let _ = self.stop();
            } else {
                self.idle_deadline = None;
                return;
            }
        }
        match Worker::start(
            root,
            self.candidate.clone(),
            Arc::clone(slots),
            Arc::clone(host_events),
        ) {
            Ok(worker) => {
                self.worker = Some(worker);
                self.error = None;
                self.idle_deadline = None;
                self.last_standalone_closed_seq = 0;
            }
            Err(error) => self.error = Some(error.to_string()),
        }
    }

    fn stop(&mut self) -> io::Result<String> {
        self.assistant_preview = None;
        self.idle_deadline = None;
        self.panel_embedded = false;
        self.native_mounted = false;
        self.worker
            .take()
            .map_or_else(|| Ok(String::new()), Worker::join)
    }

    fn schedule_idle_shutdown(&mut self) {
        if !self.candidate.manifest.autostart
            && self.worker.is_some()
            && !self.panel_embedded
            && !self.native_mounted
        {
            self.idle_deadline = Some(Instant::now() + IDLE_SHUTDOWN_TIMEOUT);
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteConfig {
    id: String,
    config: PluginConfig,
}

impl Manager {
    fn new(
        root: PathBuf,
        slots: Arc<SlotHub>,
        broadcasts: Arc<Mutex<VecDeque<(String, Value)>>>,
        hotkey_queue: Arc<Mutex<VecDeque<(String, String)>>>,
        declared_hotkeys: Arc<Mutex<Vec<PluginHotkeyDecl>>>,
        host_events: Arc<Mutex<VecDeque<HostPluginEvent>>>,
    ) -> Self {
        let order = read_json::<SlotOrder>(&root.join("slot-order.json"), 32 * 1024)
            .unwrap_or_default();
        let state = read_json::<PluginStateFile>(&root.join("plugin-state.json"), 32 * 1024)
            .unwrap_or_default();
        slots.set_order(order.clone());
        let pending_scan = Arc::new(Mutex::new(None));
        let watcher = watch_plugin_root(&root, Arc::clone(&pending_scan));
        let mut manager = Self {
            root,
            entries: BTreeMap::new(),
            unconfirmed: BTreeSet::new(),
            state,
            diagnostic: String::new(),
            slots,
            order,
            broadcasts,
            hotkey_queue,
            declared_hotkeys,
            host_events,
            pending_scan,
            _watcher: watcher,
        };
        let _ = manager.reload(None);
        manager
    }

    fn save_state(&self) {
        let _ = write_config(&self.root.join("plugin-state.json"), &self.state, true);
    }

    /// 决定某插件在宿主启动/扫描时是否自动拉起：
    /// - 用户手动停用的插件不自启；
    /// - 序曲（startup）仅在 `--lumi-login` 开机登录场景按需拉起；
    /// - 其余插件仅当 `manifest.autostart == true` 时自动启动。
    fn should_autostart(&self, id: &str, candidate: &Candidate) -> bool {
        if self.state.disabled.contains(id) {
            return false;
        }
        if id == "startup" && std::env::args_os().any(|a| a == "--lumi-login") {
            return true;
        }
        candidate.manifest.autostart
    }

    /// 按需拉起指定插件并取消其闲置回收倒计时。
    fn ensure_started(&mut self, id: &str) -> bool {
        if self.unconfirmed.contains(id) {
            return false;
        }
        if self.state.disabled.remove(id) {
            self.save_state();
        }
        let Some(entry) = self.entries.get_mut(id) else {
            return false;
        };
        entry.start(&self.root, &self.slots, &self.host_events);
        let started = entry.worker.is_some();
        self.sync_declared_hotkeys();
        started
    }

    /// 监控按需启动型插件的独立窗口关闭事件与 15 秒闲置超时，到期后优雅退出释放内存。
    fn flush_idle_shutdowns(&mut self) {
        let now = Instant::now();
        let mut to_stop = Vec::new();
        for (id, entry) in &mut self.entries {
            let Some(worker) = &entry.worker else {
                continue;
            };
            let status = worker.status();
            if status.state == "stopped" {
                // 插件已主动正常退出（例如序曲完成开机队列后自退），及时回收句柄。
                to_stop.push(id.clone());
                continue;
            }
            if entry.candidate.manifest.autostart {
                continue;
            }
            let closed_seq = worker.standalone_closed_seq();
            if closed_seq > entry.last_standalone_closed_seq {
                entry.last_standalone_closed_seq = closed_seq;
                entry.schedule_idle_shutdown();
            }
            if entry.idle_deadline.is_some_and(|deadline| now >= deadline)
                && !entry.panel_embedded
                && !entry.native_mounted
            {
                to_stop.push(id.clone());
            }
        }
        for id in to_stop {
            let _ = self.stop(&id);
        }
    }

    fn flush_auto_reload(&mut self) {
        let due = {
            let mut pending = self.pending_scan.lock().unwrap();
            if pending.is_some_and(|at| at.elapsed() >= AUTO_RELOAD_DEBOUNCE) {
                *pending = None;
                true
            } else {
                false
            }
        };
        if due {
            let _ = self.reload(None);
        }
    }

    fn flush_broadcasts(&self) {
        let pending: Vec<_> = self.broadcasts.lock().unwrap().drain(..).collect();
        for (method, params) in pending {
            for entry in self.entries.values() {
                if method == rpc::THEME_CHANGED && entry.candidate.manifest.capabilities.iter()
                    .any(|cap| cap == lumi_sdk::surface::CAPABILITY) {
                    continue;
                }
                if let Some(worker) = &entry.worker {
                    worker.notify(&method, params.clone());
                }
            }
        }
    }

    fn flush_hotkeys(&self) {
        let pending: Vec<_> = self.hotkey_queue.lock().unwrap().drain(..).collect();
        for (plugin_id, hotkey_id) in pending {
            if let Some(entry) = self.entries.get(&plugin_id)
                && let Some(worker) = &entry.worker
                && let Ok(params) = serde_json::to_value(rpc::HotkeyTriggered { id: hotkey_id })
            {
                worker.notify(rpc::HOTKEY_TRIGGERED, params);
            }
        }
    }

    fn sync_declared_hotkeys(&self) {
        // 设置中心列出全部候选项，只有已启动的插件需要占用系统热键。
        let next = collect_hotkeys(self.entries.values()
            .filter(|entry| entry.worker.is_some())
            .map(|entry| &entry.candidate.manifest));
        let mut current = self.declared_hotkeys.lock().unwrap();
        if *current != next {
            *current = next;
            drop(current);
            self.slots.wake();
        }
    }

    fn run(mut self, mut pipe: Pipe, cancelled: &AtomicBool) {
        while !cancelled.load(Relaxed) {
            self.flush_auto_reload();
            self.flush_idle_shutdowns();
            self.flush_broadcasts();
            self.flush_hotkeys();
            match pipe.accept(Duration::from_millis(100)) {
                Ok(pid) => {
                    if verify_management_peer(pid).is_ok()
                        && let Ok(Message::Call(call)) = pipe.receive(IO)
                        && let Some(id) = call.id
                    {
                        let response = match self.request(&call.method, call.params) {
                            Ok(result) => Message::success(id, result),
                            Err(error) => Message::failure(id, -32020, error.to_string()),
                        };
                        // Let the client consume the buffered reply before disconnecting.
                        if pipe.send(&response, IO).is_ok() {
                            let _ = pipe.receive(IO);
                        }
                    }
                    pipe.disconnect();
                }
                Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
                Err(_) => {
                    pipe.disconnect();
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
        for entry in self.entries.values() {
            if let Some(worker) = &entry.worker {
                worker.signal_stop();
            }
        }
        for entry in self.entries.values_mut() {
            let _ = entry.stop();
        }
    }

    fn request(&mut self, method: &str, params: Value) -> io::Result<Value> {
        match method {
            "extensions.ai_policy" => self.ai_policy(&params),
            "extensions.assistant_windows" => self.assistant_windows(&params),
            "extensions.assistant_open" => self.assistant_open(&params),
            "extensions.list" => Ok(self.list()),
            "extensions.scan" => {
                let reloaded = self.reload(None)?;
                let mut list = self.list();
                list["reloaded"] = json!(reloaded);
                Ok(list)
            }
            "extensions.reload" => {
                let id = request_id(&params)?.to_owned();
                if self.state.disabled.remove(&id) {
                    self.save_state();
                }
                self.reload(Some(&id))?;
                Ok(self.list())
            }
            "extensions.stop" => {
                let id = request_id(&params)?.to_owned();
                if !self.entries.contains_key(&id) {
                    return Err(invalid("unknown plugin"));
                }
                self.check_startup_release(&id)?;
                self.stop(&id)?;
                if self.state.disabled.insert(id) {
                    self.save_state();
                }
                Ok(self.list())
            }
            "extensions.open_panel" => {
                let id = request_id(&params)?.to_owned();
                let slot_id = params["slot"].as_str().unwrap_or("panel").to_owned();
                let mut ok = self
                    .slots
                    .preview_snapshot()
                    .into_iter()
                    .find(|item| item.key.plugin_id == id && item.spec.id == slot_id)
                    .is_some_and(|item| self.slots.action(&item.key, None));
                if ok {
                    if let Some(entry) = self.entries.get_mut(&id) {
                        entry.idle_deadline = None;
                    }
                } else {
                    let declared = self.entries.get(&id).is_some_and(|entry| {
                        entry.candidate.manifest.slots.iter().any(|slot| {
                            slot.id == slot_id && slot.action.as_deref() == Some("open_panel")
                        })
                    });
                    if declared && self.ensure_started(&id)
                        && let Some(worker) = self.entries.get(&id).and_then(|e| e.worker.as_ref()) {
                            let state = worker.status().state;
                            if matches!(state, "starting" | "running") {
                                worker.notify(
                                    lumi_sdk::slots::ACTION_INVOKE,
                                    json!(lumi_sdk::slots::SlotAction {
                                        address: lumi_sdk::slots::SlotAddress {
                                            slot_id,
                                            item_id: "main".into(),
                                        },
                                        action: "open_panel".into(),
                                    }),
                                );
                                ok = true;
                            }
                        }
                }
                Ok(json!({"ok": ok}))
            }
            "extensions.widgets_snapshot" => {
                let declarations: Vec<_> = self
                    .entries
                    .iter()
                    .flat_map(|(id, entry)| {
                        let name = entry.candidate.manifest.name.clone();
                        entry
                            .candidate
                            .manifest
                            .desktop_widgets
                            .iter()
                            .map(move |spec| {
                                json!({
                                    "plugin_id": id,
                                    "plugin_name": name,
                                    "spec": spec,
                                })
                            })
                    })
                    .collect();
                let updates: Vec<_> = self
                    .entries
                    .iter()
                    .flat_map(|(id, entry)| {
                        entry
                            .worker
                            .as_ref()
                            .map(|w| w.widgets())
                            .unwrap_or_default()
                            .into_iter()
                            .map(move |update| {
                                json!({
                                    "plugin_id": id,
                                    "update": update,
                                })
                            })
                    })
                    .collect();
                Ok(json!({"declarations": declarations, "updates": updates}))
            }
            "extensions.widget_action" => {
                let id = request_id(&params)?;
                let event: lumi_sdk::rpc::WidgetActionEvent =
                    serde_json::from_value(params["event"].clone())?;
                if !event.valid() {
                    return Err(invalid("invalid desktop widget action"));
                }
                let ok = self
                    .entries
                    .get(id)
                    .filter(|entry| {
                        entry
                            .candidate
                            .manifest
                            .capabilities
                            .iter()
                            .any(|cap| cap == lumi_sdk::rpc::DESKTOP_WIDGET_CAPABILITY)
                    })
                    .and_then(|entry| entry.worker.as_ref())
                    .is_some_and(|worker| {
                        if worker.status().state == "running" {
                            worker.notify(lumi_sdk::rpc::WIDGET_ACTION, json!(event));
                            true
                        } else {
                            false
                        }
                    });
                Ok(json!({"ok": ok}))
            }
            "extensions.open_standalone" => {
                let id = request_id(&params)?.to_owned();
                let eligible = self.entries.get(&id).is_some_and(|entry| {
                    entry
                        .candidate
                        .manifest
                        .capabilities
                        .iter()
                        .any(|cap| cap == lumi_sdk::rpc::STANDALONE_WINDOW_CAPABILITY)
                });
                let (ok, closed_seq) = if eligible && self.ensure_started(&id) {
                    self.entries
                        .get(&id)
                        .and_then(|entry| entry.worker.as_ref())
                        .map_or((false, 0), |worker| {
                            if matches!(worker.status().state, "starting" | "running") {
                                let seq = worker.standalone_closed_seq();
                                worker.notify(lumi_sdk::rpc::PANEL_OPEN_STANDALONE, json!({}));
                                (true, seq)
                            } else {
                                (false, 0)
                            }
                        })
                } else {
                    (false, 0)
                };
                Ok(json!({"ok": ok, "closed_seq": closed_seq}))
            }
            "extensions.standalone_status" => {
                let id = request_id(&params)?;
                let (running, closed_seq) = self
                    .entries
                    .get(id)
                    .and_then(|entry| entry.worker.as_ref())
                    .map_or((false, 0), |worker| {
                        (
                            matches!(worker.status().state, "starting" | "running"),
                            worker.standalone_closed_seq(),
                        )
                    });
                Ok(json!({"running": running, "closed_seq": closed_seq}))
            }
            "extensions.overlay" => {
                let entry = self.entries.get(request_id(&params)?)
                    .ok_or_else(|| invalid("unknown plugin"))?;
                let answer = serde_json::from_value(params["answer"].clone())?;
                Ok(json!(entry.worker.as_ref().and_then(|worker| worker.overlay(answer))))
            }
            "extensions.embed_panel" => {
                let id = request_id(&params)?.to_owned();
                let embed: lumi_sdk::rpc::PanelEmbed = serde_json::from_value(params["embed"].clone())?;
                let ok = if embed.visible {
                    if self.ensure_started(&id) {
                        if let Some(entry) = self.entries.get_mut(&id) {
                            entry.panel_embedded = true;
                            entry.idle_deadline = None;
                            entry.worker.as_ref().is_some_and(|worker| {
                                if matches!(worker.status().state, "starting" | "running") {
                                    worker.notify(lumi_sdk::rpc::PANEL_EMBED, json!(embed));
                                    true
                                } else {
                                    false
                                }
                            })
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else if let Some(entry) = self.entries.get_mut(&id) {
                    entry.panel_embedded = false;
                    let sent = entry.worker.as_ref().is_some_and(|worker| {
                        if matches!(worker.status().state, "starting" | "running") {
                            worker.notify(lumi_sdk::rpc::PANEL_EMBED, json!(embed));
                            true
                        } else {
                            false
                        }
                    });
                    entry.schedule_idle_shutdown();
                    sent
                } else {
                    false
                };
                Ok(json!({"ok": ok}))
            }
            "extensions.panel_mount" => {
                let id = request_id(&params)?.to_owned();
                let mount: lumi_sdk::rpc::PanelMount =
                    serde_json::from_value(params["mount"].clone())?;
                let eligible = self.entries.get(&id).is_some_and(|entry| {
                    entry
                        .candidate
                        .manifest
                        .capabilities
                        .iter()
                        .any(|cap| cap == lumi_sdk::rpc::NATIVE_PANEL_CAPABILITY)
                });
                let ok = if !eligible {
                    false
                } else if mount.active {
                    if self.ensure_started(&id) {
                        if let Some(entry) = self.entries.get_mut(&id) {
                            entry.native_mounted = true;
                            entry.idle_deadline = None;
                            entry.worker.as_ref().is_some_and(|worker| {
                                if matches!(worker.status().state, "starting" | "running") {
                                    worker.notify(lumi_sdk::rpc::PANEL_MOUNT, json!(mount));
                                    true
                                } else {
                                    false
                                }
                            })
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else if let Some(entry) = self.entries.get_mut(&id) {
                    entry.native_mounted = false;
                    let sent = entry.worker.as_ref().is_some_and(|worker| {
                        if matches!(worker.status().state, "starting" | "running") {
                            worker.notify(lumi_sdk::rpc::PANEL_MOUNT, json!(mount));
                            true
                        } else {
                            false
                        }
                    });
                    entry.schedule_idle_shutdown();
                    sent
                } else {
                    false
                };
                Ok(json!({"ok": ok}))
            }
            "extensions.panel_view" => {
                let id = request_id(&params)?;
                let since = params["since_revision"].as_u64().unwrap_or(0);
                let reply = self
                    .entries
                    .get(id)
                    .and_then(|entry| entry.worker.as_ref())
                    .map_or_else(
                        || json!({"running": false, "unchanged": false, "view": Value::Null}),
                        |worker| worker.panel_view(since),
                    );
                Ok(reply)
            }
            "extensions.panel_event" => {
                let id = request_id(&params)?;
                let event: lumi_sdk::rpc::PanelEvent =
                    serde_json::from_value(params["event"].clone())?;
                if !event.valid() {
                    return Err(invalid("invalid native panel event"));
                }
                let ok = self
                    .entries
                    .get(id)
                    .filter(|entry| {
                        entry
                            .candidate
                            .manifest
                            .capabilities
                            .iter()
                            .any(|cap| cap == lumi_sdk::rpc::NATIVE_PANEL_CAPABILITY)
                    })
                    .and_then(|entry| entry.worker.as_ref())
                    .is_some_and(|worker| {
                        if worker.status().state == "running" {
                            worker.notify(lumi_sdk::rpc::PANEL_EVENT, json!(event));
                            true
                        } else {
                            false
                        }
                    });
                Ok(json!({"ok": ok}))
            }
            "config.options" | "config.action" => {
                let entry = self.entries.get(request_id(&params)?).ok_or_else(|| invalid("unknown plugin"))?;
                let worker = entry.worker.as_ref().filter(|w| w.status().state == "running")
                    .ok_or_else(|| invalid("请先启动插件"))?;
                if method == "config.options" {
                    if params["refresh"] == true {
                        worker.notify("settings.query", json!({}));
                    }
                    return Ok(json!(worker.status().options));
                }
                // 仅转发当前清单声明的字段与动作，不透传任意方法、路径或参数。
                let field = entry.candidate.manifest.settings_schema.iter()
                    .find(|f| params["key"] == f.key).ok_or_else(|| invalid("unknown field"))?;
                let action = field.actions.iter().find(|a| params["action"] == a.id)
                    .ok_or_else(|| invalid("unknown field action"))?;
                worker.notify("settings.action", json!({"key":field.key,"action":action.id}));
                Ok(json!({"ok":true}))
            }
            "config.read" => {
                let entry = self
                    .entries
                    .get(request_id(&params)?)
                    .ok_or_else(|| invalid("unknown plugin"))?;
                let config = entry.candidate.config()?;
                Ok(json!({"schema": entry.candidate.manifest.settings_schema, "config": config}))
            }
            "config.write" => {
                let args: WriteConfig = serde_json::from_value(params)?;
                let entry = self
                    .entries
                    .get(&args.id)
                    .ok_or_else(|| invalid("unknown plugin"))?;
                if args.id == "startup" && args.config.values.get("enabled").and_then(Value::as_bool) == Some(false) {
                    self.check_startup_release(&args.id)?;
                }
                // 原有选项暂不可用时仍允许保存其他字段，拒绝新选中未就绪值。
                let current = entry.candidate.config()?;
                for field in entry.candidate.manifest.settings_schema.iter().filter(|f| f.dynamic_options) {
                    if let Some(next) = args.config.values.get(&field.key)
                        && Some(next) != current.values.get(&field.key).or(field.default.as_ref())
                        && !entry.worker.as_ref().is_some_and(|w| w.status().options.get(&field.key)
                            .is_some_and(|rows| rows.iter().any(|r| !r.disabled && next == &r.value))) {
                        return Err(invalid("选项暂不可用，请刷新后重试"));
                    }
                }
                let config = entry.candidate.save(args.config)?;
                let queued = entry.worker.as_ref().is_some_and(|worker| {
                    if worker.status().state == "running" {
                        worker.apply(config.clone());
                        true
                    } else {
                        false
                    }
                });
                Ok(json!({"config": config, "queued": queued}))
            }
            "store.list" => self.store_list(&params),
            "store.install" => self.store_install(&params),
            "store.install_local" => {
                let path = params["path"].as_str().ok_or_else(|| invalid("missing package path"))?;
                let (id, staging) = store::stage_local_package(&self.root, std::path::Path::new(path))?;
                self.install_staged_plugin(&id, &staging)
            }
            "store.uninstall" => self.store_uninstall(&params),
            "slots.inspect" => {
                use lumi_sdk::slots::{SlotDeclaration, SlotPreviewSnapshot};
                let now = std::time::Instant::now();
                Ok(json!(SlotPreviewSnapshot {
                    declarations: self.entries.iter().flat_map(|(id, entry)| {
                        let manifest = &entry.candidate.manifest;
                        manifest.slots.iter().map(move |spec| SlotDeclaration {
                            plugin_id: id.clone(),
                            plugin_name: manifest.name.clone(),
                            spec: spec.clone(),
                        })
                    }).collect(),
                    items: self.slots.preview_snapshot().into_iter().map(|item| {
                        let ttl = item.expires.map(|until| until.saturating_duration_since(now).as_millis() as u64);
                        (item, ttl)
                    }).collect(),
                }))
            }
            "slots.reorder" => self.reorder_slots(&params),
            _ => Err(invalid("unknown extension management method")),
        }
    }

    fn list(&self) -> Value {
        let entries: Vec<_> = self
            .entries
            .iter()
            .map(|(id, entry)| {
                let (state, detail) = if self.unconfirmed.contains(id) {
                    ("failed", "process exit could not be confirmed".into())
                } else if let Some(worker) = &entry.worker {
                    let status = worker.status();
                    (status.state, status.detail)
                } else if let Some(error) = &entry.error {
                    ("failed", error.clone())
                } else {
                    ("stopped", String::new())
                };
                let source = if entry.candidate.is_dev {
                    "dev"
                } else {
                    "installed"
                };
                json!({
                    "id": id,
                    "name": entry.candidate.manifest.name,
                    "version": entry.candidate.manifest.version,
                    "kind": entry.candidate.manifest.kind,
                    "autostart": entry.candidate.manifest.autostart,
                    "runtime": entry.candidate.manifest.runtime,
                    "icon": entry.candidate.manifest.icon,
                    "package_dir": entry.candidate.package_dir,
                    "summary": entry.candidate.manifest.summary,
                    "description": entry.candidate.manifest.description,
                    "highlights": entry.candidate.manifest.highlights,
                    "latest_change": entry.candidate.manifest.latest_change,
                    "slots": entry.candidate.manifest.slots,
                    "desktop_widgets": entry.candidate.manifest.desktop_widgets,
                    "standalone_window": entry
                        .candidate
                        .manifest
                        .capabilities
                        .iter()
                        .any(|cap| cap == lumi_sdk::rpc::STANDALONE_WINDOW_CAPABILITY),
                    "settings_sidebar": settings_sidebar(&entry.candidate.manifest),
                    "state": state,
                    "detail": detail,
                    "source": source,
                })
            })
            .collect();
        json!({"entries": entries, "diagnostic": self.diagnostic, "slot_order": self.order})
    }

    fn reorder_slots(&mut self, params: &Value) -> io::Result<Value> {
        let group = params["group"].as_str()
            .filter(|group| matches!(*group, "capsule" | "grid" | "notify"))
            .ok_or_else(|| invalid("unknown slot group"))?;
        let id = request_id(params)?;
        let target = params["target"].as_str()
            .filter(|id| valid_id(id))
            .ok_or_else(|| invalid("invalid target plugin ID"))?;
        let mut current: Vec<_> = self.entries.iter()
            .filter_map(|(id, entry)| {
                entry.candidate.manifest.slots.iter()
                    .filter(|slot| slot.template != "salary" && slot_group(slot.mode) == group)
                    .map(|slot| slot.priority)
                    .max()
                    .map(|priority| (id.clone(), priority))
            }).collect();
        let stored = self.order.get(group);
        current.sort_by(|(left_id, left_priority), (right_id, right_priority)| {
            let rank = |id: &String| stored.and_then(|ids| ids.iter().position(|item| item == id)).unwrap_or(usize::MAX);
            rank(left_id).cmp(&rank(right_id))
                .then_with(|| right_priority.cmp(left_priority))
                .then_with(|| left_id.cmp(right_id))
        });
        let mut ids: Vec<_> = current.into_iter().map(|(id, _)| id).collect();
        let from = ids.iter().position(|item| item == id).ok_or_else(|| invalid("plugin has no slot in this group"))?;
        let to = ids.iter().position(|item| item == target).ok_or_else(|| invalid("target has no slot in this group"))?;
        ids.swap(from, to);
        let mut order = self.order.clone();
        order.insert(group.to_owned(), ids);
        write_config(&self.root.join("slot-order.json"), &order, true)?;
        self.slots.set_order(order.clone());
        self.order = order;
        Ok(self.list())
    }

    fn reload(&mut self, only: Option<&str>) -> io::Result<usize> {
        let mut candidates = match load_candidates(&self.root) {
            Ok(candidates) => candidates,
            Err(error) => {
                self.diagnostic = error.to_string();
                return Err(error);
            }
        };
        self.diagnostic.clear();
        // Validate the entire mapping before touching running processes.
        if let Some(id) = only {
            if !candidates.contains_key(id) && !self.entries.contains_key(id) {
                return Err(invalid("unknown plugin"));
            }
            self.replace(id, candidates.remove(id), true)?;
            return Ok(1);
        }
        let mut reloaded = 0usize;
        let removed = self
            .entries
            .keys()
            .filter(|id| !candidates.contains_key(*id))
            .cloned()
            .collect::<Vec<_>>();
        // 仅对配置预检通过的已变更运行中插件并发下发停止信号，避免坏配置打断旧进程。
        let mut changed_running = Vec::new();
        for (id, candidate) in &candidates {
            let Some(entry) = self.entries.get(id) else {
                continue;
            };
            if entry.candidate == *candidate || self.unconfirmed.contains(id) {
                continue;
            }
            if entry.worker.is_some() && candidate.effective_config().is_ok() {
                changed_running.push(id.clone());
            }
        }
        for id in removed.iter().chain(&changed_running) {
            if let Some(worker) = &self.entries[id].worker {
                worker.signal_stop();
            }
        }
        for id in removed {
            self.replace(&id, None, false)?;
            reloaded += 1;
        }
        // 登录首轮先派发序曲，仍走相同的配置校验和进程管理流程。
        let startup = if self.entries.is_empty() && std::env::args_os().any(|a| a == "--lumi-login")
        {
            candidates.remove_entry("startup")
        } else {
            None
        };
        for (id, candidate) in startup.into_iter().chain(candidates) {
            if let Some(entry) = self.entries.get_mut(&id) {
                if entry.candidate == candidate {
                    continue;
                }
                if entry.worker.is_some() {
                    match self.replace(&id, Some(candidate), true) {
                        Ok(()) => reloaded += 1,
                        Err(error) => {
                            if self.diagnostic.is_empty() {
                                self.diagnostic = format!("{id}: {error}");
                            }
                        }
                    }
                } else {
                    // 未运行的插件（用户手动停止或按需待命）仅同步新版元数据与路径，不擅自拉起进程。
                    entry.assistant_preview = None;
                    entry.candidate = candidate;
                    entry.error = None;
                    reloaded += 1;
                }
            } else {
                let autostart = self.should_autostart(&id, &candidate);
                let mut entry = Entry::new(candidate);
                if autostart && !self.unconfirmed.contains(&id) {
                    entry.start(&self.root, &self.slots, &self.host_events);
                }
                self.entries.insert(id, entry);
                reloaded += 1;
            }
        }
        self.sync_declared_hotkeys();
        Ok(reloaded)
    }

    fn replace(&mut self, id: &str, candidate: Option<Candidate>, force_start: bool) -> io::Result<()> {
        if self.unconfirmed.contains(id) {
            return Err(invalid("previous plugin exit could not be confirmed"));
        }
        // A bad candidate config must not interrupt a running development instance.
        if let Some(candidate) = &candidate
            && self
                .entries
                .get(id)
                .and_then(|entry| entry.worker.as_ref())
                .is_some_and(|worker| worker.status().state == "running")
        {
            candidate.effective_config()?;
        }
        self.stop(id)?;
        self.entries.remove(id);
        if let Some(candidate) = candidate {
            let start = force_start || self.should_autostart(id, &candidate);
            let mut entry = Entry::new(candidate);
            if start {
                entry.start(&self.root, &self.slots, &self.host_events);
            }
            self.entries.insert(id.to_owned(), entry);
        }
        self.sync_declared_hotkeys();
        Ok(())
    }

    fn store_list(&self, params: &Value) -> io::Result<Value> {
        let override_url = params.get("url").and_then(Value::as_str);
        let sources = store::registry_sources(&self.root, override_url);
        let index = store::fetch_registry(&sources)?;
        let installed: serde_json::Map<String, Value> = self
            .entries
            .iter()
            .map(|(id, entry)| {
                (
                    id.clone(),
                    json!({
                        "version": entry.candidate.manifest.version,
                        "source": if entry.candidate.is_dev { "dev" } else { "installed" },
                    }),
                )
            })
            .collect();
        Ok(json!({
            "plugins": index.plugins,
            "installed": installed,
        }))
    }

    fn store_install(&mut self, params: &Value) -> io::Result<Value> {
        let id = request_id(params)?.to_owned();
        struct ProgressGuard(std::path::PathBuf);
        impl Drop for ProgressGuard {
            fn drop(&mut self) {
                store::clear_install_progress(&self.0);
            }
        }
        let _guard = ProgressGuard(self.root.clone());
        store::write_install_progress(
            &self.root,
            &store::InstallProgress {
                id: id.clone(),
                stage: "preparing".into(),
                percent: 0.05,
                downloaded: 0,
                total: 0,
            },
        );

        let override_url = params.get("url").and_then(Value::as_str);
        let sources = store::registry_sources(&self.root, override_url);
        let index = store::fetch_registry(&sources)?;
        let plugin = index
            .plugins
            .into_iter()
            .find(|item| item.id == id)
            .ok_or_else(|| invalid(format!("plugin '{id}' not found in registry")))?;

        let root_for_progress = self.root.clone();
        let id_for_progress = id.clone();
        let zip_path = store::download_and_verify_with_progress(&self.root, &plugin, |downloaded, total| {
            let ratio = if total > 0 {
                (downloaded as f32 / total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            store::write_install_progress(
                &root_for_progress,
                &store::InstallProgress {
                    id: id_for_progress.clone(),
                    stage: "downloading".into(),
                    percent: 0.08 + ratio * 0.77,
                    downloaded,
                    total,
                },
            );
        })?;

        store::write_install_progress(
            &self.root,
            &store::InstallProgress {
                id: id.clone(),
                stage: "installing".into(),
                percent: 0.90,
                downloaded: 0,
                total: 0,
            },
        );
        let stage_res = store::stage_package(&self.root, &id, &zip_path);
        let _ = std::fs::remove_file(&zip_path);
        let staging = stage_res?;

        store::write_install_progress(
            &self.root,
            &store::InstallProgress {
                id: id.clone(),
                stage: "reloading".into(),
                percent: 0.96,
                downloaded: 0,
                total: 0,
            },
        );
        self.install_staged_plugin(&id, &staging)
    }

    fn install_staged_plugin(&mut self, id: &str, staging: &std::path::Path) -> io::Result<Value> {
        if let Err(err) = self.stop(id) {
            let _ = std::fs::remove_dir_all(staging);
            return Err(err);
        }

        let root = self.root.clone();
        let swap_res = store::atomic_swap(&root, id, staging, || {
            let mut candidates = load_candidates(&self.root)?;
            self.replace(id, candidates.remove(id), false)
        });
        if let Err(err) = swap_res {
            let _ = std::fs::remove_dir_all(staging);
            if let Ok(mut candidates) = load_candidates(&self.root) {
                let _ = self.replace(id, candidates.remove(id), false);
            }
            return Err(err);
        }
        let mut list = self.list();
        list["installed_id"] = json!(id);
        Ok(list)
    }

    // 不允许在 Windows 启动项仍由插件接管时丢弃恢复信息。
    fn check_startup_release(&self, id: &str) -> io::Result<()> {
        if id != "startup" {
            return Ok(());
        }
        let fallback = self.root.join("plugins/startup");
        let dir = self.entries.get(id).map(|e| e.candidate.data_dir()).unwrap_or(&fallback);
        let queue = dir.join("startup_queue.json");
        let managed = if queue.try_exists()? {
            let data: Value = serde_json::from_slice(&std::fs::read(queue)?)?;
            data["items"].as_array().ok_or_else(|| invalid("启动队列损坏"))?
                .iter().any(|item| item["managed"] != false)
        } else {
            false
        };
        if managed || dir.join("pending.json").try_exists()? {
            return Err(invalid("请先在序曲中全部还原，再停用或卸载"));
        }
        Ok(())
    }

    fn store_uninstall(&mut self, params: &Value) -> io::Result<Value> {
        let id = request_id(params)?.to_owned();
        if crate::bundled::contains(&id) {
            return Err(invalid("内置功能可在设置中心关闭"));
        }
        self.check_startup_release(&id)?;
        ai_policy::forget(&self.root,&id)?;
        self.stop(&id)?;
        // 再次核对停止前最后一笔接管是否已经落盘。
        if let Err(error) = self.check_startup_release(&id) {
            let _ = self.reload(Some(&id));
            return Err(error);
        }
        self.slots.remove_plugin(&id);
        if self.state.disabled.remove(&id) {
            self.save_state();
        }
        store::uninstall_plugin_dir(&self.root, &id)?;
        let _ = self.replace(&id, None, false);
        Ok(self.list())
    }

    fn stop(&mut self, id: &str) -> io::Result<()> {
        let Some(entry) = self.entries.get_mut(id) else {
            return Ok(());
        };
        let result = entry.stop();
        self.sync_declared_hotkeys();
        match result {
            Ok(detail) => {
                if !detail.is_empty() {
                    self.diagnostic = format!("{id}: {detail}");
                }
                Ok(())
            }
            Err(error) => {
                self.unconfirmed.insert(id.to_owned());
                Err(error)
            }
        }
    }
}

// 仅暴露声明式配置和可选的已有网格动作。插件不能指定宿主路由、窗口或可执行路径。
fn settings_sidebar(manifest: &lumi_sdk::Manifest) -> Option<Value> {
    if !manifest.capabilities.iter().any(|cap| cap == "settings-sidebar") {
        return None;
    }
    let panel = manifest.slots.iter().find(|slot| {
        slot.mode == lumi_sdk::SlotMode::Grid && slot.action.as_deref() == Some("open_panel")
    });
    let native_panel = manifest
        .capabilities
        .iter()
        .any(|cap| cap == lumi_sdk::rpc::NATIVE_PANEL_CAPABILITY);
    let standalone_window = manifest
        .capabilities
        .iter()
        .any(|cap| cap == lumi_sdk::rpc::STANDALONE_WINDOW_CAPABILITY);
    if manifest.settings_schema.is_empty() && panel.is_none() && !native_panel {
        return None;
    }
    Some(json!({
        "panel_slot": panel.map(|slot| &slot.id),
        "native_panel": native_panel,
        "standalone_window": standalone_window,
        "icon": manifest.sidebar_icon,
    }))
}

fn request_id(params: &Value) -> io::Result<&str> {
    params
        .get("id")
        .and_then(Value::as_str)
        .filter(|id| valid_id(id))
        .ok_or_else(|| invalid("invalid plugin ID"))
}

/// 监听插件根目录下的 `plugins/` 与 `dev_plugins.json`，在外部更新新版插件时自动触发增量重载。
fn watch_plugin_root(
    root: &Path,
    pending_scan: Arc<Mutex<Option<Instant>>>,
) -> Option<RecommendedWatcher> {
    if !root.exists() {
        return None;
    }
    let watched_root = root.to_path_buf();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if let Ok(event) = event
            && should_trigger_rescan(&watched_root, &event)
        {
            *pending_scan.lock().unwrap() = Some(Instant::now());
        }
    })
    .ok()?;
    watcher.watch(root, RecursiveMode::Recursive).ok()?;
    Some(watcher)
}

fn should_trigger_rescan(root: &Path, event: &notify::Event) -> bool {
    if matches!(event.kind, EventKind::Access(_)) {
        return false;
    }
    if event.need_rescan() {
        return true;
    }
    let dev_mapping = root.join("dev_plugins.json");
    let plugins_dir = root.join("plugins");
    event.paths.iter().any(|path| {
        if path == &dev_mapping || path == &plugins_dir {
            return true;
        }
        let Ok(rel) = path.strip_prefix(&plugins_dir) else {
            return false;
        };
        let mut components = rel.components();
        let Some(first) = components.next().and_then(|c| c.as_os_str().to_str()) else {
            return false;
        };
        // 忽略安装暂存目录 (.new / .bak / 隐藏目录)，避免原子替换中间态误触发。
        if first.starts_with('.') || first.ends_with(".new") || first.ends_with(".bak") {
            return false;
        }
        let Some(second) = components.next().and_then(|c| c.as_os_str().to_str()) else {
            return valid_id(first);
        };
        if components.next().is_some() {
            return false;
        }
        second.eq_ignore_ascii_case("manifest.json")
            || Path::new(second)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use notify::{Event, event::ModifyKind};

    #[test]
    fn discovers_installed_plugin_hotkeys_and_applies_overrides() {
        let root = std::env::temp_dir().join(format!("lumi-keys-{}", crate::dev_config::random_suffix().unwrap()));
        for data in [
            include_str!("../../../plugins/plugin-moyu-buddy/manifest.json"),
            include_str!("../../../plugins/plugin-snap-translate/manifest.json"),
        ] {
            let manifest: lumi_sdk::Manifest = serde_json::from_str(data).unwrap();
            manifest.validate().unwrap();
            let dir = root.join("plugins").join(&manifest.id);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("manifest.json"), data).unwrap();
            std::fs::write(dir.join(manifest.entry), []).unwrap();
        }
        let decls = discover_declared_hotkeys(&root);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(decls.len(), 5);
        let mut general = lumi_core::config::General::default();
        for (plugin, action, default) in [
            ("moyu-buddy", "boss", "Ctrl+Shift+B"),
            ("moyu-buddy", "restore", "Ctrl+Shift+R"),
            ("moyu-buddy", "pause", "Ctrl+Shift+P"),
            ("snap-translate", "snap", "Alt+S"),
            ("snap-translate", "quick_translate", "Alt+T"),
        ] {
            let decl = decls.iter().find(|d| d.plugin_id == plugin && d.hotkey_id == action).unwrap();
            assert_eq!(decl.default, default);
            let key = lumi_core::config::General::plugin_hotkey_key(plugin, action);
            for binding in ["Ctrl+F8", ""] {
                general.plugin_hotkeys.insert(key.clone(), binding.into());
                assert_eq!(general.resolve_plugin_hotkey(plugin, action, default), binding);
            }
            general.plugin_hotkeys.remove(&key);
            assert_eq!(general.resolve_plugin_hotkey(plugin, action, default), default);
        }
    }

    #[test]
    fn sidebar_is_opt_in_and_uses_only_the_management_grid_slot() {
        let mut m: lumi_sdk::Manifest = serde_json::from_str(include_str!(
            "../../../plugins/plugin-startup/manifest.json"
        )).unwrap();
        m.validate().unwrap();
        assert_eq!(settings_sidebar(&m).unwrap()["panel_slot"], "manager_entry");
        assert_eq!(settings_sidebar(&m).unwrap()["native_panel"], false);
        assert_eq!(settings_sidebar(&m).unwrap()["standalone_window"], true);
        m.capabilities.clear();
        assert!(settings_sidebar(&m).is_none());
        m.capabilities.push("settings-sidebar".into());
        m.slots.retain(|slot| slot.id != "manager_entry");
        assert!(settings_sidebar(&m).unwrap()["panel_slot"].is_null());
        m.settings_schema.clear();
        assert!(settings_sidebar(&m).is_none());
        m.capabilities.push(lumi_sdk::rpc::NATIVE_PANEL_CAPABILITY.into());
        m.capabilities.push(lumi_sdk::rpc::STANDALONE_WINDOW_CAPABILITY.into());
        assert_eq!(settings_sidebar(&m).unwrap()["native_panel"], true);
        assert_eq!(settings_sidebar(&m).unwrap()["standalone_window"], true);
    }

    fn modify_event(paths: Vec<PathBuf>) -> Event {
        Event {
            kind: EventKind::Modify(ModifyKind::Any),
            paths,
            attrs: Default::default(),
        }
    }

    #[test]
    fn watcher_filter_accepts_plugin_updates_and_ignores_staging_and_config() {
        let root = PathBuf::from(r"C:\Users\test\AppData\Roaming\Lumi");
        assert!(should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("dev_plugins.json")])
        ));
        assert!(should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather").join("manifest.json")])
        ));
        assert!(should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather").join("plugin-weather.exe")])
        ));
        assert!(should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather")])
        ));

        assert!(!should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather").join("config.json")])
        ));
        assert!(!should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather.new").join("manifest.json")])
        ));
        assert!(!should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("plugins").join("weather.bak").join("manifest.json")])
        ));
        assert!(!should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("slot-order.json")])
        ));
        assert!(!should_trigger_rescan(
            &root,
            &modify_event(vec![root.join("temp").join("weather.zip")])
        ));
    }
}
