//! 每次登录只协调一次启动。等待线程不占用 UI 或配置工作线程。
use super::{config::LoginMode, platform, UiCommand};
use std::{sync::mpsc, time::Duration};

fn ready(mode: LoginMode, shell: bool, visible: bool) -> bool {
    shell && (mode == LoginMode::Silent || visible)
}

/// 返回的发送端随登录队列结束而释放，唤醒并终止尚在等待的线程。
pub(super) fn wait(mode: LoginMode, tx: mpsc::Sender<UiCommand>) -> mpsc::Sender<()> {
    let (cancel, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut shell = false;
        let mut started = false;
        let mut attempts = 0;
        loop {
            let visible = platform::desktop_visible();
            if !shell && (visible || mode == LoginMode::Silent) {
                shell = platform::shell_ready();
                // 锁屏可能持续数小时，Explorer 尚未初始化不能耗尽可见桌面的重试次数。
                if visible {
                    attempts += 1;
                } else {
                    attempts = 0;
                }
                if !shell && attempts >= 120 {
                    let _ = tx.send(UiCommand::ShellUnavailable);
                    return;
                }
            }

            if !started && ready(mode, shell, visible) {
                if tx.send(UiCommand::StartQueue(Some(mode))).is_err() {
                    return;
                }
                started = true;
            }
            if visible && started {
                if mode == LoginMode::Silent {
                    let _ = tx.send(UiCommand::DesktopVisible);
                }
                return;
            }
            if !matches!(
                rx.recv_timeout(Duration::from_millis(500)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ) {
                return;
            }
        }
    });
    cancel
}

#[test]
fn only_silent_can_start_behind_lock() {
    for mode in [LoginMode::AfterUnlock, LoginMode::Silent] {
        assert!(!ready(mode, false, true));
        assert!(!ready(mode, false, false));
        assert!(ready(mode, true, true));
        assert_eq!(ready(mode, true, false), mode == LoginMode::Silent);
    }
}
