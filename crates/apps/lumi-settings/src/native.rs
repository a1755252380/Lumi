use std::{cell::RefCell, os::windows::ffi::OsStrExt, path::Path};

use lumi_core::settings_ipc::{
    HOST_CLASS, MAIL_TITLE, OPEN_SALARY_SETTINGS, PREVIEW_REQUEST, PREVIEW_STATE,
    SETTINGS_MESSAGE_CLASS, SETTINGS_MUTEX, SETTINGS_TITLE, UPDATE_DIALOG_MUTEX,
    UPDATE_DIALOG_TITLE,
};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{BOOL, CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, SetLastError, WPARAM},
        System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
        UI::{
            Input::KeyboardAndMouse::ReleaseCapture,
            Shell::ShellExecuteW,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, Result, w},
};

pub const CONFIG_CHANGED: u32 = WM_APP + 1;
pub const AUDIO_CHANGED: u32 = WM_APP + 2;
pub const AUDIO_READY: u32 = WM_APP + 3;
pub const DEVICES_CHANGED: u32 = WM_APP + 4;
pub const QUOTA_READY: u32 = WM_APP + 5;

pub struct Instance(HANDLE);

impl Instance {
    pub fn acquire() -> Result<Option<Self>> {
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let instance = Self(CreateMutexW(None, false, SETTINGS_MUTEX)?);
            Ok((GetLastError() != ERROR_ALREADY_EXISTS).then_some(instance))
        }
    }

    pub fn focus_existing() {
        if let Ok(hwnd) = unsafe { FindWindowW(None, SETTINGS_TITLE) } {
            unsafe {
                let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// 独立更新弹窗的单实例互斥锁，防止同时弹出多个「发现新版本」窗口。
pub struct UpdateDialogInstance(HANDLE);

impl UpdateDialogInstance {
    pub fn acquire() -> Result<Option<Self>> {
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let instance = Self(CreateMutexW(None, false, UPDATE_DIALOG_MUTEX)?);
            Ok((GetLastError() != ERROR_ALREADY_EXISTS).then_some(instance))
        }
    }

    pub fn focus_existing() {
        if let Ok(hwnd) = unsafe { FindWindowW(None, UPDATE_DIALOG_TITLE) } {
            unsafe {
                let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn close_existing() {
        if let Ok(hwnd) = unsafe { FindWindowW(None, UPDATE_DIALOG_TITLE) } {
            let _ = unsafe { PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
    }
}

impl Drop for UpdateDialogInstance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

type MessageHandler = Box<dyn Fn(u32, WPARAM) -> bool>;
thread_local! {
    static HANDLER: RefCell<Option<MessageHandler>> = RefCell::new(None);
}

pub struct MessageHost {
    pub hwnd: HWND,
    pub preview_state: u32,
    pub open_salary: u32,
    preview_request: u32,
}

impl MessageHost {
    pub fn new() -> Result<Self> {
        unsafe {
            let module = GetModuleHandleW(None)?;
            if RegisterClassW(&WNDCLASSW {
                hInstance: module.into(),
                lpszClassName: SETTINGS_MESSAGE_CLASS,
                lpfnWndProc: Some(host_proc),
                ..Default::default()
            }) == 0 {
                return Err(windows::core::Error::from_win32());
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW, SETTINGS_MESSAGE_CLASS, w!("Lumi Settings IPC"), WS_POPUP,
                0, 0, 0, 0, None, None, module, None,
            )?;
            Ok(Self {
                hwnd,
                preview_state: RegisterWindowMessageW(PREVIEW_STATE),
                open_salary: RegisterWindowMessageW(OPEN_SALARY_SETTINGS),
                preview_request: RegisterWindowMessageW(PREVIEW_REQUEST),
            })
        }
    }

    pub fn set_handler(&self, handler: impl Fn(u32, WPARAM) -> bool + 'static) {
        HANDLER.with(|slot| *slot.borrow_mut() = Some(Box::new(handler)));
    }

    pub fn preview(&self, command: usize) -> bool {
        post_to_resident(self.preview_request, command, LPARAM(self.hwnd.0 as isize))
    }
}

impl Drop for MessageHost {
    fn drop(&mut self) {
        HANDLER.with(|slot| { slot.borrow_mut().take(); });
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

unsafe extern "system" fn host_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let handled = HANDLER.with(|slot| slot.try_borrow().ok().is_some_and(|handler| {
        handler.as_ref().is_some_and(|handler| handler(msg, wp))
    }));
    if handled { LRESULT(0) } else { unsafe { DefWindowProcW(hwnd, msg, wp, lp) } }
}

pub fn post(hwnd: usize, msg: u32) {
    let _ = unsafe { PostMessageW(HWND(hwnd as *mut _), msg, WPARAM(0), LPARAM(0)) };
}

fn post_to_resident(message: u32, value: usize, lp: LPARAM) -> bool {
    message != 0 && unsafe {
        FindWindowW(HOST_CLASS, None)
            .and_then(|hwnd| PostMessageW(hwnd, message, WPARAM(value), lp)).is_ok()
    }
}

pub fn animations_enabled() -> bool {
    let mut enabled = BOOL(1);
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION, 0, Some((&mut enabled as *mut BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    result.is_err() || enabled.as_bool()
}

pub fn hwnd(window: &slint::Window) -> Option<HWND> {
    let provider = window.window_handle();
    let raw = provider.window_handle().ok()?.as_raw();
    match raw {
        RawWindowHandle::Win32(handle) => Some(HWND(handle.hwnd.get() as *mut _)),
        _ => None,
    }
}

pub fn is_minimized(window: &slint::Window) -> bool {
    hwnd(window).is_some_and(|h| unsafe { IsIconic(h).as_bool() })
}

pub fn choose_plugin_package(window: &slint::Window) -> Option<std::path::PathBuf> {
    use windows::{
        Win32::UI::Controls::Dialogs::{
            GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
        },
        core::{PWSTR, w},
    };
    let mut path = vec![0u16; 32_768];
    let mut picker = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd(window)?,
        lpstrFilter: w!("Lumi 插件包 (*.zip)\0*.zip\0\0"),
        lpstrFile: PWSTR(path.as_mut_ptr()),
        nMaxFile: path.len() as u32,
        lpstrTitle: w!("选择 Lumi 插件包"),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    unsafe { GetOpenFileNameW(&mut picker) }.as_bool().then(|| {
        use std::os::windows::ffi::OsStringExt;
        let len = path.iter().position(|value| *value == 0).unwrap_or(path.len());
        std::ffi::OsString::from_wide(&path[..len]).into()
    })
}

/// 打开 Windows 原生文件夹选择对话框，用于选择本地插件目录以检测插件版本。
pub fn choose_plugin_directory(window: &slint::Window) -> Option<std::path::PathBuf> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                CoInitializeEx, CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
                IFileOpenDialog, SIGDN_FILESYSPATH,
            },
        },
        core::w,
    };
    let owner = hwnd(window)?;
    unsafe {
        let com_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let selected = (|| -> windows::core::Result<std::path::PathBuf> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(w!("选择本地插件目录"))?;
            dialog.Show(owner)?;
            let item = dialog.GetResult()?;
            let raw_path = item.GetDisplayName(SIGDN_FILESYSPATH)?;
            let result = raw_path.to_string().map(std::path::PathBuf::from);
            CoTaskMemFree(Some(raw_path.0.cast()));
            result.map_err(|_| windows::core::Error::from_win32())
        })()
        .ok();
        if com_init {
            CoUninitialize();
        }
        selected
    }
}

pub fn drag_window(window: &slint::Window) -> bool {
    let Some(hwnd) = hwnd(window) else { return false; };
    unsafe {
        let mut point = POINT::default();
        let _ = GetCursorPos(&mut point);
        let _ = ReleaseCapture();
        let position = (point.x as u16 as u32) | ((point.y as u16 as u32) << 16);
        PostMessageW(hwnd, WM_NCLBUTTONDOWN, WPARAM(HTCAPTION as usize), LPARAM(position as isize)).is_ok()
    }
}

pub fn apply_rounded_corners(window: &slint::Window) {
    use windows::Win32::Graphics::Dwm::{
        DWM_WINDOW_CORNER_PREFERENCE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
        DwmSetWindowAttribute,
    };
    let Some(hwnd) = hwnd(window) else { return; };
    let preference = DWMWCP_ROUND;
    unsafe {
        let _ = DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&preference as *const DWM_WINDOW_CORNER_PREFERENCE).cast(),
            std::mem::size_of::<DWM_WINDOW_CORNER_PREFERENCE>() as u32,
        );
    }
}

pub fn open_url(url: &str) -> bool {
    if !url.starts_with("https://") {
        return false;
    }
    let wide = url.encode_utf16().chain([0]).collect::<Vec<_>>();
    let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL) };
    result.0 as isize > 32
}

pub fn open_path(path: &Path) -> bool {
    let path = path.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let result = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(path.as_ptr()), None, None, SW_SHOWNORMAL) };
    result.0 as isize > 32
}

pub fn pick_markdown_file() -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows::core::PWSTR;

    let filter: Vec<u16> = "Markdown 文档 (*.md)\0*.md\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择定制 Skill 文档 (.md)\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(&file_buf[..len])))
}

pub fn pick_json_file() -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows::core::PWSTR;

    let filter: Vec<u16> = "JSON 配置文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "选择 Google OAuth 桌面客户端 JSON\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 1024];
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        Flags: OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetOpenFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(&file_buf[..len])))
}

pub fn open_inbox() -> std::io::Result<()> {
    open_panel(MAIL_TITLE, "--mail")
}

fn open_panel(title: PCWSTR, argument: &str) -> std::io::Result<()> {
    if let Ok(hwnd) = unsafe { FindWindowW(None, title) } {
        unsafe {
            let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(hwnd);
        }
        return Ok(());
    }

    std::process::Command::new(std::env::current_exe()?)
        .arg(argument)
        .spawn()
        .map(|_| ())
}
