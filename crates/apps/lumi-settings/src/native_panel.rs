//! 宿主原生面板控制器：仅在当前查看声明了 `native-panel` 的插件管理面板时活跃，
//! 负责后台串行挂载、增量拉取视图快照、草稿防覆盖与事件转发。

use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::Rc,
    sync::{Mutex, mpsc},
    thread,
    time::Duration,
};

use lumi_sdk::rpc::{
    PanelAction, PanelBadge, PanelEvent, PanelFormInput, PanelFormRow, PanelListItem, PanelMount,
    PanelSection, PanelTextLine, PanelTimelineBar, PanelToggle, PanelTone, PanelView,
};
use serde_json::json;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};

use crate::{
    Extensions, NativePanel, NativePanelAction, NativePanelBadge, NativePanelFormRow,
    NativePanelInput, NativePanelListItem, NativePanelSection, NativePanelTextLine,
    NativePanelTimelineBar, NativePanelToggle, Settings, SettingsCenter, extensions::request,
    pages::PLUGIN_SETTINGS_TAB,
};

static MOUNTED_NATIVE_PLUGIN: Mutex<Option<String>> = Mutex::new(None);

/// 设置中心关闭时通知当前活跃的原生面板卸载。
pub(super) fn unmount_active_panel() {
    let id = MOUNTED_NATIVE_PLUGIN
        .lock()
        .ok()
        .and_then(|mut slot| slot.take());
    if let Some(id) = id {
        let _ = request(
            "panel_mount",
            json!({"id": id, "mount": PanelMount { active: false }}),
        );
    }
}

fn active_native_plugin(ui: &SettingsCenter) -> Option<String> {
    let ext = ui.global::<Extensions>();
    let plugin = ext.get_active_plugin();
    (ui.global::<Settings>().get_page() == PLUGIN_SETTINGS_TAB as i32
        && ext.get_plugin_tab() == 0
        && plugin.native_panel
        && ui.window().is_visible()
        && !crate::native::is_minimized(ui.window()))
    .then(|| plugin.id.to_string())
}

enum Job {
    Mount { id: String, active: bool },
    Poll { id: String, since_revision: u64 },
    Event { id: String, event: PanelEvent },
}

#[allow(clippy::large_enum_variant)]
enum Reply {
    View {
        id: String,
        running: bool,
        unchanged: bool,
        view: Option<PanelView>,
    },
    EventSent {
        id: String,
    },
}

#[derive(Default)]
struct PanelState {
    active_id: Option<String>,
    last_revision: u64,
    last_toast_seq: u64,
    last_patch_seq: u64,
    inputs: BTreeMap<String, String>,
    poll_inflight: bool,
}

impl PanelState {
    fn reset_for(&mut self, next: Option<String>) {
        self.active_id = next;
        self.last_revision = 0;
        self.last_toast_seq = 0;
        self.last_patch_seq = 0;
        self.inputs.clear();
        self.poll_inflight = false;
    }

    /// 仅在插件主动下发新序号的 `input_patch` 时覆盖输入框，避免轮询刷掉用户正在输入的内容。
    fn apply_input_patch(&mut self, view: &PanelView) -> bool {
        let Some(patch) = &view.input_patch else {
            return false;
        };
        if patch.seq <= self.last_patch_seq {
            return false;
        }
        self.last_patch_seq = patch.seq;
        for (k, v) in &patch.values {
            self.inputs.insert(k.clone(), v.clone());
        }
        true
    }

    fn take_new_toast(&mut self, view: &PanelView) -> Option<String> {
        let toast = view.toast.as_ref()?;
        if toast.seq <= self.last_toast_seq {
            return None;
        }
        self.last_toast_seq = toast.seq;
        Some(toast.message.clone())
    }
}

pub(super) type StatusCallback = Rc<dyn Fn(&SettingsCenter, &str)>;

pub(super) fn bind(
    ui: &SettingsCenter,
    status: StatusCallback,
) -> Timer {
    let (tx, rx) = mpsc::channel::<Job>();
    let (reply_tx, reply_rx) = mpsc::channel::<Reply>();
    thread::spawn(move || {
        for job in rx {
            match job {
                Job::Mount { id, active } => {
                    let _ = request(
                        "panel_mount",
                        json!({"id": id, "mount": PanelMount { active }}),
                    );
                }
                Job::Poll { id, since_revision } => {
                    let reply = request(
                        "panel_view",
                        json!({"id": id, "since_revision": since_revision}),
                    );
                    let (running, unchanged, view) = match reply {
                        Ok(val) => {
                            let running = val["running"].as_bool().unwrap_or(false);
                            let unchanged = val["unchanged"].as_bool().unwrap_or(false);
                            let view = val
                                .get("view")
                                .filter(|v| !v.is_null())
                                .and_then(|v| serde_json::from_value::<PanelView>(v.clone()).ok())
                                .filter(PanelView::valid);
                            (running, unchanged, view)
                        }
                        Err(_) => (false, false, None),
                    };
                    if reply_tx
                        .send(Reply::View {
                            id,
                            running,
                            unchanged,
                            view,
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                Job::Event { id, event } => {
                    let _ = request("panel_event", json!({"id": id, "event": event}));
                    if reply_tx.send(Reply::EventSent { id }).is_err() {
                        break;
                    }
                }
            }
        }
    });

    let state = Rc::new(RefCell::new(PanelState::default()));

    // 表单输入框编辑回调：仅在空/非空状态翻转时递增 input_tick，不重建模型以保持焦点与光标。
    {
        let state = Rc::clone(&state);
        let weak = ui.as_weak();
        ui.global::<NativePanel>()
            .on_edit_input(move |key, value| {
                let key = key.to_string();
                let value = value.to_string();
                let changed_emptiness = {
                    let mut st = state.borrow_mut();
                    let was_empty = st
                        .inputs
                        .get(&key)
                        .is_none_or(|prev| prev.trim().is_empty());
                    let now_empty = value.trim().is_empty();
                    st.inputs.insert(key, value);
                    was_empty != now_empty
                };
                if changed_emptiness && let Some(ui) = weak.upgrade() {
                    let np = ui.global::<NativePanel>();
                    np.set_input_tick(np.get_input_tick().wrapping_add(1));
                }
            });
    }

    {
        let state = Rc::clone(&state);
        ui.global::<NativePanel>()
            .on_key_filled(move |key, _tick| {
                state
                    .borrow()
                    .inputs
                    .get(key.as_str())
                    .is_some_and(|v| !v.trim().is_empty())
            });
    }

    // 交互按钮触发回调
    {
        let state = Rc::clone(&state);
        let tx = tx.clone();
        ui.global::<NativePanel>()
            .on_trigger(move |action, target_id, submit_inputs| {
                let st = state.borrow();
                let Some(id) = st.active_id.clone() else {
                    return;
                };
                let inputs = if submit_inputs {
                    st.inputs.clone()
                } else {
                    BTreeMap::new()
                };
                let event = PanelEvent {
                    action: action.to_string(),
                    target_id: target_id.to_string(),
                    inputs,
                };
                if event.valid() {
                    let _ = tx.send(Job::Event { id, event });
                }
            });
    }

    let timer = Timer::default();
    let weak = ui.as_weak();
    timer.start(TimerMode::Repeated, Duration::from_millis(200), move || {
        let Some(ui) = weak.upgrade() else { return };
        let desired = active_native_plugin(&ui);
        let mut st = state.borrow_mut();

        // 1. 处理活跃面板切换 / 卸载
        if desired != st.active_id {
            if let Some(prev) = st.active_id.take() {
                let _ = tx.send(Job::Mount {
                    id: prev.clone(),
                    active: false,
                });
                if let Ok(mut slot) = MOUNTED_NATIVE_PLUGIN.lock()
                    && slot.as_deref() == Some(prev.as_str())
                {
                    *slot = None;
                }
            }
            st.reset_for(desired.clone());
            clear_ui(&ui);
            if let Some(next) = desired.clone() {
                if let Ok(mut slot) = MOUNTED_NATIVE_PLUGIN.lock() {
                    *slot = Some(next.clone());
                }
                let _ = tx.send(Job::Mount {
                    id: next.clone(),
                    active: true,
                });
                st.poll_inflight = tx
                    .send(Job::Poll {
                        id: next,
                        since_revision: 0,
                    })
                    .is_ok();
            }
        }

        // 2. 消费后台返回结果
        while let Ok(reply) = reply_rx.try_recv() {
            match reply {
                Reply::EventSent { id } => {
                    if st.active_id.as_deref() == Some(id.as_str()) && !st.poll_inflight {
                        st.poll_inflight = tx
                            .send(Job::Poll {
                                id,
                                since_revision: st.last_revision,
                            })
                            .is_ok();
                    }
                }
                Reply::View {
                    id,
                    running,
                    unchanged,
                    view,
                } => {
                    st.poll_inflight = false;
                    if st.active_id.as_deref() != Some(id.as_str()) {
                        continue;
                    }
                    if !running {
                        clear_ui(&ui);
                        continue;
                    }
                    if unchanged {
                        continue;
                    }
                    if let Some(view) = view {
                        st.last_revision = view.revision;
                        let patched = st.apply_input_patch(&view);
                        let toast = st.take_new_toast(&view);
                        apply_view(&ui, &view, &st.inputs);
                        if patched {
                            let np = ui.global::<NativePanel>();
                            np.set_input_tick(np.get_input_tick().wrapping_add(1));
                        }
                        if let Some(msg) = toast {
                            status(&ui, &msg);
                        }
                    }
                }
            }
        }

        // 3. 定时增量拉取
        if !st.poll_inflight
            && let Some(id) = st.active_id.clone()
        {
            st.poll_inflight = tx
                .send(Job::Poll {
                    id,
                    since_revision: st.last_revision,
                })
                .is_ok();
        }
    });
    timer
}

fn clear_ui(ui: &SettingsCenter) {
    let np = ui.global::<NativePanel>();
    np.set_ready(false);
    np.set_busy(false);
    np.set_busy_message(SharedString::default());
    np.set_banner(SharedString::default());
    np.set_toolbar_left(ModelRc::default());
    np.set_toolbar_right(ModelRc::default());
    np.set_sections(ModelRc::default());
}

fn tone_code(tone: PanelTone) -> i32 {
    match tone {
        PanelTone::Neutral => 0,
        PanelTone::Amber => 1,
        PanelTone::Mint => 2,
        PanelTone::Accent => 3,
        PanelTone::Danger => 4,
    }
}

fn map_action(act: &PanelAction) -> NativePanelAction {
    NativePanelAction {
        id: act.id.as_str().into(),
        label: act.label.as_str().into(),
        target_id: act.target_id.as_str().into(),
        primary: act.primary,
        danger: act.danger,
        enabled: act.enabled,
        submit_inputs: act.submit_inputs,
        require_key: act.require_non_empty.as_deref().unwrap_or_default().into(),
    }
}

fn map_input(inp: &PanelFormInput, inputs: &BTreeMap<String, String>) -> NativePanelInput {
    let value = inputs.get(&inp.key).map(String::as_str).unwrap_or_default();
    NativePanelInput {
        key: inp.key.as_str().into(),
        label: inp.label.as_str().into(),
        placeholder: inp.placeholder.as_str().into(),
        value: value.into(),
        stretch: inp.stretch,
    }
}

fn map_form_row(row: &PanelFormRow, inputs: &BTreeMap<String, String>) -> NativePanelFormRow {
    NativePanelFormRow {
        inputs: ModelRc::new(VecModel::from(
            row.inputs
                .iter()
                .map(|i| map_input(i, inputs))
                .collect::<Vec<_>>(),
        )),
        actions: ModelRc::new(VecModel::from(
            row.actions.iter().map(map_action).collect::<Vec<_>>(),
        )),
    }
}

fn map_badge(b: &PanelBadge) -> NativePanelBadge {
    NativePanelBadge {
        text: b.text.as_str().into(),
        tone: tone_code(b.tone),
    }
}

fn map_line(l: &PanelTextLine) -> NativePanelTextLine {
    NativePanelTextLine {
        text: l.text.as_str().into(),
        tone: tone_code(l.tone),
    }
}

fn map_toggle(t: &PanelToggle) -> NativePanelToggle {
    NativePanelToggle {
        id: t.id.as_str().into(),
        label: t.label.as_str().into(),
        target_id: t.target_id.as_str().into(),
        checked: t.checked,
        enabled: t.enabled,
    }
}

fn map_bar(b: &PanelTimelineBar) -> NativePanelTimelineBar {
    NativePanelTimelineBar {
        label: b.label.as_str().into(),
        start: b.start,
        span: b.span,
        duration: b.duration.as_str().into(),
        failed: b.failed,
    }
}

fn map_item(item: &PanelListItem) -> NativePanelListItem {
    let (has_count_action, count_action) = match &item.count_action {
        Some(act) => (true, map_action(act)),
        None => (false, NativePanelAction::default()),
    };
    let (has_toggle, toggle) = match &item.toggle {
        Some(t) => (true, map_toggle(t)),
        None => (false, NativePanelToggle::default()),
    };
    NativePanelListItem {
        id: item.id.as_str().into(),
        title: item.title.as_str().into(),
        highlight: tone_code(item.highlight),
        badges: ModelRc::new(VecModel::from(
            item.badges.iter().map(map_badge).collect::<Vec<_>>(),
        )),
        has_count_action,
        count_action,
        has_toggle,
        toggle,
        actions: ModelRc::new(VecModel::from(
            item.actions.iter().map(map_action).collect::<Vec<_>>(),
        )),
        lines: ModelRc::new(VecModel::from(
            item.lines.iter().map(map_line).collect::<Vec<_>>(),
        )),
    }
}

fn map_section(sec: &PanelSection, inputs: &BTreeMap<String, String>) -> NativePanelSection {
    match sec {
        PanelSection::Form { id, rows } => NativePanelSection {
            kind: 0,
            id: id.as_str().into(),
            title: SharedString::default(),
            body: SharedString::default(),
            compact: false,
            empty_text: SharedString::default(),
            form_rows: ModelRc::new(VecModel::from(
                rows.iter().map(|r| map_form_row(r, inputs)).collect::<Vec<_>>(),
            )),
            items: ModelRc::default(),
            has_footer_action: false,
            footer_action: NativePanelAction::default(),
            bars: ModelRc::default(),
        },
        PanelSection::List {
            id,
            compact,
            empty_text,
            items,
            footer_action,
        } => {
            let (has_footer_action, footer_action) = match footer_action {
                Some(act) => (true, map_action(act)),
                None => (false, NativePanelAction::default()),
            };
            NativePanelSection {
                kind: 1,
                id: id.as_str().into(),
                title: SharedString::default(),
                body: SharedString::default(),
                compact: *compact,
                empty_text: empty_text.as_str().into(),
                form_rows: ModelRc::default(),
                items: ModelRc::new(VecModel::from(
                    items.iter().map(map_item).collect::<Vec<_>>(),
                )),
                has_footer_action,
                footer_action,
                bars: ModelRc::default(),
            }
        }
        PanelSection::Timeline { id, title, bars } => NativePanelSection {
            kind: 2,
            id: id.as_str().into(),
            title: title.as_str().into(),
            body: SharedString::default(),
            compact: false,
            empty_text: SharedString::default(),
            form_rows: ModelRc::default(),
            items: ModelRc::default(),
            has_footer_action: false,
            footer_action: NativePanelAction::default(),
            bars: ModelRc::new(VecModel::from(
                bars.iter().map(map_bar).collect::<Vec<_>>(),
            )),
        },
        PanelSection::Detail { id, title, body } => NativePanelSection {
            kind: 3,
            id: id.as_str().into(),
            title: title.as_str().into(),
            body: body.as_str().into(),
            compact: false,
            empty_text: SharedString::default(),
            form_rows: ModelRc::default(),
            items: ModelRc::default(),
            has_footer_action: false,
            footer_action: NativePanelAction::default(),
            bars: ModelRc::default(),
        },
    }
}

fn apply_view(ui: &SettingsCenter, view: &PanelView, inputs: &BTreeMap<String, String>) {
    let np = ui.global::<NativePanel>();
    np.set_ready(true);
    np.set_busy(view.busy);
    np.set_busy_message(view.busy_message.as_str().into());
    np.set_banner(view.banner.as_str().into());
    np.set_toolbar_left(ModelRc::new(VecModel::from(
        view.toolbar_left.iter().map(map_action).collect::<Vec<_>>(),
    )));
    np.set_toolbar_right(ModelRc::new(VecModel::from(
        view.toolbar_right.iter().map(map_action).collect::<Vec<_>>(),
    )));
    np.set_sections(ModelRc::new(VecModel::from(
        view.sections
            .iter()
            .map(|s| map_section(s, inputs))
            .collect::<Vec<_>>(),
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumi_sdk::rpc::{PanelInputPatch, PanelToast};

    #[test]
    fn input_patch_and_toast_only_apply_on_increasing_seq() {
        let mut st = PanelState::default();
        st.inputs.insert("exe_path".into(), "C:\\typing.exe".into());

        // 普通快照（无 input_patch）不能覆盖用户输入
        let plain = PanelView {
            revision: 1,
            ..Default::default()
        };
        assert!(!st.apply_input_patch(&plain));
        assert_eq!(st.inputs["exe_path"], "C:\\typing.exe");

        // 新 seq 的 input_patch 生效，同 seq 重复下发不再次覆盖
        let patched = PanelView {
            revision: 2,
            input_patch: Some(PanelInputPatch {
                seq: 1,
                values: BTreeMap::from([("exe_path".into(), "C:\\picked.exe".into())]),
            }),
            toast: Some(PanelToast {
                seq: 1,
                message: "已选择程序".into(),
            }),
            ..Default::default()
        };
        assert!(st.apply_input_patch(&patched));
        assert_eq!(st.inputs["exe_path"], "C:\\picked.exe");
        assert_eq!(st.take_new_toast(&patched).as_deref(), Some("已选择程序"));

        st.inputs.insert("exe_path".into(), "C:\\edited.exe".into());
        assert!(!st.apply_input_patch(&patched));
        assert_eq!(st.inputs["exe_path"], "C:\\edited.exe");
        assert!(st.take_new_toast(&patched).is_none());
    }
}
