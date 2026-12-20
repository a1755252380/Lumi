//! Windows 全局快捷键监听线程（Ctrl+Shift+B 老板键 / Ctrl+Shift+R 恢复原样 / Ctrl+Shift+P 暂停）。

use std::{
    sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
};

use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    System::Threading::GetCurrentThreadId,
    UI::{
        Input::KeyboardAndMouse::{
            HOT_KEY_MODIFIERS, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
            UnregisterHotKey,
        },
        WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT},
    },
};

const ID_BOSS: i32 = 2001;
const ID_RESTORE: i32 = 2002;
const ID_PAUSE: i32 = 2003;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HotkeyCommand {
    Boss,
    Restore,
    TogglePause,
}

pub struct GlobalHotkeyGuard {
    rx: Receiver<HotkeyCommand>,
    thread_id: Arc<AtomicU32>,
    handle: Option<JoinHandle<()>>,
}

impl GlobalHotkeyGuard {
    pub fn start() -> Self {
        let (tx, rx) = mpsc::channel();
        let thread_id = Arc::new(AtomicU32::new(0));
        let tid_ref = Arc::clone(&thread_id);

        let handle = thread::Builder::new()
            .name("moyu-buddy-hotkeys".into())
            .spawn(move || unsafe {
                let tid = GetCurrentThreadId();
                tid_ref.store(tid, Ordering::Release);

                let mods: HOT_KEY_MODIFIERS = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
                let reg_boss = RegisterHotKey(HWND::default(), ID_BOSS, mods, b'B' as u32).is_ok();
                let reg_restore =
                    RegisterHotKey(HWND::default(), ID_RESTORE, mods, b'R' as u32).is_ok();
                let reg_pause =
                    RegisterHotKey(HWND::default(), ID_PAUSE, mods, b'P' as u32).is_ok();

                let mut msg = MSG::default();
                while GetMessageW(&mut msg, HWND::default(), 0, 0).as_bool() {
                    if msg.message == WM_HOTKEY {
                        let cmd = match msg.wParam.0 as i32 {
                            ID_BOSS => Some(HotkeyCommand::Boss),
                            ID_RESTORE => Some(HotkeyCommand::Restore),
                            ID_PAUSE => Some(HotkeyCommand::TogglePause),
                            _ => None,
                        };
                        if let Some(c) = cmd {
                            let _ = tx.send(c);
                        }
                    }
                }

                if reg_boss {
                    let _ = UnregisterHotKey(HWND::default(), ID_BOSS);
                }
                if reg_restore {
                    let _ = UnregisterHotKey(HWND::default(), ID_RESTORE);
                }
                if reg_pause {
                    let _ = UnregisterHotKey(HWND::default(), ID_PAUSE);
                }
            })
            .ok();

        Self {
            rx,
            thread_id,
            handle,
        }
    }

    pub fn try_poll(&self) -> Vec<HotkeyCommand> {
        let mut out = Vec::new();
        while let Ok(cmd) = self.rx.try_recv() {
            out.push(cmd);
        }
        out
    }

    pub fn stop(&mut self) {
        let tid = self.thread_id.load(Ordering::Acquire);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for GlobalHotkeyGuard {
    fn drop(&mut self) {
        self.stop();
    }
}
