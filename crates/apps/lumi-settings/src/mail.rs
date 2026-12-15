use std::{
    cell::RefCell,
    io,
    path::{Path, PathBuf},
    rc::Rc,
    thread,
    time::Duration,
};

use lumi_core::config::{AppConfig, MailAccount};
use lumi_mail::inbox::{self, ConnectRequest, Provider};
use slint::{ComponentHandle, Timer, TimerMode, VecModel};

use crate::{MailRow, Settings, SettingsCenter, native};

const MAIL_STATUS_DURATION: Duration = Duration::from_millis(2800);

thread_local! {
    static MAIL_STATUS_TIMER: RefCell<Option<Timer>> = const { RefCell::new(None) };
}

fn stop_status_timer() {
    MAIL_STATUS_TIMER.with(|slot| {
        if let Some(timer) = slot.borrow().as_ref() {
            timer.stop();
        }
    });
}

fn set_transient_status(ui: &SettingsCenter, message: impl Into<slint::SharedString>) {
    ui.global::<Settings>().set_mail_status(message.into());
    let weak = ui.as_weak();
    MAIL_STATUS_TIMER.with(|slot| {
        let mut guard = slot.borrow_mut();
        let timer = guard.get_or_insert_with(Timer::default);
        timer.stop();
        timer.start(TimerMode::SingleShot, MAIL_STATUS_DURATION, move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Settings>().set_mail_status("".into());
            }
        });
    });
}

fn reload(ui: &SettingsCenter, accounts: &RefCell<Vec<MailAccount>>) {
    let settings = ui.global::<Settings>();
    settings.set_gmail_configured(inbox::gmail_configured());
    if let Ok(path) = AppConfig::path()
        && let Ok(cfg) = AppConfig::load(&path)
    {
        let ignored: slint::SharedString = cfg.mail.ignored_senders.join(", ").into();
        let keywords: slint::SharedString = cfg.mail.custom_otp_keywords.join(", ").into();
        settings.set_mail_ignored_senders(ignored.clone());
        settings.set_mail_saved_ignored_senders(ignored);
        settings.set_mail_custom_keywords(keywords.clone());
        settings.set_mail_saved_custom_keywords(keywords);
    }
    match inbox::accounts() {
        Ok(list) => {
            let rows = list.iter().map(|account| MailRow {
                address: account.username.as_str().into(),
                provider: inbox::provider_display_name(account).into(),
                enabled: account.enabled,
                use_proxy: account.use_proxy,
                supports_proxy: inbox::supports_proxy(account),
                removable: inbox::can_remove(account),
            });
            settings.set_mail_accounts(Rc::new(VecModel::from_iter(rows)).into());
            *accounts.borrow_mut() = list;
        }
        Err(error) => set_transient_status(ui, format!("无法读取邮箱账户：{error}")),
    }
}

fn run(
    ui: &SettingsCenter,
    working: &str,
    success: &'static str,
    job: impl FnOnce() -> io::Result<()> + Send + 'static,
) {
    let settings = ui.global::<Settings>();
    if settings.get_mail_busy() {
        return;
    }
    stop_status_timer();
    settings.set_mail_busy(true);
    settings.set_mail_status(working.into());
    let weak = ui.as_weak();
    if thread::Builder::new()
        .name("settings-mail".into())
        .spawn(move || {
            let result = job();
            let _ = weak.upgrade_in_event_loop(move |ui| {
                let settings = ui.global::<Settings>();
                settings.set_mail_busy(false);
                match result {
                    Ok(()) => {
                        set_transient_status(&ui, success);
                        settings.invoke_refresh_mail();
                    }
                    Err(error) => set_transient_status(&ui, error.to_string()),
                }
            });
        })
        .is_err()
    {
        settings.set_mail_busy(false);
        set_transient_status(ui, "无法启动邮箱后台任务");
    }
}

pub fn bind(ui: &SettingsCenter) {
    let settings = ui.global::<Settings>();
    let accounts = Rc::new(RefCell::new(Vec::new()));

    {
        let weak = ui.as_weak();
        let list = accounts.clone();
        settings.on_refresh_mail(move || {
            if let Some(ui) = weak.upgrade() {
                reload(&ui, &list);
            }
        });
    }

    {
        let weak = ui.as_weak();
        settings.on_save_mail_rules(move |ignored, keywords| {
            let Some(ui) = weak.upgrade() else { return };
            let split_items = |raw: &str| -> Vec<String> {
                raw.split([',', '，', ';', '；', '\n'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect()
            };
            let parsed_ignored = split_items(&ignored);
            let parsed_keywords = split_items(&keywords);
            let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                let path = AppConfig::path()?;
                let mut cfg = AppConfig::load(&path)?;
                cfg.mail.ignored_senders = parsed_ignored.clone();
                cfg.mail.custom_otp_keywords = parsed_keywords.clone();
                cfg.save(&path)
            })();
            match result {
                Ok(()) => {
                    let settings = ui.global::<Settings>();
                    let normalized_ignored: slint::SharedString = parsed_ignored.join(", ").into();
                    let normalized_keywords: slint::SharedString = parsed_keywords.join(", ").into();
                    settings.set_mail_ignored_senders(normalized_ignored.clone());
                    settings.set_mail_saved_ignored_senders(normalized_ignored);
                    settings.set_mail_custom_keywords(normalized_keywords.clone());
                    settings.set_mail_saved_custom_keywords(normalized_keywords);
                    set_transient_status(&ui, "验证码识别规则已保存");
                }
                Err(err) => set_transient_status(&ui, format!("保存规则失败：{err}")),
            }
        });
    }

    {
        let weak = ui.as_weak();
        settings.on_connect_mail(
            move |provider_idx, username, secret, custom_host, custom_port, use_proxy| {
                let Some(ui) = weak.upgrade() else { return };
                let Some(provider) = Provider::from_index(provider_idx) else {
                    return;
                };
                let port = custom_port.trim().parse::<u16>().unwrap_or(993);
                let working = if matches!(provider, Provider::GmailApi) {
                    "请在系统浏览器完成 Gmail 授权…"
                } else {
                    "正在测试并关联邮箱…"
                };
                let req = ConnectRequest {
                    provider,
                    username: username.trim().to_owned(),
                    password: secret.trim().to_owned(),
                    custom_host: custom_host.trim().to_owned(),
                    custom_port: port,
                    use_proxy,
                };
                run(&ui, working, "邮箱已关联并验证通过", move || {
                    inbox::connect_request(req, |url| {
                        native::open_path(Path::new(url))
                            .then_some(())
                            .ok_or_else(|| io::Error::other("无法打开系统浏览器"))
                    })
                    .map(|_| ())
                });
            },
        );
    }

    {
        let weak = ui.as_weak();
        let list = accounts.clone();
        settings.on_disconnect_mail(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(account) = usize::try_from(index)
                .ok()
                .and_then(|index| list.borrow().get(index).cloned())
                .filter(inbox::can_remove)
            else {
                return;
            };
            run(
                &ui,
                "正在取消关联…",
                "邮箱已取消关联并清除凭据",
                move || inbox::disconnect(&account),
            );
        });
    }

    {
        let weak = ui.as_weak();
        let list = accounts.clone();
        settings.on_test_mail(move |index| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(account) = usize::try_from(index)
                .ok()
                .and_then(|index| list.borrow().get(index).cloned())
            else {
                return;
            };
            run(&ui, "正在测试邮箱连接…", "连接测试通过", move || {
                inbox::test_connection(&account)
            });
        });
    }

    {
        let weak = ui.as_weak();
        let list = accounts.clone();
        settings.on_toggle_mail_enabled(move |index, enabled| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(account) = usize::try_from(index)
                .ok()
                .and_then(|index| list.borrow().get(index).cloned())
            else {
                return;
            };
            match inbox::set_enabled(&account, enabled) {
                Ok(()) => {
                    reload(&ui, &list);
                    set_transient_status(
                        &ui,
                        if enabled { "已启用该邮箱监控" } else { "已暂停该邮箱监控" },
                    );
                }
                Err(err) => set_transient_status(&ui, err.to_string()),
            }
        });
    }

    {
        let weak = ui.as_weak();
        let list = accounts.clone();
        settings.on_toggle_mail_proxy(move |index, use_proxy| {
            let Some(ui) = weak.upgrade() else { return };
            let Some(account) = usize::try_from(index)
                .ok()
                .and_then(|index| list.borrow().get(index).cloned())
            else {
                return;
            };
            match inbox::set_use_proxy(&account, use_proxy) {
                Ok(()) => {
                    reload(&ui, &list);
                    set_transient_status(
                        &ui,
                        if use_proxy {
                            "已切换为使用 Windows 系统代理"
                        } else {
                            "已切换为直连"
                        },
                    );
                }
                Err(err) => set_transient_status(&ui, err.to_string()),
            }
        });
    }

    {
        let weak = ui.as_weak();
        settings.on_import_gmail(move |path| {
            let Some(ui) = weak.upgrade() else { return };
            let path = path.trim().trim_matches('"');
            if path.is_empty() {
                set_transient_status(&ui, "请输入或选择 Google OAuth 桌面客户端 JSON 文件");
                return;
            }
            let path = PathBuf::from(path);
            run(
                &ui,
                "正在导入 Gmail 配置…",
                "Gmail OAuth 配置已导入",
                move || inbox::import_gmail_config(&path),
            );
        });
    }

    {
        let weak = ui.as_weak();
        settings.on_browse_gmail_json(move || {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(path) = native::pick_json_file() {
                run(
                    &ui,
                    "正在导入 Gmail 配置…",
                    "Gmail OAuth 配置已导入",
                    move || inbox::import_gmail_config(&path),
                );
            }
        });
    }

    {
        let weak = ui.as_weak();
        settings.on_open_mail_help(move |provider_idx| {
            let Some(ui) = weak.upgrade() else { return };
            if let Some(provider) = Provider::from_index(provider_idx) {
                let url = provider.guide().help_url;
                if !url.is_empty() && !native::open_path(Path::new(url)) {
                    set_transient_status(&ui, "无法打开系统浏览器");
                }
            }
        });
    }
}
