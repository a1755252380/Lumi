use std::sync::OnceLock;

/// 全局共享的单一 Slint `winit` 事件循环线程。
/// 同一进程内只能初始化一次 Slint 后端，频谱与桌面歌词悬浮工具条必须共用此循环。
pub fn invoke(task: impl FnOnce() + Send + 'static) {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        std::thread::Builder::new()
            .name("lumi-slint-tools".into())
            .spawn(|| {
                if let Err(e) = slint::BackendSelector::new()
                    .backend_name("winit".into())
                    .select()
                {
                    eprintln!("共享 Slint 工具栏事件循环初始化失败: {e}");
                    return;
                }
                if let Err(e) = slint::run_event_loop_until_quit() {
                    eprintln!("共享 Slint 工具栏事件循环退出: {e}");
                }
            })
            .expect("spawn shared slint tools thread");
    });
    let _ = slint::invoke_from_event_loop(task);
}
