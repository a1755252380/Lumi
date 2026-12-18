//! 内置聊天仅按用户指令启动，复用面板进程管理，不向第三方插件提供配置或消息。
use crate::runtime::{FeatureModule, ModuleAction, RuntimeContext};
use lumi_core::settings_ipc::CHAT_TITLE;
use windows::core::w;

pub struct ChatFeature;
impl FeatureModule for ChatFeature {
    fn id(&self) -> &'static str {
        "chat"
    }
    fn on_action(&mut self, action: &ModuleAction, _: &mut RuntimeContext<'_>) -> bool {
        if matches!(action,ModuleAction::Command{target:"chat",name} if name=="open_panel") {
            crate::host::panels::open_panel(CHAT_TITLE, "--chat");
            return true;
        }
        false
    }
}

pub fn run() {
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowW, SW_RESTORE, SetForegroundWindow, ShowWindowAsync,
    };
    match crate::host::Instance::acquire(w!("Local\\Lumi.Chat.Singleton")) {
        Ok(Some(_guard)) => lumi_settings::run_chat(),
        Ok(None) => {
            // 并发启动时，持锁进程可能尚未创建窗口。
            for _ in 0..40 {
                if let Ok(hwnd) = unsafe { FindWindowW(None, CHAT_TITLE) } {
                    unsafe {
                        let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                        let _ = SetForegroundWindow(hwnd);
                    }
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        Err(e) => eprintln!("Lumi chat: {e}"),
    }
}
