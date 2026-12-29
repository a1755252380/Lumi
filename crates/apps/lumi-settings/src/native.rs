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
    pub chat_face: u32,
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
                // 多个隔离窗口测试运行在同一进程，复用该进程已注册的消息类。
                let error = windows::core::Error::from_win32();
                if !cfg!(test) || error.code() != windows::Win32::Foundation::ERROR_CLASS_ALREADY_EXISTS.to_hresult() {
                    return Err(error);
                }
            }
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW, SETTINGS_MESSAGE_CLASS, w!("Lumi Settings IPC"), WS_POPUP,
                0, 0, 0, 0, None, None, module, None,
            )?;
            Ok(Self {
                hwnd,
                preview_state: RegisterWindowMessageW(PREVIEW_STATE),
                chat_face: RegisterWindowMessageW(lumi_core::settings_ipc::CHAT_FACE),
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

pub(crate) fn request_chat_face() {
    let msg = unsafe { RegisterWindowMessageW(lumi_core::settings_ipc::CHAT_FACE) };
    post_to_resident(msg, 0, LPARAM(0));
}

fn post_to_resident(message: u32, value: usize, lp: LPARAM) -> bool {
    message != 0 && unsafe {
        FindWindowW(HOST_CLASS, None)
            .and_then(|hwnd| PostMessageW(hwnd, message, WPARAM(value), lp)).is_ok()
    }
}

pub fn taskbar_status(recheck: bool) -> slint::SharedString {
    use lumi_core::settings_ipc::*;
    // SAFETY: 只读宿主发布的状态值。复查请求不包含指针，也不等待宿主响应。
    unsafe {
        let Ok(host) = FindWindowW(HOST_CLASS, None) else { return "".into() };
        if recheck && PostMessageW(host, TASKBAR_RECHECK, WPARAM(1), LPARAM(0)).is_err() {
            return "无法请求宿主重新检测，请稍后重试。".into();
        }
        if recheck { return "正在重新检测任务栏…".into(); }
        match GetPropW(host, TASKBAR_STATUS).0 as usize {
            TASKBAR_CHECKING => "正在检查 Windows 原生任务栏，暂未应用美化。",
            TASKBAR_REPLACED => "当前使用非 Windows 原生任务栏，已暂停美化。恢复原生任务栏后将自动重试。",
            TASKBAR_UNKNOWN => "无法确认 Windows 原生任务栏，已暂停美化并保留设置。请在资源管理器就绪后重新检测。",
            TASKBAR_ENHANCED => "检测到任务栏增强工具。若出现样式冲突，可关闭微光的任务栏美化。",
            _ => "",
        }.into()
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

/// 打开 Windows 原生文件夹选择对话框。
pub fn choose_directory(
    window: &slint::Window,
    title: &str,
    initial: Option<&Path>,
) -> Option<std::path::PathBuf> {
    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance,
                CoInitializeEx, CoTaskMemFree, CoUninitialize,
            },
            UI::Shell::{
                FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
                IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, SIGDN_FILESYSPATH,
            },
        },
        core::HSTRING,
    };
    let owner = hwnd(window)?;
    unsafe {
        let com_init = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let selected = (|| -> windows::core::Result<std::path::PathBuf> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_PATHMUSTEXIST | FOS_FORCEFILESYSTEM)?;
            dialog.SetTitle(&HSTRING::from(title))?;
            if let Some(dir) = initial.filter(|p| p.is_dir()) {
                let item: windows::core::Result<IShellItem> =
                    SHCreateItemFromParsingName(&HSTRING::from(dir.as_os_str()), None, );
                if let Ok(folder) = item {
                    let _ = dialog.SetFolder(&folder);
                }
            }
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

/// 打开 Windows 原生文件夹选择对话框，用于选择本地插件目录以检测插件版本。
pub fn choose_plugin_directory(window: &slint::Window) -> Option<std::path::PathBuf> {
    choose_directory(window, "选择本地插件目录", None)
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

pub fn set_topmost(window: &slint::Window, topmost: bool) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{
        HWND_NOTOPMOST, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    };
    let Some(hwnd) = hwnd(window) else {
        return false;
    };
    let insert_after = if topmost { HWND_TOPMOST } else { HWND_NOTOPMOST };
    unsafe {
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        )
        .is_ok()
    }
}

pub fn minimize_window(window: &slint::Window) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SW_MINIMIZE, ShowWindow};
    let Some(hwnd) = hwnd(window) else {
        return false;
    };
    unsafe {
        let _ = ShowWindow(hwnd, SW_MINIMIZE);
    }
    true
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

pub fn pick_json_file() -> Option<std::path::PathBuf> {
    pick_json_named("选择 Google OAuth 桌面客户端 JSON")
}
pub fn pick_json_named(caption: &str) -> Option<std::path::PathBuf> {
    pick_data_file(caption, "JSON 配置文件 (*.json)\0*.json\0所有文件 (*.*)\0*.*\0\0")
}

pub fn pick_chat_file() -> Option<std::path::PathBuf> {
    pick_data_file("导入微信聊天记录", "聊天记录 (*.txt)\0*.txt\0\0")
}

pub fn pick_theme_bundle_file() -> Option<std::path::PathBuf> {
    pick_data_file(
        "导入 Lumi 桌面方案",
        "Lumi 桌面方案 (*.lumitheme;*.json)\0*.lumitheme;*.json\0\0",
    )
}

pub fn pick_chat_avatar() -> Option<std::path::PathBuf> {
    pick_data_file("选择聊天头像", "头像图片\0*.png;*.jpg;*.jpeg;*.webp;*.bmp\0\0")
}

pub fn pick_background_image_file() -> Option<std::path::PathBuf> {
    pick_data_file(
        "选择设置中心背景照片",
        "图片文件 (*.png;*.jpg;*.jpeg;*.webp;*.bmp)\0*.png;*.jpg;*.jpeg;*.webp;*.bmp\0所有文件 (*.*)\0*.*\0\0",
    )
}

pub fn save_theme_bundle_file() -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows::core::PWSTR;

    let filter: Vec<u16> = "Lumi 桌面方案 (*.lumitheme)\0*.lumitheme\0JSON (*.json)\0*.json\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = "导出当前桌面美学方案".encode_utf16().chain([0]).collect();
    let def_ext: Vec<u16> = "lumitheme".encode_utf16().chain([0]).collect();
    let mut file_buf = vec![0u16; 1024];
    for (dst, src) in file_buf
        .iter_mut()
        .zip("my-lumi-theme.lumitheme".encode_utf16())
    {
        *dst = src;
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file_buf.as_mut_ptr()),
        nMaxFile: file_buf.len() as u32,
        lpstrTitle: PCWSTR(title.as_ptr()),
        lpstrDefExt: PCWSTR(def_ext.as_ptr()),
        Flags: OFN_PATHMUSTEXIST | OFN_OVERWRITEPROMPT | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    let ok = unsafe { GetSaveFileNameW(&mut ofn) }.as_bool();
    if !ok {
        return None;
    }
    let len = file_buf.iter().position(|&c| c == 0).unwrap_or(file_buf.len());
    if len == 0 {
        return None;
    }
    Some(std::path::PathBuf::from(OsString::from_wide(&file_buf[..len])))
}

fn pick_data_file(caption: &str, filter: &str) -> Option<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    use windows::core::PWSTR;

    let filter: Vec<u16> = filter
        .encode_utf16()
        .collect();
    let title: Vec<u16> = caption.encode_utf16().chain([0]).collect();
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

pub fn open_chat() -> std::io::Result<()> {
    use lumi_core::settings_ipc::{CHAT_OPEN, CHAT_TITLE};
    // 常驻宿主负责子进程归属。单独启动设置中心时沿用收件箱的打开方式。
    unsafe {
        if let Ok(host) = FindWindowW(HOST_CLASS, None) {
            let msg = RegisterWindowMessageW(CHAT_OPEN);
            if msg == 0 || PostMessageW(host, msg, WPARAM(0), LPARAM(0)).is_err() {
                return Err(std::io::Error::last_os_error());
            }
            return Ok(());
        }
    }
    open_panel(std::env::current_exe()?, CHAT_TITLE, "--chat")
}

pub fn open_inbox() -> std::io::Result<()> {
    // 邮箱收件箱仍由主程序 lumi.exe 提供，优先查找同目录的 lumi.exe。
    let host_exe = sibling_exe("lumi.exe")?;
    open_panel(host_exe, MAIL_TITLE, "--mail")
}

fn sibling_exe(file_name: &str) -> std::io::Result<std::path::PathBuf> {
    let current = std::env::current_exe()?;
    let candidate = current.with_file_name(file_name);
    Ok(if candidate.is_file() { candidate } else { current })
}

fn open_panel(exe: std::path::PathBuf, title: PCWSTR, argument: &str) -> std::io::Result<()> {
    if let Ok(hwnd) = unsafe { FindWindowW(None, title) } {
        unsafe {
            let _ = ShowWindow(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(hwnd);
        }
        return Ok(());
    }

    std::process::Command::new(exe)
        .arg(argument)
        .spawn()
        .map(|_| ())
}
