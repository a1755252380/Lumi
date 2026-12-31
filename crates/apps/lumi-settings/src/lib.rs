mod ai_permissions;
mod bg_image;
mod bubble_ai_tools;
mod chat_request;
mod appointments;
mod chat_memory;
mod chat;
pub use chat::run_chat;
mod controller;
mod daily_tools;
mod device_audit;
mod diagnostics;
mod dock_canvas;
mod extensions;
mod island_preview;
mod lyrics_canvas;
mod mail;
mod markdown;
mod model;
mod native;
mod native_panel;
mod pages;
mod panel_overlay;
mod quota;
mod spectrum_canvas;
mod updater;
mod weather;
mod widget_edit;
mod widget_panel;
mod welcome;
pub use widget_panel::run_widget_panel_singleton;

use std::error::Error;

use lumi_audio::AudioNotifier;
use lumi_core::{config::AppConfig, event::LumiEvent, hot_reload};
use slint::ComponentHandle;
use windows::{
    Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW},
    core::{PCWSTR, w},
};

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

// 保留原来的类型导出路径，让业务代码与 Slint 生成代码分别缓存。
pub use lumi_settings_ui::*;

struct UiComApartment(bool);

impl UiComApartment {
    fn enter() -> Self {
        let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self(status.is_ok())
    }
}

impl Drop for UiComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// 在创建首个 Slint 窗口前，将内置 `ChillRoundM.otf` 注册到 Slint 共享字体集合。
pub(crate) fn ensure_bundled_font_loaded() {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        let Some(path) = lumi_core::fonts::bundled_font_path() else {
            return;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            return;
        };
        let blob = slint::fontique_012::fontique::Blob::new(std::sync::Arc::new(bytes));
        let mut collection = slint::fontique_012::shared_collection();
        let _ = collection.register_fonts(blob, None);
    });
}

fn run(open_salary: bool, open_update: bool) -> Result<(), Box<dyn Error>> {
    ensure_bundled_font_loaded();
    let _com = UiComApartment::enter();
    let path = AppConfig::path()?;
    let config = AppConfig::initialize(&path).unwrap_or_else(|error| {
        eprintln!("Unable to read Lumi configuration: {error}");
        AppConfig::default()
    });
    lumi_core::proxy::set_follow_system(config.general.follow_system_proxy);
    let audio = config.audio.clone();
    let ui = SettingsCenter::new()?;
    let controller = controller::Controller::new(config, path.clone(), native::MessageHost::new()?);
    controller.bind(&ui);
    welcome::bind_replay(&ui, std::rc::Rc::downgrade(&controller));
    ai_permissions::bind(&ui);
    let weak_controller = std::rc::Rc::downgrade(&controller);
    let _extensions = extensions::bind(&ui, move |ui, message| {
        if let Some(controller) = weak_controller.upgrade() {
            controller.status(ui, message);
        }
    });
    chat::bind_embedded(&ui);
    let weak_controller = std::rc::Rc::downgrade(&controller);
    updater::bind(&ui, !open_update, move |ui, message| {
        if let Some(controller) = weak_controller.upgrade() {
            controller.status(ui, message);
        }
    });
    if open_salary {
        open_salary_page(&ui);
    } else if open_update {
        open_update_page(&ui);
    }

    let recipient = controller.ipc.hwnd.0 as usize;
    let _watcher = hot_reload::watch(&path, move |event| {
        if matches!(event, LumiEvent::ConfigChanged) {
            native::post(recipient, native::CONFIG_CHANGED);
        }
    })?;
    let _audio = AudioNotifier::new(&audio, Box::new(move |event| {
        if matches!(event, LumiEvent::AudioEndpointsChanged | LumiEvent::AudioDefaultChanged { .. }) {
            native::post(recipient, native::AUDIO_CHANGED);
        }
    })).map_err(|error| eprintln!("Unable to listen for audio device changes: {error}")).ok();

    let weak_ui = ui.as_weak();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak_ui.upgrade() {
            native::apply_rounded_corners(ui.window());
        }
    });

    let result = ui.run();
    controller.shutdown(&ui);
    result?;
    Ok(())
}

pub fn run_update_dialog() {
    ensure_bundled_font_loaded();
    let _com = UiComApartment::enter();
    if let Err(error) = updater::run_standalone_dialog() {
        eprintln!("lumi-update-dialog: {error}");
    }
}

/// 以单实例模式启动陪伴聊天窗口；若已有实例运行则轮询等待其窗口就绪并置前。
pub fn run_chat_singleton() {
    ensure_bundled_font_loaded();
    use lumi_core::settings_ipc::CHAT_TITLE;
    use windows::Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, SetLastError,
        },
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{
            FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
        },
    };
    unsafe {
        SetLastError(ERROR_SUCCESS);
        match CreateMutexW(None, false, w!("Local\\Lumi.Chat.Singleton")) {
            Ok(handle) if GetLastError() != ERROR_ALREADY_EXISTS => {
                run_chat();
                let _ = CloseHandle(handle);
            }
            Ok(handle) => {
                let _ = CloseHandle(handle);
                // 并发启动时，持锁进程可能尚未创建窗口。
                for _ in 0..40 {
                    if let Ok(hwnd) = FindWindowW(None, CHAT_TITLE) {
                        let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            Err(error) => eprintln!("Lumi chat: {error}"),
        }
    }
}

pub fn run_settings() {
    if std::env::args().any(|arg| arg == "--welcome") {
        welcome::run();
        return;
    }
    let open_salary = std::env::args().any(|arg| arg == "--settings-salary");
    let open_update = std::env::args().any(|arg| arg == "--settings-update");
    let instance = native::Instance::acquire();
    let result = match &instance {
        Ok(Some(_)) => run(open_salary, open_update),
        Ok(None) => {
            if open_salary {
                request_salary_page();
            }
            native::Instance::focus_existing();
            return;
        }
        Err(error) => Err(error.clone().into()),
    };
    if let Err(error) = result {
        eprintln!("lumi-settings: {error}");
        let message = format!("Lumi 设置无法运行\n{error}").encode_utf16().chain([0]).collect::<Vec<_>>();
        unsafe {
            MessageBoxW(None, PCWSTR(message.as_ptr()), w!("Lumi 设置中心"), MB_OK | MB_ICONERROR);
        }
        std::process::exit(1);
    }
}

fn open_salary_page(ui: &SettingsCenter) {
    let extensions = ui.global::<Extensions>();
    extensions.set_active_tab(0);
    ui.global::<Settings>().invoke_navigate(pages::EXTENSIONS_TAB as i32);
    extensions.invoke_request("open".into(), "salary".into());
}

fn open_update_page(ui: &SettingsCenter) {
    let settings = ui.global::<Settings>();
    settings.set_jump_section(3);
    settings.invoke_navigate(10);
    settings.invoke_check_app_update();
}

pub fn request_salary_page() -> bool {
    use lumi_core::settings_ipc::{OPEN_SALARY_SETTINGS, SETTINGS_MESSAGE_CLASS};
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW};
    unsafe {
        let message = RegisterWindowMessageW(OPEN_SALARY_SETTINGS);
        message != 0 && FindWindowW(SETTINGS_MESSAGE_CLASS, None)
            .and_then(|hwnd| PostMessageW(hwnd, message, WPARAM(0), LPARAM(0)))
            .is_ok()
    }
}
