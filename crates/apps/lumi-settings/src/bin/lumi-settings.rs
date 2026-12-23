#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

/// Lumi 设置中心、陪伴聊天与独立更新弹窗的独立进程入口。
/// 与常驻宿主 `lumi.exe` 拆分为独立可执行文件，修改主程序时无需重新编译和链接 Slint 设置中心。
fn main() {
    if std::env::args().any(|arg| arg == "--update-dialog") {
        lumi_settings::run_update_dialog();
        return;
    }
    if std::env::args().any(|arg| matches!(arg.as_str(), "--chat" | "--chat-island")) {
        lumi_settings::run_chat_singleton();
        return;
    }
    if std::env::args().any(|arg| arg == "--widget-panel") {
        lumi_settings::run_widget_panel_singleton();
        return;
    }
    lumi_settings::run_settings();
}
