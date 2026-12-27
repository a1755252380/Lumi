use slint::winit_030::winit::platform::windows::WindowAttributesExtWindows;
use std::{cell::RefCell, sync::OnceLock, thread::LocalKey, time::Duration};

pub(crate) const TOOL_IDLE_TIMEOUT: Duration = Duration::from_secs(30);

/// 短暂移出工具栏时保留热窗口。长时间隐藏后在所属线程释放窗口和渲染上下文。
pub(crate) fn hide_tools<T: slint::ComponentHandle + 'static>(
    ui: &'static LocalKey<RefCell<Option<T>>>,
    timer: &slint::Timer,
) {
    let hidden = ui.with_borrow(|slot| slot.as_ref().is_some_and(|panel| panel.hide().is_ok()));
    if hidden {
        timer.start(slint::TimerMode::SingleShot, TOOL_IDLE_TIMEOUT, move || {
            ui.with_borrow_mut(|slot| {
                if slot.as_ref().is_some_and(|panel| !panel.window().is_visible()) {
                    *slot = None;
                }
            });
        });
    }
}

/// 重建工具栏时，在首帧显示前排除任务栏按钮，避免先显示再摘除造成闪现。
pub(crate) fn tools_backend() -> slint::BackendSelector {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(|attributes| attributes.with_skip_taskbar(true))
}

/// 全局共享的单一 Slint `winit` 事件循环线程。
/// 同一进程内只能初始化一次 Slint 后端，频谱与桌面歌词悬浮工具条必须共用此循环。
pub fn invoke(task: impl FnOnce() + Send + 'static) {
    static START: OnceLock<()> = OnceLock::new();
    START.get_or_init(|| {
        std::thread::Builder::new()
            .name("lumi-slint-tools".into())
            .spawn(|| {
                if let Err(e) = tools_backend().select() {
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
