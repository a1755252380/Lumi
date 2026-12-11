use std::{
    thread,
    time::{Duration, Instant},
};

use lumi_core::settings_ipc::HOST_CLASS;
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, LPARAM,
            SetLastError, WPARAM,
        },
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::{FindWindowW, PostMessageW, RegisterWindowMessageW},
    },
    core::{PCWSTR, Result as WinResult},
};

use super::window::ACTIVATE_MESSAGE;

pub struct Instance(HANDLE);

impl Instance {
    pub fn acquire(name: PCWSTR) -> WinResult<Option<Self>> {
        unsafe {
            SetLastError(ERROR_SUCCESS);
            let instance = Self(CreateMutexW(None, false, name)?);
            let exists = GetLastError() == ERROR_ALREADY_EXISTS;
            Ok((!exists).then_some(instance))
        }
    }

    pub fn notify_existing() {
        let message = unsafe { RegisterWindowMessageW(ACTIVATE_MESSAGE) };
        if message == 0 {
            return;
        }
        // A simultaneous launch can observe the mutex before the host window exists.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Ok(host) = unsafe { FindWindowW(HOST_CLASS, None) }
                && unsafe { PostMessageW(host, message, WPARAM(0), LPARAM(0)) }.is_ok()
            {
                return;
            }
            if Instant::now() >= deadline {
                return;
            }
            thread::sleep(Duration::from_millis(25));
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
