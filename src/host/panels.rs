use std::{cell::Cell, os::windows::io::AsRawHandle, process::Command};

use lumi_core::settings_ipc::{SETTINGS_TITLE, UPDATE_DIALOG_TITLE};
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
            FindWindowW, GetWindowThreadProcessId, IsIconic, PostMessageW, SW_RESTORE, SW_SHOW,
            SetForegroundWindow, ShowWindowAsync, WM_CLOSE,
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
        let processes = [SETTINGS_TITLE, UPDATE_DIALOG_TITLE, crate::modules::mail::TITLE, lumi_core::settings_ipc::CHAT_TITLE].map(|title| unsafe {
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

pub fn open_panel(title: PCWSTR, argument: &str) {
    if let Ok(hwnd) = unsafe { FindWindowW(None, title) } {
        unsafe {
            let _ = ShowWindowAsync(hwnd, if IsIconic(hwnd).as_bool() { SW_RESTORE } else { SW_SHOW });
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    match std::env::current_exe().and_then(|exe| Command::new(exe).arg(argument).spawn()) {
        Ok(child) => {
            let job = PANEL_JOB.get();
            if !job.is_invalid()
                && let Err(error) = unsafe { AssignProcessToJobObject(job, HANDLE(child.as_raw_handle().cast())) }
            {
                eprintln!("Unable to attach panel to the Lumi process job: {error}");
            }
        }
        Err(error) => eprintln!("Unable to launch Lumi {argument}: {error}"),
    }
}
