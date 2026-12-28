//! 在独立测试进程中运行真实序曲窗口，不读取或执行任何启动项。
use super::ManagerWindow;
use lumi_sdk::{
    panel::{hwnd, EmbedController},
    rpc::PanelEmbed,
};
use slint::{ComponentHandle, Timer, TimerMode};
use std::{
    process::Command,
    time::{Duration, Instant},
};
use windows::{
    core::w,
    Win32::{Foundation::HWND, UI::WindowsAndMessaging::*},
};

#[test]
#[ignore = "需要 Windows 桌面，创建隐藏的跨进程面板宿主"]
fn cross_process_panel() {
    const KEY: &str = "LUMI_TEST_PANEL_HOST";
    if let Ok(value) = std::env::var(KEY) {
        run_panel(value.parse().unwrap());
        return;
    }
    // SAFETY: 使用系统 STATIC 类，只操作本测试创建的隐藏宿主，持续泵消息避免跨进程挂起。
    unsafe {
        let host = CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("Lumi panel test"),
            WS_POPUP,
            10,
            10,
            1420,
            860,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "panel_test::cross_process_panel",
                "--ignored",
                "--exact",
                "--nocapture",
            ])
            .env(KEY, (host.0 as usize).to_string())
            .spawn()
            .unwrap();
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait().unwrap() {
                break status;
            }
            if start.elapsed() > Duration::from_secs(15) {
                let _ = child.kill();
                let _ = child.wait();
                panic!("跨进程嵌入超时");
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        DestroyWindow(host).unwrap();
        assert!(status.success());
    }
}

fn run_panel(parent_hwnd: u64) {
    let win = ManagerWindow::new().unwrap();
    let panel = EmbedController::default();
    let independent = ManagerWindow::new().unwrap();
    let publish = |revision: u64, embedded: &str| {
        assert!(
            lumi_sdk::surface::CURRENT
                .accept(serde_json::json!({
                    "revision":revision,
                    "embedded":{"material":embedded,"tone":"default","dark":false},
                    "standalone":{"material":"metal","tone":"default","dark":true}
                }))
                .embedded
        );
    };
    publish(1, "liquid_glass");
    lumi_sdk::apply_panel_surface!(independent, false);
    independent
        .window()
        .set_position(slint::PhysicalPosition::new(-30000, -30000));
    independent.show().unwrap();
    let mut req = PanelEmbed {
        parent_hwnd,
        x: 222,
        y: 102,
        width: 1192,
        height: 752,
        visible: true,
        dark_mode: false,
        accent_index: 0,
    };
    let mut step = 0;
    let timer = Timer::default();
    timer.start(TimerMode::Repeated, Duration::from_millis(120), move || {
        let host = HWND(parent_hwnd as *mut _);
        match step {
            0 => {
                win.set_panel_x(req.x);
                win.set_panel_y(req.y);
                win.set_embedded(true);
                lumi_sdk::apply_panel_surface!(win, true);
                panel.attach(&win, req, |_| panic!("挂载失败"));
            }
            1..=3 => {
                assert!(independent.window().is_visible());
                assert_eq!(independent.get_surface_index(), 3);
                assert!(independent.get_dark_mode());
                assert_eq!(win.get_surface_index(), [0, 0, 3, 4][step as usize]);
                if step == 1 {
                    // 顶部留白应呈现整窗玻璃渐变，纯色底会使两端像素完全相同。
                    let frame = win.window().take_snapshot().unwrap();
                    let row = &frame.as_slice()[..frame.width() as usize];
                    assert_ne!(row[row.len() / 8], row[row.len() * 7 / 8]);
                }
                assert!(!win.get_dark_mode());
                let child = hwnd(win.window()).unwrap();
                // SAFETY: 仅读写自己的测试面板，模拟后端覆盖挂载状态。
                unsafe {
                    assert!(panel.is_embedded());
                    assert_eq!(GetAncestor(child, GA_PARENT), host);
                    let style = GetWindowLongPtrW(child, GWL_STYLE) as u32;
                    assert_ne!(style & WS_CHILD.0, 0);
                    assert_eq!(
                        GetWindowLongPtrW(child, GWL_EXSTYLE) as u32 & WS_EX_APPWINDOW.0,
                        0
                    );
                    let mut rect = Default::default();
                    GetWindowRect(child, &mut rect).unwrap();
                    let mut origin = Default::default();
                    GetWindowRect(host, &mut origin).unwrap();
                    assert_eq!(
                        (
                            rect.left - origin.left,
                            rect.top - origin.top,
                            rect.right - rect.left,
                            rect.bottom - rect.top
                        ),
                        (req.x, req.y, req.width, req.height)
                    );
                    if step == 1 {
                        publish(2, "metal");
                        lumi_sdk::apply_panel_surface!(win, true);
                        let _ = ShowWindow(child, SW_HIDE);
                        let _ = SetParent(child, HWND::default());
                        SetWindowLongPtrW(child, GWL_STYLE, WS_POPUP.0 as isize);
                        SetWindowLongPtrW(child, GWL_EXSTYLE, WS_EX_APPWINDOW.0 as isize);
                        assert!(!panel.is_embedded());
                    } else if step == 2 {
                        publish(3, "paper");
                        lumi_sdk::apply_panel_surface!(win, true);
                        req.width -= 100;
                        req.x += 10;
                        win.set_panel_x(req.x);
                        panel.attach(&win, req, |_| panic!("调整尺寸失败"));
                    } else {
                        panel.detach(&win);
                        publish(4, "mica");
                        lumi_sdk::apply_panel_surface!(win, true);
                        assert_eq!(win.get_surface_index(), 2);
                        panel.attach(&win, req, |_| panic!("重新挂载失败"));
                        panel.detach(&win);
                    }
                }
            }
            4..=6 => {
                assert!(!panel.is_embedded());
                assert!(!win.window().is_visible());
                if step == 6 {
                    independent.hide().unwrap();
                    slint::quit_event_loop().unwrap();
                }
            }
            _ => unreachable!(),
        }
        step += 1;
    });
    slint::run_event_loop_until_quit().unwrap();
}
