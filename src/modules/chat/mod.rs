//! 内置聊天仅按用户指令启动，复用面板进程管理，不向第三方插件提供配置或消息。
use crate::runtime::{FeatureModule, ModuleAction, RuntimeContext};
use lumi_core::settings_ipc::CHAT_TITLE;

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

/// 使用实际绘制的岛体定位，同一会话在两种窗口形态间切换。首次启动由聊天窗口就绪后回询。
pub(crate) fn dock(
    scene: &mut crate::modules::island::Scene,
    host: windows::Win32::Foundation::HWND,
    config: &lumi_core::config::Island,
    launch: bool,
) -> windows::core::Result<()> {
    use lumi_core::{display::to_pixels, settings_ipc::CHAT_DOCK};
    use lumi_sdk::rpc::SidecarEdge;
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW},
    };
    let Ok(chat) = (unsafe { FindWindowW(None, CHAT_TITLE) }) else {
        if launch {
            crate::host::panels::open_panel(CHAT_TITLE, "--chat-island");
        }
        return Ok(());
    };
    let msg = unsafe { RegisterWindowMessageW(CHAT_DOCK) };
    if msg == 0 {
        return Ok(());
    }
    let Some(anchor) = scene
        .sidecar_anchor
        .filter(|_| (scene.visible || scene.chat_docked) && !scene.settings_preview)
    else {
        if launch {
            crate::host::panels::open_panel(CHAT_TITLE, "--chat");
        }
        let _ = unsafe { PostMessageW(chat, msg, WPARAM(0), LPARAM(0)) };
        return Ok(());
    };
    let w = to_pixels(392., anchor.dpi);
    let h = to_pixels(470., anchor.dpi);
    let monitor = scene.monitor_bounds();
    // 始终基于灵动岛真实停靠基准框（紧凑态）定位，避免避让/展开偏移导致聊天窗口与岛体错位。
    scene.state.prepare_chat_strip();
    scene.state.robot.set_avoidance_face(None);
    let compact = scene.state.target_bounds(monitor, anchor.dpi);
    let (x, y) = match anchor.edge {
        SidecarEdge::Top => ((compact.left + compact.right - w) / 2, compact.top),
        SidecarEdge::Bottom => ((compact.left + compact.right - w) / 2, compact.bottom - h),
        SidecarEdge::Left => (compact.left, (compact.top + compact.bottom - h) / 2),
        SidecarEdge::Right => (compact.right - w, (compact.top + compact.bottom - h) / 2),
    };
    let x = x.clamp(monitor.left, (monitor.right - w).max(monitor.left));
    let y = y.clamp(monitor.top, (monitor.bottom - h).max(monitor.top));
    // 按 Windows 消息坐标约定打包有符号坐标，兼容主屏左侧的副屏。
    let pos = (x as u16 as u32) | ((y as u16 as u32) << 16);
    let dips = |px: i32| (px as f32 * 96. / anchor.dpi as f32).round() as usize;
    let edge = match anchor.edge {
        SidecarEdge::Top => 0,
        SidecarEdge::Bottom => 1,
        SidecarEdge::Left => 2,
        SidecarEdge::Right => 3,
    };
    let layout = lumi_core::settings_ipc::ChatDockLayout {
        dpi: anchor.dpi as usize,
        edge,
        pill: config.style != "notch" || edge != 0,
        width: dips(compact.right - compact.left),
        height: dips(compact.bottom - compact.top),
    };
    // 先投递主题和表情，再让窗口开始展开，避免首帧沿用独立窗口旧配色。
    sync_face(&scene.state, true);
    // 窗口先应用起始裁剪再显示，避免唤起时闪出完整矩形；原生缩略岛保持在同一位置。
    if unsafe { PostMessageW(chat, msg, WPARAM(layout.pack()), LPARAM(pos as isize)) }.is_err() {
        crate::host::panels::open_panel(CHAT_TITLE, "--chat");
    } else {
        if !scene.chat_docked {
            scene.chat_strip_progress = 0.;
        }
        scene.chat_docked = true;
    }
    scene.redraw(host, config)?;
    Ok(())
}

/// 聊天只通知前台与几何进度，主题始终由主岛决定。
pub(crate) fn handle_strip_message(
    scene: &mut crate::modules::island::Scene,
    host: windows::Win32::Foundation::HWND,
    config: &lumi_core::config::Island,
    command: usize,
    value: isize,
) -> windows::core::Result<()> {
    use lumi_core::settings_ipc::{CHAT_FACE_FOREGROUND, CHAT_FACE_PROGRESS};
    if command == CHAT_FACE_PROGRESS {
        let progress = value.clamp(0, 1000) as f32 / 1000.;
        if scene.chat_docked && scene.chat_strip_progress != progress {
            scene.chat_strip_progress = progress;
            if scene.visible && scene.chat_strip_ready {
                scene.draw(host, config)?;
            }
        }
        return Ok(());
    }
    if command == CHAT_FACE_FOREGROUND {
        raise_strip(scene, host, config)?;
    }
    sync_face(&scene.state, true);
    Ok(())
}

/// 聊天获得前台焦点后，只提升不抢焦点的原生缩略岛。侧边停靠时保留聊天正文的可见区域。
fn raise_strip(
    scene: &mut crate::modules::island::Scene,
    host: windows::Win32::Foundation::HWND,
    config: &lumi_core::config::Island,
) -> windows::core::Result<()> {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if scene.chat_docked
        && scene.visible
        && matches!(
            scene.state.edge(),
            lumi_island::DockEdge::Top | lumi_island::DockEdge::Bottom
        )
        && let Some(window) = &scene.window
        && let Ok(chat) = unsafe { FindWindowW(None, CHAT_TITLE) }
    {
        // 两个窗口都在置顶组时，单独提升非激活窗口并不能保证它位于前台窗口之上。
        // 仅改变相对层级，异步通知聊天线程，避免双方等待窗口过程。
        window.set_topmost(true)?;
        let placed = unsafe {
            SetWindowPos(
                chat,
                window.hwnd(),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
            )
        };
        if placed.is_ok() && !scene.chat_strip_ready {
            scene.chat_strip_ready = true;
            scene.draw(host, config)?;
        }
    }
    Ok(())
}

/// 退出聊天时只恢复交互，避免重新创建岛体或播放入场动画。
pub(crate) fn undock(
    scene: &mut crate::modules::island::Scene,
    host: windows::Win32::Foundation::HWND,
    config: &lumi_core::config::Island,
) -> windows::core::Result<()> {
    if scene.chat_docked {
        scene.chat_docked = false;
        scene.chat_strip_ready = false;
        scene.state.collapse();
        scene.redraw(host, config)?;
    }
    Ok(())
}

/// 表情不变时也要同步壁纸、主题包或系统引起的明暗变化。
pub(crate) fn sync_face(state: &lumi_island::IslandState, force: bool) {
    use lumi_core::settings_ipc::{CHAT_FACE, WALLPAPER_THEME_DARK, WALLPAPER_THEME_LIGHT};
    use std::sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    };
    use windows::Win32::{
        Foundation::{LPARAM, WPARAM},
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW},
    };
    static LAST_FACE: AtomicUsize = AtomicUsize::new(0);
    static MSG_ID: OnceLock<u32> = OnceLock::new();
    let packed = state.robot.sync_face().pack();
    let key = (packed << 1) | usize::from(state.light_mode);
    if !force && LAST_FACE.load(Ordering::Relaxed) == key {
        return;
    }
    LAST_FACE.store(key, Ordering::Relaxed);
    let msg = *MSG_ID.get_or_init(|| unsafe { RegisterWindowMessageW(CHAT_FACE) });
    if msg == 0 {
        return;
    }
    // 内嵌页与独立窗口可能同时打开，复用同一份表情帧。设置中心自行决定主题。
    if let Ok(settings) = unsafe { FindWindowW(lumi_core::settings_ipc::SETTINGS_MESSAGE_CLASS, None) } {
        let _ = unsafe { PostMessageW(settings, msg, WPARAM(packed), LPARAM(0)) };
    }
    if let Ok(chat) = unsafe { FindWindowW(None, CHAT_TITLE) } {
        // 保留原表情编码，附带已解析的主题。旧聊天窗口忽略 LPARAM。
        let theme = if state.light_mode {
            WALLPAPER_THEME_LIGHT
        } else {
            WALLPAPER_THEME_DARK
        };
        let _ = unsafe { PostMessageW(chat, msg, WPARAM(packed), LPARAM(theme as isize)) };
    }
}
