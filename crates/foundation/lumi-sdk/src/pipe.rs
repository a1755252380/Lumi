use std::{
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{
            ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL, LocalFree, WAIT_TIMEOUT,
        },
        Security::{
            Authorization::{
                ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            },
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_GROUPS,
            TOKEN_QUERY, TokenLogonSid,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, FILE_READ_ATTRIBUTES,
            FILE_READ_DATA, FILE_SHARE_MODE, FILE_WRITE_DATA, OPEN_EXISTING, PIPE_ACCESS_DUPLEX,
            ReadFile, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT, SYNCHRONIZE, WriteFile,
        },
        System::{
            IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED},
            Pipes::{
                ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe,
                GetNamedPipeClientProcessId, GetNamedPipeServerProcessId, PIPE_READMODE_BYTE,
                PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
            },
            Threading::{
                CreateEventW, GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
            },
        },
    },
    core::{PCWSTR, PWSTR},
};

use crate::{MAX_FRAME, invalid, rpc::Message};

pub struct Pipe {
    file: OwnedHandle,
    event: OwnedHandle,
    buffered: Vec<u8>,
}

const CLIENT_ACCESS: u32 =
    FILE_READ_DATA.0 | FILE_WRITE_DATA.0 | FILE_READ_ATTRIBUTES.0 | SYNCHRONIZE.0;

fn owned(handle: HANDLE) -> OwnedHandle {
    // All callers transfer a valid Win32 handle with CloseHandle ownership.
    unsafe { OwnedHandle::from_raw_handle(handle.0) }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn pipe_name(name: &str) -> io::Result<Vec<u16>> {
    let suffix = name
        .strip_prefix(r"\\.\pipe\")
        .ok_or_else(|| invalid("expected a local pipe"))?;
    if suffix.is_empty()
        || suffix.len() > 200
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(invalid("invalid pipe name"));
    }
    Ok(wide(name))
}

fn logon_sid(process: HANDLE) -> windows::core::Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token)? };
    let token = owned(token);
    let mut bytes = 0;
    let _ = unsafe { GetTokenInformation(raw(&token), TokenLogonSid, None, 0, &mut bytes) };
    let mut data = vec![0usize; bytes.div_ceil(size_of::<usize>() as u32) as usize];
    unsafe {
        GetTokenInformation(
            raw(&token),
            TokenLogonSid,
            Some(data.as_mut_ptr().cast()),
            bytes,
            &mut bytes,
        )?;
        let groups = &*data.as_ptr().cast::<TOKEN_GROUPS>();
        if groups.GroupCount != 1 {
            return Err(windows::core::Error::from_hresult(windows::core::HRESULT(
                0x8007000d_u32 as i32,
            )));
        }
        let mut sid = PWSTR::null();
        ConvertSidToStringSidW(groups.Groups[0].Sid, &mut sid)?;
        let result = sid.to_string();
        let _ = LocalFree(HLOCAL(sid.0.cast()));
        Ok(result?)
    }
}

pub fn management_name() -> io::Result<String> {
    let sid = logon_sid(unsafe { GetCurrentProcess() }).map_err(io::Error::other)?;
    Ok(format!(r"\\.\pipe\lumi-extensions-{sid}"))
}

// 只比较已解析的真实路径，避免同名程序或指向安装目录外的链接通过校验。
fn management_images_match(local: &Path, peer: &Path) -> bool {
    if local == peer {
        return true;
    }
    if local.parent() != peer.parent() {
        return false;
    }
    let name = |path: &Path, expected: &str| {
        path.file_name()
            .is_some_and(|value| value.eq_ignore_ascii_case(expected))
    };
    (name(local, "lumi.exe") && name(peer, "lumi-settings.exe"))
        || (name(local, "lumi-settings.exe") && name(peer, "lumi.exe"))
}

/// 管理管道两端都校验登录会话和程序路径，兼容原来的单程序启动方式。
pub fn verify_management_peer(pid: u32) -> io::Result<()> {
    let process = owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }
            .map_err(io::Error::other)?,
    );
    if logon_sid(raw(&process)).map_err(io::Error::other)?
        != logon_sid(unsafe { GetCurrentProcess() }).map_err(io::Error::other)?
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    let mut path = vec![0; 32_768];
    let mut length = path.len() as u32;
    unsafe {
        QueryFullProcessImageNameW(
            raw(&process),
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )
    }
    .map_err(io::Error::other)?;
    let peer = PathBuf::from(std::ffi::OsString::from_wide(&path[..length as usize]));
    if !management_images_match(
        &std::env::current_exe()?.canonicalize()?,
        &peer.canonicalize()?,
    ) {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(())
}

#[test]
fn management_images_require_matching_installation_and_roles() {
    let host = Path::new(r"C:\Lumi\Lumi.exe");
    let settings = Path::new(r"C:\Lumi\lumi-settings.exe");
    assert!(management_images_match(host, settings));
    assert!(management_images_match(settings, host));
    assert!(management_images_match(host, host));
    for other in [
        Path::new(r"C:\Other\lumi-settings.exe"),
        Path::new(r"C:\Other\Lumi.exe"),
        Path::new(r"C:\Lumi\plugin.exe"),
    ] {
        assert!(!management_images_match(host, other));
        assert!(!management_images_match(other, settings));
    }
}

impl Pipe {
    fn new(handle: HANDLE) -> io::Result<Self> {
        let file = owned(handle);
        let event =
            unsafe { CreateEventW(None, true, false, PCWSTR::null()) }.map_err(io::Error::other)?;
        Ok(Self {
            file,
            event: owned(event),
            buffered: Vec::new(),
        })
    }

    pub fn listen(name: &str) -> io::Result<Self> {
        let name = pipe_name(name)?;
        let sid = logon_sid(unsafe { GetCurrentProcess() }).map_err(io::Error::other)?;
        // FILE_READ_ATTRIBUTES permits the client to query the server PID.
        let sddl = wide(&format!("D:P(A;;0x{CLIENT_ACCESS:08x};;;{sid})"));
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                PCWSTR(sddl.as_ptr()),
                1,
                &mut descriptor,
                None,
            )
            .map_err(io::Error::other)?;
        }
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        };
        let handle = unsafe {
            CreateNamedPipeW(
                PCWSTR(name.as_ptr()),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                4096,
                4096,
                0,
                Some(&attributes),
            )
        };
        let result = if handle.is_invalid() {
            Err(io::Error::last_os_error())
        } else {
            Self::new(handle)
        };
        unsafe {
            let _ = LocalFree(HLOCAL(descriptor.0));
        }
        result
    }

    pub fn open(name: &str, expected_server: Option<u32>) -> io::Result<Self> {
        let name = pipe_name(name)?;
        let handle = unsafe {
            CreateFileW(
                PCWSTR(name.as_ptr()),
                CLIENT_ACCESS,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                None,
            )
        }
        .map_err(io::Error::other)?;
        let pipe = Self::new(handle)?;
        let mut pid = 0;
        unsafe { GetNamedPipeServerProcessId(raw(&pipe.file), &mut pid) }
            .map_err(io::Error::other)?;
        if let Some(expected) = expected_server {
            if pid != expected {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
        } else {
            verify_management_peer(pid)?;
        }
        Ok(pipe)
    }

    pub fn accept(&mut self, timeout: Duration) -> io::Result<u32> {
        let mut op = self.operation();
        let handle = raw(&self.file);
        let result = unsafe { ConnectNamedPipe(handle, Some(&mut op)) };
        if !matches!(&result, Err(error) if error.code() == ERROR_PIPE_CONNECTED.to_hresult()) {
            self.complete(&op, result, timeout)?;
        }
        let mut pid = 0;
        unsafe { GetNamedPipeClientProcessId(handle, &mut pid) }.map_err(io::Error::other)?;
        Ok(pid)
    }

    pub fn disconnect(&mut self) {
        self.buffered.clear();
        unsafe {
            let _ = DisconnectNamedPipe(raw(&self.file));
        }
    }

    pub fn receive(&mut self, timeout: Duration) -> io::Result<Message> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(end) = self.buffered.iter().position(|&b| b == b'\n') {
                let line: Vec<_> = self.buffered.drain(..=end).collect();
                return Message::decode(&line[..end]);
            }
            if self.buffered.len() > MAX_FRAME {
                return Err(invalid("RPC frame exceeds 64 KiB"));
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let mut chunk = [0u8; 4096];
            let mut op = self.operation();
            let started =
                unsafe { ReadFile(raw(&self.file), Some(&mut chunk), None, Some(&mut op)) };
            let read = self.complete(&op, started, remaining)?;
            if read == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.buffered.extend_from_slice(&chunk[..read as usize]);
        }
    }

    pub fn send(&mut self, message: &Message, timeout: Duration) -> io::Result<()> {
        let bytes = message.encode()?;
        let deadline = Instant::now() + timeout;
        let mut remaining = bytes.as_slice();
        while !remaining.is_empty() {
            let budget = deadline.saturating_duration_since(Instant::now());
            if budget.is_zero() {
                return Err(io::ErrorKind::TimedOut.into());
            }
            let mut op = self.operation();
            let started =
                unsafe { WriteFile(raw(&self.file), Some(remaining), None, Some(&mut op)) };
            let written = self.complete(&op, started, budget)?;
            if written == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            remaining = &remaining[written as usize..];
        }
        Ok(())
    }

    fn operation(&self) -> OVERLAPPED {
        OVERLAPPED {
            hEvent: raw(&self.event),
            ..Default::default()
        }
    }

    fn complete(
        &self,
        op: &OVERLAPPED,
        started: windows::core::Result<()>,
        timeout: Duration,
    ) -> io::Result<u32> {
        let handle = raw(&self.file);
        let mut bytes = 0;
        let error = match started {
            Ok(()) => {
                unsafe { GetOverlappedResult(handle, op, &mut bytes, false) }
                    .map_err(io::Error::other)?;
                return Ok(bytes);
            }
            Err(error) if error.code() != ERROR_IO_PENDING.to_hresult() => {
                return Err(io::Error::other(error));
            }
            Err(_) => {
                let ms = timeout.as_millis().clamp(1, (u32::MAX - 1) as u128) as u32;
                match unsafe { GetOverlappedResultEx(handle, op, &mut bytes, ms, false) } {
                    Ok(()) => return Ok(bytes),
                    Err(error) => error,
                }
            }
        };
        // Keep OVERLAPPED and its buffer alive until cancellation completes, even if I/O won the race.
        unsafe {
            let _ = CancelIoEx(handle, Some(op));
            if GetOverlappedResult(handle, op, &mut bytes, true).is_ok() {
                return Ok(bytes);
            }
        }
        if error.code() == windows::core::HRESULT::from_win32(WAIT_TIMEOUT.0) {
            Err(io::ErrorKind::TimedOut.into())
        } else {
            Err(io::Error::other(error))
        }
    }
}
