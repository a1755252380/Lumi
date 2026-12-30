use lumi_core::config::AppConfig;
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, POINT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, Result, w},
};

pub const TRAY_EVENT: u32 = WM_APP + 10;
pub const RELOAD: usize = 1;
pub const OPEN_DIRECTORY: usize = 2;
pub const TOGGLE_WINDOWS: usize = 3;
pub const EXIT: usize = 4;
pub const OPEN_SETTINGS: usize = 5;
pub const TOGGLE_ISLAND: usize = 6;
pub const TOGGLE_DOCK: usize = 7;
pub const TOGGLE_TASKBAR: usize = 8;
pub const TOGGLE_VISUALIZER: usize = 9;
pub const TOGGLE_DEVICES: usize = 10;
pub const TOGGLE_CAPTURE_PRIVACY: usize = 12;
pub const TOGGLE_AUTOSTART: usize = 13;
pub const TOGGLE_LYRICS: usize = 14;
pub const OPEN_MAIL: usize = 16;
pub const CHECK_UPDATE: usize = 17;

pub struct Tray(NOTIFYICONDATAW);

pub fn app_icon(module: HINSTANCE) -> Result<HICON> {
    resource_icon(module, 1).or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })
}

fn resource_icon(module: HINSTANCE, id: u16) -> Result<HICON> {
    // LoadIconW returns shared handles owned by the system.
    unsafe { LoadIconW(module, PCWSTR(usize::from(id) as *const u16)) }
}

fn tray_icon(light_taskbar: bool) -> Result<HICON> {
    let module = unsafe { GetModuleHandleW(None)? }.into();
    resource_icon(module, if light_taskbar { 3 } else { 2 }).or_else(|_| app_icon(module))
}

impl Tray {
    pub fn new(hwnd: HWND, light_taskbar: bool) -> Result<Self> {
        let icon = tray_icon(light_taskbar)?;
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_EVENT,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, value) in data.szTip.iter_mut().zip("Lumi 微光".encode_utf16()) {
            *slot = value;
        }
        let tray = Self(data);
        if let Err(error) = tray.register() {
            eprintln!("Lumi: tray icon registration deferred until TaskbarCreated: {error}");
        }
        Ok(tray)
    }

    pub fn register(&self) -> Result<()> {
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &self.0) }.as_bool() {
            return Err(Error::from_win32());
        }
        Ok(())
    }

    pub fn update_theme(&mut self, light_taskbar: bool) -> Result<()> {
        self.0.hIcon = tray_icon(light_taskbar)?;
        Self::modify(&NOTIFYICONDATAW {
            uFlags: NIF_ICON,
            ..self.0
        })
    }

    pub fn show_toast(&self, title: &str, detail: &str) -> Result<()> {
        Self::notify_host(self.0.hWnd, title, detail)
    }

    /// 复用宿主已注册的托盘图标，无需创建新的图标或接管其销毁。
    pub(crate) fn notify_host(hwnd: HWND, title: &str, detail: &str) -> Result<()> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_INFO,
            dwInfoFlags: NIIF_INFO | NIIF_NOSOUND,
            ..Default::default()
        };
        for (slot, unit) in data.szInfoTitle.iter_mut().zip(title.encode_utf16()) {
            *slot = unit;
        }
        for (slot, unit) in data.szInfo.iter_mut().zip(detail.encode_utf16()) {
            *slot = unit;
        }
        Self::modify(&data)
    }

    fn modify(data: &NOTIFYICONDATAW) -> Result<()> {
        if !unsafe { Shell_NotifyIconW(NIM_MODIFY, data) }.as_bool() {
            return Err(Error::from_win32());
        }
        Ok(())
    }

    pub fn menu(
        &self,
        windows_visible: bool,
        config: &AppConfig,
        available_update: Option<&str>,
    ) -> Result<usize> {
        struct Menu(HMENU);
        impl Drop for Menu {
            fn drop(&mut self) {
                let _ = unsafe { DestroyMenu(self.0) };
            }
        }
        let checked = |on: bool| {
            if on {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING | MF_UNCHECKED
            }
        };
        unsafe {
            let menu = Menu(CreatePopupMenu()?);
            AppendMenuW(menu.0, MF_STRING, OPEN_SETTINGS, w!("打开设置…"))?;
            AppendMenuW(menu.0, MF_STRING, OPEN_MAIL, w!("收件箱…"))?;
            let update_label: Vec<u16> = match available_update {
                Some(version) => format!("发现新版本 v{version} · 立即更新…"),
                None => "检查更新…".to_owned(),
            }
            .encode_utf16()
            .chain([0])
            .collect();
            AppendMenuW(menu.0, MF_STRING, CHECK_UPDATE, PCWSTR(update_label.as_ptr()))?;
            AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu.0, checked(config.island.enabled), TOGGLE_ISLAND, w!("灵动抬头岛"))?;
            AppendMenuW(menu.0, checked(config.dock.enabled), TOGGLE_DOCK, w!("桌面 Dock 栏"))?;
            AppendMenuW(menu.0, checked(config.taskbar.enabled), TOGGLE_TASKBAR, w!("透明任务栏"))?;
            AppendMenuW(menu.0, checked(config.visualizer.enabled), TOGGLE_VISUALIZER, w!("音乐频谱"))?;
            AppendMenuW(menu.0, checked(config.lyrics.enabled), TOGGLE_LYRICS, w!("桌面歌词"))?;
            AppendMenuW(menu.0, checked(config.devices.enabled), TOGGLE_DEVICES, w!("无线外设电量"))?;
            AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            AppendMenuW(
                menu.0,
                checked(config.general.exclude_from_capture),
                TOGGLE_CAPTURE_PRIVACY,
                w!("截图/录屏隐身"),
            )?;
            AppendMenuW(
                menu.0,
                checked(config.general.autostart),
                TOGGLE_AUTOSTART,
                w!("开机自启"),
            )?;
            AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu.0, MF_STRING, RELOAD, w!("重新加载配置"))?;
            AppendMenuW(menu.0, MF_STRING, OPEN_DIRECTORY, w!("打开配置目录"))?;
            AppendMenuW(
                menu.0,
                MF_STRING,
                TOGGLE_WINDOWS,
                if windows_visible {
                    w!("隐藏浮窗")
                } else {
                    w!("显示浮窗")
                },
            )?;
            AppendMenuW(menu.0, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu.0, MF_STRING, EXIT, w!("退出"))?;
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            let _ = SetForegroundWindow(self.0.hWnd);
            let command = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                0,
                self.0.hWnd,
                None,
            );
            let _ = PostMessageW(self.0.hWnd, WM_NULL, WPARAM(0), LPARAM(0));
            Ok(command.0 as usize)
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.0) };
    }
}
