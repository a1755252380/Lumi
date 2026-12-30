//! 只在独立测试进程中运行。通过正式 Slint 回调提交合成任务，禁止接入用户宿主。
use super::*;
use std::cell::Cell;

#[test]
#[ignore = "需要隔离宿主、Windows 交互桌面及独立进程"]
fn desktop_client() {
    assert!(
        AppConfig::data_dir()
            .join(".assistant-desktop-test")
            .is_file()
    );
    std::env::var("LUMI_TEST_DESKTOP_PID")
        .unwrap()
        .parse::<u32>()
        .unwrap();
    let _com = UiComApartment::enter();
    crate::ensure_bundled_font_loaded();
    match std::env::var("LUMI_TEST_ROLE").unwrap().as_str() {
        "chat" => {
            let ui = CompanionChat::new().unwrap();
            ui.show().unwrap();
            super::super::window::bind(&ui, 60);
            drive(ui);
        }
        "settings" => {
            let ui = SettingsCenter::new().unwrap();
            ui.global::<crate::Settings>().set_page(18);
            ui.show().unwrap();
            super::super::window::watch_settings(&ui, 60);
            drive(ui);
        }
        _ => panic!("invalid desktop role"),
    }
}
fn drive<H: ChatHost>(ui: H) {
    let state = Shared::default();
    super::super::bind_core(&ui, &state);
    ui.chat().set_ready(true);
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let timer = slint::Timer::default();
    let weak = ui.as_weak();
    let waiting = Cell::new(false);
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(40),
        move || {
            let Some(ui) = weak.upgrade() else { return };
            let chat = ui.chat();
            if chat.get_pending() {
                return;
            }
            if waiting.replace(false) {
                println!(
                    "receipt {}",
                    json!([
                        chat.get_assistant().as_str(),
                        chat.get_problem().as_str(),
                        chat.get_assistant_confirm()
                    ])
                );
            }
            let q = match rx.try_recv() {
                Ok(q) => q,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => {
                    slint::quit_event_loop().unwrap();
                    return;
                }
            };
            waiting.set(true);
            if let Some(btn) = q.strip_prefix("button ") {
                chat.invoke_action(format!("assistant:{btn}").into());
            } else {
                chat.set_draft(q.into());
                chat.invoke_action("send".into());
            }
        },
    );
    println!("desktop-ready");
    slint::run_event_loop().unwrap();
}
