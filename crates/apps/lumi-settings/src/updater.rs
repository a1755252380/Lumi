use std::{
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

use lumi_core::{config::AppConfig, theme};
use lumi_plugin_host::app_update::{
    self, APP_RELEASES_PAGE, AppReleaseInfo, InstallMode, UpdateCheckResult, UpdateTransferGuard,
};
use slint::ComponentHandle;

use crate::{
    AppUpdatePromptWindow, Settings, SettingsCenter, Theme,
    model::{SETTINGS_ACCENTS, THEMES},
    native,
};

const APP_VERSION: &str = env!("LUMI_APP_VERSION");

fn format_mb(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB", (bytes as f64 / 1024.0).max(1.0))
    }
}

fn open_url(url: &str) {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{PCWSTR, w},
    };
    let wide: Vec<u16> = url.encode_utf16().chain([0]).collect();
    unsafe {
        ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL);
    }
}

fn trigger_check(
    ui: &SettingsCenter,
    latest: Arc<Mutex<Option<AppReleaseInfo>>>,
    silent: bool,
) {
    let settings = ui.global::<Settings>();
    if settings.get_app_update_checking() || settings.get_app_update_downloading() {
        return;
    }
    settings.set_app_update_checking(true);
    if !silent {
        settings.set_app_update_status("正在检查最新版本…".into());
    }
    let weak = ui.as_weak();
    thread::spawn(move || {
        let result = app_update::check_latest(APP_VERSION);
        let _ = weak.upgrade_in_event_loop(move |ui| {
            let settings = ui.global::<Settings>();
            settings.set_app_update_checking(false);
            match result {
                Ok(UpdateCheckResult::Available(info)) => {
                    settings.set_app_update_available(true);
                    settings.set_app_update_version(info.version.clone().into());
                    settings.set_app_update_notes(info.notes.clone().into());
                    settings.set_app_update_status(
                        format!("发现新版本 v{}，可点击「立即更新」自动升级并重启。", info.version)
                            .into(),
                    );
                    // 静默检查只更新侧边栏与设置页提示，不主动弹出模态框，避免与独立更新弹窗重叠。
                    if !silent {
                        native::UpdateDialogInstance::close_existing();
                        settings.set_app_update_modal_open(true);
                        settings.invoke_notify_status(format!("发现新版本 v{}", info.version).into());
                    }
                    if let Ok(mut guard) = latest.lock() {
                        *guard = Some(info);
                    }
                }
                Ok(UpdateCheckResult::UpToDate { current, .. }) => {
                    settings.set_app_update_available(false);
                    settings.set_app_update_version("".into());
                    settings.set_app_update_notes("".into());
                    if !silent {
                        let msg = format!("当前已是最新版本（v{current}）");
                        settings.set_app_update_status(msg.clone().into());
                        settings.invoke_notify_status(msg.into());
                    }
                    if let Ok(mut guard) = latest.lock() {
                        *guard = None;
                    }
                }
                Err(error) => {
                    if !silent {
                        let msg = format!("检查更新失败：{error}");
                        settings.set_app_update_status(msg.clone().into());
                        settings.invoke_notify_status(msg.into());
                    }
                }
            }
        });
    });
}

pub(super) fn bind(
    ui: &SettingsCenter,
    auto_silent_check: bool,
    status: impl Fn(&SettingsCenter, &str) + 'static,
) {
    let latest: Arc<Mutex<Option<AppReleaseInfo>>> = Arc::new(Mutex::new(None));
    let settings = ui.global::<Settings>();
    settings.set_app_version(APP_VERSION.into());

    {
        let weak = ui.as_weak();
        settings.on_notify_status(move |msg| {
            if let Some(ui) = weak.upgrade() {
                status(&ui, msg.as_str());
            }
        });
    }

    {
        let weak = ui.as_weak();
        let latest_ref = Arc::clone(&latest);
        settings.on_check_app_update(move || {
            if let Some(ui) = weak.upgrade() {
                trigger_check(&ui, Arc::clone(&latest_ref), false);
            }
        });
    }

    {
        let weak = ui.as_weak();
        let latest_ref = Arc::clone(&latest);
        settings.on_install_app_update(move || {
            let Some(ui) = weak.upgrade() else { return };
            let settings = ui.global::<Settings>();
            if settings.get_app_update_downloading() || settings.get_app_update_checking() {
                return;
            }
            let Some(info) = latest_ref.lock().ok().and_then(|g| g.clone()) else {
                settings.invoke_notify_status("请先检查更新".into());
                return;
            };
            let transfer_guard = match UpdateTransferGuard::try_acquire() {
                Ok(Some(guard)) => guard,
                Ok(None) => {
                    let msg = "已有更新任务正在进行中，请稍候";
                    settings.set_app_update_status(msg.into());
                    settings.invoke_notify_status(msg.into());
                    return;
                }
                Err(err) => {
                    let msg = format!("无法启动更新：{err}");
                    settings.set_app_update_status(msg.clone().into());
                    settings.invoke_notify_status(msg.into());
                    return;
                }
            };
            native::UpdateDialogInstance::close_existing();
            settings.set_app_update_downloading(true);
            settings.set_app_update_progress(0.02);
            settings.set_app_update_status("正在连接下载服务器…".into());

            let weak_thread = ui.as_weak();
            thread::spawn(move || {
                let _guard = transfer_guard;
                let progress_ui = weak_thread.clone();
                let download_res = app_update::download_installer(
                    &info,
                    APP_VERSION,
                    move |downloaded, total| {
                        let ratio = if total > 0 {
                            (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let label = if total > 0 {
                            format!(
                                "正在下载更新 {} / {}",
                                format_mb(downloaded),
                                format_mb(total)
                            )
                        } else if downloaded > 0 {
                            format!("正在下载更新 {}", format_mb(downloaded))
                        } else {
                            "正在连接下载服务器…".to_owned()
                        };
                        let _ = progress_ui.upgrade_in_event_loop(move |ui| {
                            let settings = ui.global::<Settings>();
                            settings.set_app_update_progress(ratio);
                            settings.set_app_update_status(label.into());
                        });
                    },
                );

                match download_res {
                    Ok(installer_path) => {
                        let install_res = app_update::install_and_restart(&installer_path);
                        let keep_locked = matches!(install_res, Ok(InstallMode::SilentAutoRestart));
                        if keep_locked {
                            // 静默更新脚本已接管重启，保持互斥锁直到进程被更新器关闭，防止重复触发。
                            std::mem::forget(_guard);
                        }
                        let _ = weak_thread.upgrade_in_event_loop(move |ui| {
                            let settings = ui.global::<Settings>();
                            match install_res {
                                Ok(InstallMode::SilentAutoRestart) => {
                                    settings.set_app_update_progress(1.0);
                                    settings.set_app_update_status(
                                        "下载并校验完成，正在自动更新并重启 Lumi…".into(),
                                    );
                                    settings.invoke_notify_status(
                                        "正在自动更新，完成后将自动重启 Lumi…".into(),
                                    );
                                }
                                Ok(InstallMode::InteractiveFallback) => {
                                    settings.set_app_update_downloading(false);
                                    settings.set_app_update_progress(1.0);
                                    settings.set_app_update_status(
                                        "当前安装目录不可直接覆盖，已启动安装向导。".into(),
                                    );
                                    settings.invoke_notify_status(
                                        "已启动新版安装程序，请按提示完成升级".into(),
                                    );
                                }
                                Err(err) => {
                                    settings.set_app_update_downloading(false);
                                    let msg = format!("启动自动更新失败：{err}");
                                    settings.set_app_update_status(msg.clone().into());
                                    settings.invoke_notify_status(msg.into());
                                }
                            }
                        });
                    }
                    Err(err) => {
                        let _ = weak_thread.upgrade_in_event_loop(move |ui| {
                            let settings = ui.global::<Settings>();
                            settings.set_app_update_downloading(false);
                            settings.set_app_update_progress(0.0);
                            let msg = format!("下载更新失败：{err}");
                            settings.set_app_update_status(msg.clone().into());
                            settings.invoke_notify_status(msg.into());
                        });
                    }
                }
            });
        });
    }

    {
        let latest_ref = Arc::clone(&latest);
        settings.on_open_app_release(move || {
            let url = latest_ref
                .lock()
                .ok()
                .and_then(|g| g.as_ref().map(|info| info.html_url.clone()))
                .unwrap_or_else(|| APP_RELEASES_PAGE.to_owned());
            open_url(&url);
        });
    }

    // 启动设置中心时按需静默检查一次更新，有新版则在侧边栏和更新页展示提示（不自动弹窗）。
    if auto_silent_check {
        trigger_check(ui, latest, true);
    }
}

/// 独立的新版本更新弹窗（由主程序检测到新版本时拉起，可直接在弹窗内带进度在线更新）。
pub(super) fn run_standalone_dialog() -> Result<(), Box<dyn std::error::Error>> {
    let _instance = match native::UpdateDialogInstance::acquire()? {
        Some(instance) => instance,
        None => {
            native::UpdateDialogInstance::focus_existing();
            return Ok(());
        }
    };

    let UpdateCheckResult::Available(info) = app_update::check_latest(APP_VERSION)? else {
        return Ok(());
    };

    let config = AppConfig::path()
        .ok()
        .and_then(|path| AppConfig::load(&path).ok())
        .unwrap_or_default();

    let ui = AppUpdatePromptWindow::new()?;
    let mode = THEMES
        .iter()
        .position(|value| *value == config.general.settings_theme)
        .unwrap_or(0);
    let accent = SETTINGS_ACCENTS
        .iter()
        .position(|value| *value == config.general.settings_accent)
        .unwrap_or(0);
    let slint_theme = ui.global::<Theme>();
    slint_theme.set_dark_mode(match mode {
        1 => false,
        2 => true,
        _ => !theme::is_apps_light_theme(),
    });
    slint_theme.set_accent_index(accent as i32);
    slint_theme.set_anim_duration(
        if config.general.settings_animations && native::animations_enabled() {
            260
        } else {
            0
        },
    );

    ui.set_current_version(APP_VERSION.into());
    ui.set_latest_version(info.version.clone().into());
    ui.set_release_notes(info.notes.clone().into());
    ui.set_status_text("".into());

    {
        let weak = ui.as_weak();
        ui.on_dismissed(move || {
            if let Some(ui) = weak.upgrade() {
                let _ = ui.hide();
            }
        });
    }
    {
        let weak = ui.as_weak();
        ui.on_drag_window(move || {
            if let Some(ui) = weak.upgrade() {
                let _ = native::drag_window(ui.window());
            }
        });
    }
    {
        let url = info.html_url.clone();
        ui.on_open_release(move || {
            open_url(&url);
        });
    }
    {
        let weak = ui.as_weak();
        let release_info = info.clone();
        ui.on_update_now(move || {
            let Some(ui) = weak.upgrade() else { return };
            if ui.get_downloading() {
                return;
            }
            let transfer_guard = match UpdateTransferGuard::try_acquire() {
                Ok(Some(guard)) => guard,
                Ok(None) => {
                    ui.set_status_text("已有更新任务正在进行中，请稍候".into());
                    return;
                }
                Err(err) => {
                    ui.set_status_text(format!("无法启动更新：{err}").into());
                    return;
                }
            };
            ui.set_downloading(true);
            ui.set_progress(0.02);
            ui.set_status_text("正在连接下载服务器…".into());

            let weak_thread = ui.as_weak();
            let info_clone = release_info.clone();
            thread::spawn(move || {
                let _guard = transfer_guard;
                let progress_ui = weak_thread.clone();
                let download_res = app_update::download_installer(
                    &info_clone,
                    APP_VERSION,
                    move |downloaded, total| {
                        let ratio = if total > 0 {
                            (downloaded as f32 / total as f32).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let label = if total > 0 {
                            format!(
                                "正在下载更新 {} / {}",
                                format_mb(downloaded),
                                format_mb(total)
                            )
                        } else if downloaded > 0 {
                            format!("正在下载更新 {}", format_mb(downloaded))
                        } else {
                            "正在连接下载服务器…".to_owned()
                        };
                        let _ = progress_ui.upgrade_in_event_loop(move |ui| {
                            ui.set_progress(ratio);
                            ui.set_status_text(label.into());
                        });
                    },
                );

                match download_res {
                    Ok(installer_path) => {
                        let install_res = app_update::install_and_restart(&installer_path);
                        let keep_locked = matches!(install_res, Ok(InstallMode::SilentAutoRestart));
                        if keep_locked {
                            std::mem::forget(_guard);
                        }
                        let weak_hide = weak_thread.clone();
                        let _ = weak_thread.upgrade_in_event_loop(move |ui| {
                            match install_res {
                                Ok(InstallMode::SilentAutoRestart) => {
                                    ui.set_progress(1.0);
                                    ui.set_status_text(
                                        "下载并校验完成，正在自动更新并重启 Lumi…".into(),
                                    );
                                }
                                Ok(InstallMode::InteractiveFallback) => {
                                    ui.set_downloading(false);
                                    ui.set_progress(1.0);
                                    ui.set_status_text(
                                        "当前目录不可直接覆盖，已启动安装向导…".into(),
                                    );
                                    let _ = ui.hide();
                                }
                                Err(err) => {
                                    ui.set_downloading(false);
                                    ui.set_status_text(format!("启动自动更新失败：{err}").into());
                                }
                            }
                        });
                        if keep_locked {
                            thread::sleep(Duration::from_millis(600));
                            let _ = weak_hide.upgrade_in_event_loop(move |ui| {
                                let _ = ui.hide();
                            });
                        }
                    }
                    Err(err) => {
                        let _ = weak_thread.upgrade_in_event_loop(move |ui| {
                            ui.set_downloading(false);
                            ui.set_progress(0.0);
                            ui.set_status_text(format!("下载更新失败：{err}").into());
                        });
                    }
                }
            });
        });
    }

    let weak_ui = ui.as_weak();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = weak_ui.upgrade() {
            native::apply_rounded_corners(ui.window());
        }
    });

    ui.run()?;
    Ok(())
}
