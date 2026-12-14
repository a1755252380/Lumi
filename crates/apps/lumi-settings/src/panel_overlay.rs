use crate::{
    Extensions, Settings, SettingsCenter, extensions::request, pages::PLUGIN_SETTINGS_TAB,
};
use lumi_sdk::rpc::{OverlayKind, OverlayResult, PanelOverlay};
use serde_json::json;
use slint::{ComponentHandle, Timer, TimerMode};
use std::{cell::RefCell, rc::Rc, sync::mpsc, thread, time::Duration};

fn active(ui: &SettingsCenter) -> Option<String> {
    let ext = ui.global::<Extensions>();
    let plugin = ext.get_active_plugin();
    (ui.global::<Settings>().get_page() == PLUGIN_SETTINGS_TAB as i32
        && ext.get_plugin_tab() == 0
        && plugin.running
        && !plugin.panel_slot.is_empty()
        && ui.window().is_visible()
        && !crate::native::is_minimized(ui.window()))
    .then(|| plugin.id.to_string())
}

// 只轮询可见面板。读请求最多一个在途，回答与读取串行，避免旧响应重新打开弹窗。
pub(super) fn bind(ui: &SettingsCenter) -> Timer {
    type Job = (String, Option<OverlayResult>);
    let (tx, rx) = mpsc::channel::<Job>();
    let (out, replies) = mpsc::channel();
    thread::spawn(move || {
        for (id, answer) in rx {
            let value = request("overlay", json!({"id": id, "answer": answer}));
            let overlay = value
                .ok()
                .and_then(|v| serde_json::from_value::<PanelOverlay>(v).ok());
            if out.send((id, answer.is_some(), overlay)).is_err() {
                break;
            }
        }
    });
    let current = Rc::new(RefCell::new(None::<(String, u64)>));
    let displayed = current.clone();
    // 已提交回复后忽略先前尚未返回的读取，防止旧弹窗短暂重开。
    let answering = Rc::new(std::cell::Cell::new(false));
    let sent = answering.clone();
    let weak = ui.as_weak();
    let send = tx.clone();
    ui.global::<Extensions>()
        .on_overlay_answer(move |confirmed| {
            let Some(ui) = weak.upgrade() else { return };
            if let Some((id, token)) = displayed.borrow_mut().take() {
                let confirmed = confirmed && active(&ui).as_ref() == Some(&id);
                sent.set(
                    send.send((id, Some(OverlayResult { token, confirmed })))
                        .is_ok(),
                );
            }
            ui.global::<Extensions>().set_overlay_kind("".into());
        });
    let timer = Timer::default();
    let weak = ui.as_weak();
    let mut pending = false;
    timer.start(TimerMode::Repeated, Duration::from_millis(240), move || {
        let Some(ui) = weak.upgrade() else { return };
        let ext = ui.global::<Extensions>();
        let target = active(&ui);
        if current
            .borrow()
            .as_ref()
            .is_some_and(|(id, _)| target.as_ref() != Some(id))
        {
            ext.invoke_overlay_answer(false);
        }
        while let Ok((id, answered, overlay)) = replies.try_recv() {
            if answered {
                answering.set(false);
                continue;
            }
            pending = false;
            if answering.get()
                || target.as_ref() != Some(&id)
                || (ui.get_panel_covered() && current.borrow().is_none())
            {
                continue;
            }
            let Some(layer) = overlay.filter(PanelOverlay::valid) else {
                current.borrow_mut().take();
                ext.set_overlay_kind("".into());
                continue;
            };
            let kind = match layer.kind {
                OverlayKind::Confirm => "confirm",
                OverlayKind::Drawer => "drawer",
                OverlayKind::Loading => "loading",
                OverlayKind::Close => continue,
            };
            *current.borrow_mut() = Some((id, layer.token));
            ext.set_overlay_message(layer.message.into());
            ext.set_overlay_kind(kind.into());
        }
        if !pending
            && !answering.get()
            && let Some(id) = target
        {
            pending = tx.send((id, None)).is_ok();
        }
    });
    timer
}
