use std::{
    io,
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            JobObjects::{
                CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
                SetInformationJobObject,
            },
            Threading::{
                CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
                EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
                InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken,
                PROC_THREAD_ATTRIBUTE_JOB_LIST, PROCESS_INFORMATION, STARTUPINFOEXW, STARTUPINFOW,
                UpdateProcThreadAttribute, WaitForSingleObject,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

pub(crate) struct Child {
    job: Option<OwnedHandle>,
    process: OwnedHandle,
    pub pid: u32,
}

struct Attributes {
    list: LPPROC_THREAD_ATTRIBUTE_LIST,
    _storage: Vec<usize>,
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.list) };
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

impl Child {
    pub fn spawn(exe: &Path, pipe: &str, login: bool) -> io::Result<Self> {
        if elevated().map_err(io::Error::other)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "run Lumi without elevation to start development plugins",
            ));
        }
        Self::create(exe, pipe, login).map_err(io::Error::other)
    }

    fn create(exe: &Path, pipe: &str, login: bool) -> windows::core::Result<Self> {
        let job =
            unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0) };
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        unsafe {
            SetInformationJobObject(
                raw(&job),
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limits) as u32,
            )?;
        }
        let jobs = [raw(&job)];
        let mut size = 0;
        let _ = unsafe {
            InitializeProcThreadAttributeList(
                LPPROC_THREAD_ATTRIBUTE_LIST::default(),
                1,
                0,
                &mut size,
            )
        };
        let mut storage = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(storage.as_mut_ptr().cast());
        unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size)? };
        let attributes = Attributes {
            list,
            _storage: storage,
        };
        // Assign the job before the first instruction in the plugin can run.
        unsafe {
            UpdateProcThreadAttribute(
                attributes.list,
                0,
                PROC_THREAD_ATTRIBUTE_JOB_LIST as usize,
                Some(jobs.as_ptr().cast()),
                size_of_val(&jobs),
                None,
                None,
            )?;
        }
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let application: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
        let directory: Vec<_> = exe
            .parent()
            .unwrap_or(exe)
            .as_os_str()
            .encode_wide()
            .chain([0])
            .collect();
        let args = format!(
            "\" --aether-pipe={pipe} --aether-host-pid={}{}",
            std::process::id(), if login { " --boot-splash" } else { "" }
        );
        let mut command: Vec<_> = [b'"' as u16]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain(args.encode_utf16())
            .chain([0])
            .collect();
        let environment = lumi_core::proxy::child_environment(std::env::vars_os());
        let mut process = PROCESS_INFORMATION::default();
        unsafe {
            CreateProcessW(
                PCWSTR(application.as_ptr()),
                PWSTR(command.as_mut_ptr()),
                None,
                None,
                false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
                Some(environment.as_ptr().cast()),
                PCWSTR(directory.as_ptr()),
                &startup.StartupInfo,
                &mut process,
            )?;
            let _thread = OwnedHandle::from_raw_handle(process.hThread.0);
            Ok(Self {
                job: Some(job),
                process: OwnedHandle::from_raw_handle(process.hProcess.0),
                pid: process.dwProcessId,
            })
        }
    }

    pub fn wait(&self, timeout: Duration) -> bool {
        (unsafe { WaitForSingleObject(raw(&self.process), timeout.as_millis() as u32) })
            == WAIT_OBJECT_0
    }

    /// 返回已退出子进程的退出码；仍在运行或查询失败时返回 `None`。
    pub fn exit_code(&self) -> Option<u32> {
        if !self.wait(Duration::ZERO) {
            return None;
        }
        let mut code = 0u32;
        unsafe { GetExitCodeProcess(raw(&self.process), &mut code).ok()? };
        Some(code)
    }

    pub fn terminate(&mut self) -> bool {
        self.job = None;
        self.wait(Duration::from_secs(1))
    }
}

fn elevated() -> windows::core::Result<bool> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)? };
    let token = unsafe { OwnedHandle::from_raw_handle(token.0) };
    let mut elevation = TOKEN_ELEVATION::default();
    let mut bytes = 0;
    unsafe {
        GetTokenInformation(
            raw(&token),
            TokenElevation,
            Some((&mut elevation as *mut TOKEN_ELEVATION).cast()),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut bytes,
        )?;
    }
    Ok(elevation.TokenIsElevated != 0)
}
