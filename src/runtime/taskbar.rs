//! 宿主按任务栏实际运行状态同步手势、设置页和单次提示。
use crate::{host::{MouseHook, Tray}, modules::island::Scene};
use lumi_core::config::AppConfig;
use lumi_taskbar::TaskbarController;
use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::{RemovePropW, SetPropW}};

#[derive(Default)]
pub(super) struct Feedback {
    mouse: Option<MouseHook>,
    last: Option<(usize, bool)>,
    notified: bool,
}

impl Feedback {
    pub(super) fn sync(&mut self, host: HWND, taskbar: &TaskbarController, config: &AppConfig,
        scene: &mut Scene, tray: &mut Tray) {
        use lumi_core::settings_ipc::{TASKBAR_ENHANCED, TASKBAR_REPLACED, TASKBAR_STATUS, TASKBAR_UNKNOWN};
        let status = taskbar.compatibility_status();
        let gestures = matches!(status, 0 | TASKBAR_ENHANCED) && config.taskbar.gestures_enabled();
        if self.last != Some((status, gestures)) {
            self.last = Some((status, gestures));
            if !gestures {
                self.mouse = None;
            } else if self.mouse.is_none() {
                match MouseHook::new() {
                    Ok(hook) => self.mouse = Some(hook),
                    Err(error) => eprintln!("任务栏手势无法启动：{error}"),
                }
            }
            // 只发布枚举值，窗口销毁时由系统清除，不持久化检测结果。
            unsafe {
                if status == 0 {
                    let _ = RemovePropW(host, TASKBAR_STATUS);
                } else {
                    let _ = SetPropW(host, TASKBAR_STATUS, windows::Win32::Foundation::HANDLE(status as *mut _));
                }
            }
            if !self.notified && matches!(status, TASKBAR_REPLACED | TASKBAR_UNKNOWN) {
                self.notified = true;
                let title = if status == TASKBAR_REPLACED {
                    "检测到非 Windows 原生任务栏"
                } else {
                    "未能确认 Windows 原生任务栏"
                };
                let detail = "已暂停任务栏美化，恢复原生任务栏后将自动重试。";
                if config.island.enabled && scene.visible && scene.island_allowed {
                    let _ = scene.show_toast(host, &config.island, title, detail.into());
                    let _ = scene.redraw(host, &config.island);
                } else {
                    let _ = tray.show_toast(title, detail);
                }
            }
        }
    }
}
