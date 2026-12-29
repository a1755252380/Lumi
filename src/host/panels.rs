use std::{cell::Cell, os::windows::io::AsRawHandle, path::PathBuf, process::Command};

use lumi_core::settings_ipc::{
    OPEN_SALARY_SETTINGS, OPEN_WIDGET_PANEL, SETTINGS_MESSAGE_CLASS, SETTINGS_TITLE,
    UPDATE_DIALOG_TITLE, WIDGET_PANEL_MESSAGE_CLASS, WIDGET_PANEL_TITLE,
};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, LPARAM, WPARAM},
        System::{
            JobObjects::{
                AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
                JobObjectExtendedLimitInformation, SetInformationJobObject,
            },
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::{
            FindWindowW, GetWindowThreadProcessId, IsIconic, PostMessageW, RegisterWindowMessageW,
            SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindowAsync, WM_CLOSE,
        },
    },
    core::PCWSTR,
};

thread_local! {
    static PANEL_JOB: Cell<HANDLE> = const { Cell::new(HANDLE(std::ptr::null_mut())) };
}

pub struct PanelWindows(HANDLE);

impl PanelWindows {
    pub fn new() -> Self {
        let job = unsafe {
            CreateJobObjectW(None, None).and_then(|job| {
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                // 允许更新器子进程通过 CREATE_BREAKAWAY_FROM_JOB 脱离宿主 Job，
                // 避免静默更新关闭主程序时误杀正在覆盖文件的安装进程。
                limits.BasicLimitInformation.LimitFlags =
                    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
                if let Err(error) = SetInformationJobObject(
                    job, JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    std::mem::size_of_val(&limits) as u32,
                ) {
                    let _ = CloseHandle(job);
                    return Err(error);
                }
                Ok(job)
            })
        }.unwrap_or_else(|error| {
            eprintln!("Unable to create panel process job: {error}");
            HANDLE::default()
        });
        PANEL_JOB.set(job);
        Self(job)
    }
}

impl Drop for PanelWindows {
    fn drop(&mut self) {
        let processes = [
            SETTINGS_TITLE,
            UPDATE_DIALOG_TITLE,
            WIDGET_PANEL_TITLE,
            crate::modules::mail::TITLE,
            lumi_core::settings_ipc::CHAT_TITLE,
        ]
        .map(|title| unsafe {
            let hwnd = FindWindowW(None, title).ok()?;
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            let process = OpenProcess(PROCESS_SYNCHRONIZE, false, pid).ok();
            let _ = PostMessageW(hwnd, WM_CLOSE, WPARAM(0), LPARAM(0));
            process
        });
        for process in processes.into_iter().flatten() {
            unsafe {
                WaitForSingleObject(process, 850);
                let _ = CloseHandle(process);
            }
        }
        PANEL_JOB.set(HANDLE::default());
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

fn is_settings_panel_arg(argument: &str) -> bool {
    matches!(
        argument,
        "--settings"
            | "--settings-salary"
            | "--settings-update"
            | "--update-dialog"
            | "--chat"
            | "--chat-island"
    )
}

/// 解析与当前主程序同目录的独立 `lumi-settings.exe` 路径。
pub fn settings_exe() -> std::io::Result<PathBuf> {
    let candidate = std::env::current_exe()?.with_file_name("lumi-settings.exe");
    if candidate.is_file() {
        Ok(candidate)
    } else {
        Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("未找到同目录的 {}，请确认已同时编译 lumi-settings", candidate.display()),
        ))
    }
}

/// 兼容通过旧命令行参数直接拉起 `lumi.exe --settings / --chat / --update-dialog` 的调用方。
pub fn forward_to_settings_exe() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match settings_exe().and_then(|exe| Command::new(exe).args(&args).spawn()) {
        Ok(_) => {}
        Err(error) => eprintln!("Unable to forward arguments to lumi-settings.exe: {error}"),
    }
}

/// 若设置中心进程已运行，直接向其消息窗口投递跳转至“碎银几两”页面的 IPC 消息。
pub fn request_salary_page() -> bool {
    unsafe {
        let message = RegisterWindowMessageW(OPEN_SALARY_SETTINGS);
        message != 0
            && FindWindowW(SETTINGS_MESSAGE_CLASS, None)
                .and_then(|hwnd| PostMessageW(hwnd, message, WPARAM(0), LPARAM(0)))
                .is_ok()
    }
}

/// 打开或聚焦指定桌面组件的独立轻量属性浮窗（不最小化其他窗口、不进入全屏编辑模式）。
pub fn open_widget_panel(index: usize, anchor_x: i32, anchor_y: i32) {
    let packed = ((anchor_x.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16) as usize)
        | (((anchor_y.clamp(i16::MIN as i32, i16::MAX as i32) as i16 as u16) as usize) << 16);
    unsafe {
        let message = RegisterWindowMessageW(OPEN_WIDGET_PANEL);
        if message != 0
            && let Ok(hwnd) = FindWindowW(WIDGET_PANEL_MESSAGE_CLASS, None)
            && PostMessageW(hwnd, message, WPARAM(index), LPARAM(packed as isize)).is_ok()
        {
            if let Ok(win) = FindWindowW(None, WIDGET_PANEL_TITLE) {
                let _ = ShowWindowAsync(win, if IsIconic(win).as_bool() { SW_RESTORE } else { SW_SHOW });
                let _ = SetForegroundWindow(win);
            }
            return;
        }
    }
    match settings_exe().and_then(|exe| {
        Command::new(exe)
            .arg("--widget-panel")
            .arg(index.to_string())
            .arg(anchor_x.to_string())
            .arg(anchor_y.to_string())
            .spawn()
    }) {
        Ok(child) => {
            let job = PANEL_JOB.get();
            if !job.is_invalid()
                && let Err(error) = unsafe {
                    AssignProcessToJobObject(job, HANDLE(child.as_raw_handle().cast()))
                }
            {
                eprintln!("Unable to attach widget panel to the Lumi process job: {error}");
            }
        }
        Err(error) => eprintln!("Unable to launch Lumi widget panel: {error}"),
    }
}

pub fn open_panel(title: PCWSTR, argument: &str) {
    if let Ok(hwnd) = unsafe { FindWindowW(None, title) } {
        unsafe {
            let _ = ShowWindowAsync(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Err(error) = spawn_panel(argument) {
        eprintln!("Unable to launch Lumi {argument}: {error}");
    }
}

pub(super) fn spawn_panel(argument: &str) -> std::io::Result<std::process::Child> {
    let exe = if argument == "--welcome" || is_settings_panel_arg(argument) {
        settings_exe()
    } else {
        std::env::current_exe()
    };
    let child = Command::new(exe?).arg(argument).spawn()?;
    let job = PANEL_JOB.get();
    if !job.is_invalid()
        && let Err(error) = unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle().cast())) }
    {
        eprintln!("Unable to attach panel to the Lumi process job: {error}");
    }
    Ok(child)
}
