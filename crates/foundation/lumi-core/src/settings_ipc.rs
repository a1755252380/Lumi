//! Contract between the resident host and the `lumi.exe --settings` subprocess.
//!
//! The settings process edits `config.toml` directly; the host picks the change
//! up through its debounced hot reload. Only the island preview needs a live
//! round trip, which uses two registered window messages:
//!
//! * [`PREVIEW_REQUEST`] is posted by the settings process to the host window
//!   (class [`HOST_CLASS`]). `wParam` is [`PREVIEW_TOGGLE`] or [`PREVIEW_END`],
//!   `lParam` is the settings process's message window.
//! * [`PREVIEW_STATE`] is posted back by the host. `wParam` is
//!   [`PREVIEW_OFF`], [`PREVIEW_ON`], or [`PREVIEW_UNAVAILABLE`].

use windows::core::{PCWSTR, w};

/// Window class of the resident host window in `lumi.exe`.
pub const HOST_CLASS: PCWSTR = w!("Lumi.Host");
/// 宿主窗口只公开任务栏检测结果，设置进程可请求复查，不能指定检测结论。
pub const TASKBAR_STATUS: PCWSTR = w!("Lumi.Taskbar.Compatibility");
pub const TASKBAR_RECHECK: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 51;
pub const TASKBAR_CHECKING: usize = 1;
pub const TASKBAR_REPLACED: usize = 2;
pub const TASKBAR_UNKNOWN: usize = 3;
pub const TASKBAR_ENHANCED: usize = 4;

/// Window class of the visible settings window in the settings subprocess.
pub const SETTINGS_CLASS: PCWSTR = w!("Lumi.Settings");
/// Title of the Slint top-level settings window.
pub const SETTINGS_TITLE: PCWSTR = w!("Lumi 设置中心");
pub const SETTINGS_MESSAGE_CLASS: PCWSTR = w!("Lumi.Settings.Host");
pub const OPEN_SALARY_SETTINGS: PCWSTR = w!("Lumi.Settings.OpenSalary");
/// 独立轻量桌面组件属性浮窗（无需进入全屏桌面编辑模式）。
pub const WIDGET_PANEL_TITLE: PCWSTR = w!("Lumi · 组件属性");
pub const WIDGET_PANEL_MUTEX: PCWSTR = w!("Local\\Lumi.WidgetPanel.Singleton");
pub const WIDGET_PANEL_MESSAGE_CLASS: PCWSTR = w!("Lumi.WidgetPanel.Host");
/// wParam = 组件索引 (0..COUNT)，lParam = (anchor_x as u16) | ((anchor_y as u16) << 16)（虚拟桌面物理坐标，有符号 16 位）。
pub const OPEN_WIDGET_PANEL: PCWSTR = w!("Lumi.WidgetPanel.Open");
/// 仅传递打开窗口的意图，消息参数不携带任何会话数据。
pub const CHAT_OPEN: PCWSTR = w!("Lumi.Companion.Open");
/// 布局消息仅携带几何信息。低 10 位保持原有 DPI，旧宿主未传尺寸时使用原型默认值。
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatDockLayout {
    pub dpi: usize,
    /// 上、下、左、右依次为 0..=3。
    pub edge: usize,
    pub pill: bool,
    pub width: usize,
    pub height: usize,
}

impl ChatDockLayout {
    pub fn pack(self) -> usize {
        self.dpi.min(1023)
            | ((self.edge & 3) << 10)
            | ((self.pill as usize) << 12)
            | (self.width.min(1023) << 13)
            | (self.height.min(511) << 23)
    }

    pub fn unpack(bits: usize) -> Self {
        let pill = bits & (1 << 12) != 0;
        let width = (bits >> 13) & 1023;
        let height = (bits >> 23) & 511;
        Self {
            dpi: bits & 1023,
            edge: (bits >> 10) & 3,
            pill,
            width: if width == 0 {
                if pill { 184 } else { 174 }
            } else {
                width
            },
            height: if height == 0 {
                if pill { 38 } else { 36 }
            } else {
                height
            },
        }
    }
}

/// 聊天进程请求岛内布局，宿主回传紧凑岛尺寸、停靠边和屏幕坐标。
/// 聊天进程发往宿主的 `wParam`: `0` 表示请求停靠展开，[`CHAT_DOCK_RELEASE`] 表示收起/弹出/关闭并恢复灵动岛。
pub const CHAT_DOCK: PCWSTR = w!("Lumi.Companion.Dock");
pub const CHAT_DOCK_RELEASE: usize = 1;
/// 聊天已获得前台焦点，请在同步表情时将缩略岛放回聊天窗口上层。
pub const CHAT_FACE_FOREGROUND: usize = 1;
/// 动画期间复用表情消息，lParam 仅携带 0..=1000 的轮廓展开进度。
pub const CHAT_FACE_PROGRESS: usize = 2;
/// 灵动岛与陪伴聊天窗口同步当前机器人表情（仅含表情编号与微动画帧号，不含隐私数据）。
/// 聊天窗口向宿主发送 `WPARAM(0)` 请求立即同步；宿主向聊天窗口发送 `ChatFaceSync::pack()`。
pub const CHAT_FACE: PCWSTR = w!("Lumi.Companion.Face");
/// 打包灵动岛当前机器人表情：bit 0 标记有效载荷，bit 1 标记是否有具体表情，bit 2 为 2 帧帧号，bit 3..11 为表情编号。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChatFaceSync {
    pub expression: Option<usize>,
    pub frame: usize,
}

impl ChatFaceSync {
    pub fn pack(self) -> usize {
        match self.expression {
            Some(index) => 1 | (1 << 1) | ((self.frame & 1) << 2) | (index.min(255) << 3),
            None => 1,
        }
    }

    pub fn unpack(bits: usize) -> Option<Self> {
        if bits & 1 == 0 {
            return None;
        }
        let expression = (bits & (1 << 1) != 0).then_some((bits >> 3) & 255);
        Some(Self {
            expression,
            frame: (bits >> 2) & 1,
        })
    }
}
pub const CHAT_TITLE: PCWSTR = w!("Lumi 陪伴聊天");
pub const MAIL_TITLE: PCWSTR = w!("Lumi 收件箱");
/// Named mutex that keeps a single settings process alive.
pub const SETTINGS_MUTEX: PCWSTR = w!("Local\\Lumi.Settings.Singleton");
/// Title of the standalone app update prompt window.
pub const UPDATE_DIALOG_TITLE: PCWSTR = w!("Lumi 发现新版本");
/// Named mutex that keeps a single standalone update dialog alive.
pub const UPDATE_DIALOG_MUTEX: PCWSTR = w!("Local\\Lumi.UpdateDialog.Singleton");

pub const PREVIEW_REQUEST: PCWSTR = w!("Lumi.Settings.PreviewRequest");
pub const PREVIEW_STATE: PCWSTR = w!("Lumi.Settings.PreviewState");

pub const PREVIEW_TOGGLE: usize = 0;
pub const PREVIEW_END: usize = 1;

pub const PREVIEW_OFF: usize = 0;
pub const PREVIEW_ON: usize = 1;
pub const PREVIEW_UNAVAILABLE: usize = 2;

/// Title of the Slint top-level wallpaper window.
pub const WALLPAPER_TITLE: PCWSTR = w!("Lumi · 光影随行");
/// Named mutex that keeps a single wallpaper panel process alive.
pub const WALLPAPER_MUTEX: PCWSTR = w!("Local\\Lumi.Wallpaper.Singleton");
/// Registered window message posted by the wallpaper subprocess to `HOST_CLASS`
/// when wallpaper luma sampling updates the island light/dark theme.
pub const WALLPAPER_THEME_SYNC: PCWSTR = w!("Lumi.Wallpaper.ThemeSync");

pub const WALLPAPER_THEME_AUTO: usize = 0;
pub const WALLPAPER_THEME_DARK: usize = 1;
pub const WALLPAPER_THEME_LIGHT: usize = 2;

#[cfg(test)]
mod tests {
    use super::ChatFaceSync;

    #[test]
    fn chat_face_sync_roundtrip() {
        assert_eq!(ChatFaceSync::unpack(0), None);
        let idle = ChatFaceSync::default();
        assert_eq!(ChatFaceSync::unpack(idle.pack()), Some(idle));
        let face = ChatFaceSync {
            expression: Some(42),
            frame: 1,
        };
        assert_eq!(ChatFaceSync::unpack(face.pack()), Some(face));
    }
}
