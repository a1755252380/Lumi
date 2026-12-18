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
/// Window class of the visible settings window in the settings subprocess.
pub const SETTINGS_CLASS: PCWSTR = w!("Lumi.Settings");
/// Title of the Slint top-level settings window.
pub const SETTINGS_TITLE: PCWSTR = w!("Lumi 设置中心");
pub const SETTINGS_MESSAGE_CLASS: PCWSTR = w!("Lumi.Settings.Host");
pub const OPEN_SALARY_SETTINGS: PCWSTR = w!("Lumi.Settings.OpenSalary");
/// 仅传递打开窗口的意图，消息参数不携带任何会话数据。
pub const CHAT_OPEN: PCWSTR = w!("Lumi.Companion.Open");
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
