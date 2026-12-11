use std::{cell::Cell, rc::Rc, time::Duration};

use serde::Deserialize;
use serde_json::{Value, json};
use slint::{ComponentHandle, Model, Timer, TimerMode};
use wry::{
    Rect, WebViewBuilder,
    dpi::{PhysicalPosition, PhysicalSize},
    http::Response,
};

use crate::{Extensions, Settings, SettingsCenter, Theme, pages::EXTENSIONS_TAB};

const EXTENSION_SCHEME: &str = "aether-extensions";
const EXTENSION_PAGE: &str = "aether-extensions://localhost/index.html";
// Wry maps the application scheme to an intercepted HTTP origin on Windows.
const WINDOWS_EXTENSION_PAGE: &str = "http://aether-extensions.localhost/index.html";

fn is_extension_page(url: &str) -> bool {
    matches!(url, EXTENSION_PAGE | WINDOWS_EXTENSION_PAGE)
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Message {
    Ready,
    Request {
        operation: String,
        #[serde(default)]
        id: String,
    },
    Edit {
        key: String,
        value: String,
    },
    Slide {
        key: String,
        position: f32,
    },
    Registry {
        url: String,
    },
    OpenDirectory,
    LocalInstall,
    PickDirectory,
}

fn handle(ui: &SettingsCenter, message: Message) {
    let extensions = ui.global::<Extensions>();
    let feature = extensions.get_feature_id();
    if !feature.is_empty() {
        match &message {
            Message::Request { operation, id } if id == feature.as_str()
                && matches!(operation.as_str(), "read" | "save" | "discard" | "reset_settings") => {}
            Message::Edit { .. } | Message::Slide { .. } if extensions.get_selected() == feature => {}
            _ => return,
        }
    }
    match message {
        Message::Request { operation, id }
            if matches!(
                operation.as_str(),
                "list"
                    | "scan"
                    | "read"
                    | "save"
                    | "discard"
                    | "reset_settings"
                    | "close"
                    | "reload"
                    | "stop"
                    | "store_list"
                    | "store_install"
                    | "store_uninstall"
            ) =>
        {
            extensions.invoke_request(operation.into(), id.into())
        }
        Message::Edit { key, value } if !extensions.get_busy() => {
            extensions.invoke_edit(key.into(), value.into())
        }
        Message::Slide { key, position } if !extensions.get_busy() => {
            extensions.invoke_slide(key.into(), position)
        }
        Message::Registry { url } if !extensions.get_busy() => {
            extensions.set_registry_url(url.into())
        }
        Message::OpenDirectory => {
            let directory = lumi_core::config::AppConfig::data_dir().join("plugins");
            if std::fs::create_dir_all(&directory).is_ok() {
                crate::native::open_path(&directory);
            }
        }
        Message::LocalInstall if !extensions.get_busy() => {
            if let Some(path) = crate::native::choose_plugin_package(ui.window()) {
                extensions.invoke_request(
                    "store_install_local".into(),
                    path.to_string_lossy().as_ref().into(),
                );
            }
        }
        Message::PickDirectory if !extensions.get_busy() => {
            if let Some(path) = crate::native::choose_plugin_directory(ui.window()) {
                extensions.set_registry_url(path.to_string_lossy().as_ref().into());
                extensions.invoke_request("store_list".into(), "".into());
            }
        }
        _ => {}
    }
}

fn snapshot(ui: &SettingsCenter) -> Value {
    let extensions = ui.global::<Extensions>();
    let installed: Vec<_> = extensions
        .get_entries()
        .iter()
        .map(|plugin| {
            json!({
                "id": plugin.id.as_str(), "name": plugin.title.as_str(),
                "kind": plugin.kind.as_str(), "detail": plugin.detail.as_str(),
                "state": plugin.state.as_str(), "version": plugin.version.as_str(),
                "diagnostic": plugin.diagnostic.as_str(), "dev": plugin.is_dev,
                "slots": serde_json::from_str::<Value>(plugin.slots.as_str()).unwrap_or_default(),
            })
        })
        .collect();
    let market: Vec<_> = extensions
        .get_store_entries()
        .iter()
        .map(|plugin| {
            json!({
                "id": plugin.id.as_str(), "name": plugin.title.as_str(),
                "kind": plugin.kind.as_str(), "detail": plugin.detail.as_str(),
                "description": plugin.description.as_str(),
                "version": plugin.version.as_str(), "updatable": plugin.updatable,
                "installed": plugin.installed,
            })
        })
        .collect();
    let fields: Vec<_> = extensions.get_fields().iter().map(|field| {
        let options: Vec<_> = field.options.iter().map(|option| option.to_string()).collect();
        json!({
            "key": field.key.as_str(), "label": field.label.as_str(), "value": field.value.as_str(),
            "kind": field.kind, "options": options, "slideMin": field.slide_min,
            "slideMax": field.slide_max, "slideStep": field.slide_step, "slideIndex": field.slide_index,
        })
    }).collect();
    json!({
        "installed": installed, "market": market, "fields": fields,
        "requestRevision": extensions.get_request_revision(),
        "feature": extensions.get_feature_id().as_str(),
        "featureError": extensions.get_feature_error().as_str(),
        "selected": extensions.get_selected().as_str(),
        "selectedTitle": extensions.get_selected_title().as_str(),
        "schema": serde_json::from_str::<Value>(extensions.get_schema().as_str()).unwrap_or_default(),
        "busy": extensions.get_busy(), "dark": ui.global::<Theme>().get_dark_mode(),
        "diagnostic": extensions.get_diagnostic().as_str(),
        "storeDiagnostic": extensions.get_store_diagnostic().as_str(),
        "registry": extensions.get_registry_url().as_str(),
        "status": ui.global::<Settings>().get_status().as_str(),
    })
}

pub(super) fn bind(ui: &SettingsCenter) -> Timer {
    let timer = Timer::default();
    let weak = ui.as_weak();
    let ready = Rc::new(Cell::new(false));
    let mut webview = None;
    let mut failed = false;
    let mut visible = false;
    let mut geometry = None;
    let mut previous = Value::Null;
    timer.start(TimerMode::Repeated, Duration::from_millis(70), move || {
        let Some(ui) = weak.upgrade() else { return };
        let page = ui.global::<Settings>().get_page();
        let active = page == EXTENSIONS_TAB as i32;
        if !active && !visible {
            return;
        }
        let window = ui.window();
        let dimensions = window.size();
        let scale = window.scale_factor();
        let x = (ui.get_extension_content_x() * scale).round() as u32;
        let y = (ui.get_extension_content_y() * scale).round() as u32;
        let width = dimensions.width.saturating_sub(x);
        let height = dimensions.height.saturating_sub(y);
        let bounds = Rect {
            position: PhysicalPosition::new(x as i32, y as i32).into(),
            size: PhysicalSize::new(width, height).into(),
        };
        if webview.is_none() && !failed {
            let html = include_str!("../ui/extension-web/index.html")
                .replace(
                    "/* BUNDLED STYLES */",
                    include_str!("../ui/extension-web/utilities.css"),
                )
                .replace(
                    "/* NATIVE BRIDGE */",
                    include_str!("../ui/extension-web/bridge.js"),
                );
            let ipc_ui = ui.as_weak();
            let ipc_ready = Rc::clone(&ready);
            match WebViewBuilder::new()
                .with_custom_protocol(EXTENSION_SCHEME.to_owned(), move |_, request| {
                    let page = is_extension_page(&request.uri().to_string());
                    Response::builder()
                        .status(if page { 200 } else { 404 })
                        .header("Content-Type", "text/html; charset=utf-8")
                        .body(if page {
                            html.as_bytes().to_vec().into()
                        } else {
                            Vec::new().into()
                        })
                        .expect("static extension response")
                })
                .with_url(EXTENSION_PAGE)
                .with_bounds(bounds)
                .with_visible(false)
                .with_navigation_handler(|url| is_extension_page(&url))
                .with_ipc_handler(move |request| {
                    if !is_extension_page(&request.uri().to_string())
                        || request.body().len() > 128 * 1024
                    {
                        return;
                    }
                    let Ok(message) = serde_json::from_str(request.body()) else {
                        return;
                    };
                    if matches!(message, Message::Ready) {
                        ipc_ready.set(true);
                    } else if let Some(ui) = ipc_ui.upgrade() {
                        let page = ui.global::<Settings>().get_page();
                        if page == EXTENSIONS_TAB as i32 {
                            handle(&ui, message);
                        }
                    }
                })
                .build_as_child(&window.window_handle())
            {
                Ok(view) => webview = Some(view),
                Err(error) => {
                    failed = true;
                    eprintln!("Lumi extension view: {error}");
                }
            }
        }
        let Some(view) = &webview else { return };
        let show = active && ready.get();
        if show != visible {
            let _ = view.evaluate_script(&format!("window.setNativeActive?.({show})"));
            if view.set_visible(show).is_err() {
                return;
            }
            if !show {
                let _ = view.focus_parent();
            }
            visible = show;
            ui.global::<Extensions>().set_web_active(show);
        }
        if !active {
            return;
        }
        if geometry != Some((x, y, width, height)) && view.set_bounds(bounds).is_ok() {
            geometry = Some((x, y, width, height));
        }
        if ready.get() {
            let next = snapshot(&ui);
            if next != previous
                && view
                    .evaluate_script(&format!("window.receiveNative({next})"))
                    .is_ok()
            {
                previous = next;
            }
        }
    });
    timer
}
