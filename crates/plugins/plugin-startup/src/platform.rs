use crate::config::QueueItem;
use windows::{
    core::{Interface, BSTR, PWSTR, VARIANT},
    Win32::{
        Foundation::{CloseHandle, FILETIME},
        System::{Com::*, Diagnostics::ToolHelp::*, SystemInformation::*, Threading::*},
        UI::Shell::*,
    },
};

/// 仅查询本线程所属桌面是否接收输入，不切换桌面。断开的会话也可能保留输入桌面。
pub fn desktop_visible() -> bool {
    use windows::Win32::{
        Foundation::{BOOL, HANDLE},
        System::{RemoteDesktop::*, StationsAndDesktops::*},
    };
    // SAFETY: 线程桌面为借用句柄，WTS 返回的缓冲区按长度读取并由 WTSFreeMemory 释放。
    unsafe {
        let Ok(desktop) = GetThreadDesktop(GetCurrentThreadId()) else {
            return false;
        };
        let mut input = BOOL::default();
        if GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_IO,
            Some(std::ptr::from_mut(&mut input).cast()),
            std::mem::size_of::<BOOL>() as u32,
            None,
        )
        .is_err()
            || !input.as_bool()
        {
            return false;
        }
        let mut ptr = PWSTR::null();
        let mut len = 0;
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSConnectState,
            &mut ptr,
            &mut len,
        )
        .is_err()
            || ptr.is_null()
        {
            return false;
        }
        let active = len as usize >= std::mem::size_of::<WTS_CONNECTSTATE_CLASS>()
            && ptr.0.cast::<WTS_CONNECTSTATE_CLASS>().read_unaligned() == WTSActive;
        WTSFreeMemory(ptr.0.cast());
        active
    }
}

/// 真实队列依赖 Explorer 的桌面派发接口，登录早期先等接口就绪。
pub fn shell_ready() -> bool {
    // SAFETY: 仅在后台等待线程初始化 COM，接口先于反初始化释放。
    unsafe {
        if CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_err() {
            return false;
        }
        let ready = desktop_shell().is_ok();
        CoUninitialize();
        ready
    }
}

fn quote(arg: &str) -> String {
    let mut s = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        if c == '\\' {
            slashes += 1;
            continue;
        }
        s.push_str(&"\\".repeat(if c == '"' { slashes * 2 + 1 } else { slashes }));
        slashes = 0;
        s.push(c);
    }
    s.push_str(&"\\".repeat(slashes * 2));
    s.push('"');
    s
}

// 通过当前桌面的 Explorer 派发，避免普通应用成为插件 Job 的子进程。
// ShellExecute 只确认派发，不能把 Explorer 的 PID 当成目标进程。
pub fn launch(item: &QueueItem) -> windows::core::Result<()> {
    let args = item
        .args
        .iter()
        .map(|a| quote(a))
        .collect::<Vec<_>>()
        .join(" ");
    // SAFETY: 每个工作线程独立初始化 STA，所有接口先于 CoUninitialize 释放。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = (|| {
            let app = desktop_shell()?;
            let empty = VARIANT::default();
            app.ShellExecute(
                &BSTR::from(item.command.as_str()),
                &VARIANT::from(args.as_str()),
                &empty,
                &VARIANT::from("open"),
                &VARIANT::from(if item.launch_minimized { 7i32 } else { 1i32 }),
            )
        })();
        CoUninitialize();
        result
    }
}
pub fn running(path: &str) -> bool {
    let Some(name) = std::path::Path::new(path).file_name() else {
        return false;
    };
    // SAFETY: 快照及进程句柄在本函数内关闭，缓冲区长度按 UTF-16 单元传入。
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return false;
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut found = false;
        while more.is_ok() {
            let n = entry
                .szExeFile
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..n])
                .eq_ignore_ascii_case(&name.to_string_lossy())
            {
                if let Ok(h) = OpenProcess(
                    PROCESS_QUERY_LIMITED_INFORMATION,
                    false,
                    entry.th32ProcessID,
                ) {
                    let mut buf = [0u16; 32768];
                    let mut len = buf.len() as u32;
                    found = QueryFullProcessImageNameW(
                        h,
                        PROCESS_NAME_WIN32,
                        PWSTR(buf.as_mut_ptr()),
                        &mut len,
                    )
                    .is_ok()
                        && String::from_utf16_lossy(&buf[..len as usize])
                            .eq_ignore_ascii_case(path);
                    let _ = CloseHandle(h);
                    if found {
                        break;
                    }
                }
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        let _ = CloseHandle(snapshot);
        found
    }
}
fn sample() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = Default::default();
    // SAFETY: 三个计数器均指向独立可写的 FILETIME。
    unsafe {
        GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)).ok()?;
    }
    let ticks = |v: FILETIME| ((v.dwHighDateTime as u64) << 32) | v.dwLowDateTime as u64;
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}
pub fn busy() -> bool {
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: dwLength 与目标结构体大小一致。
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() && m.dwMemoryLoad >= 90 {
        return true;
    }
    let Some((idle, total)) = sample() else {
        return false;
    };
    std::thread::sleep(std::time::Duration::from_millis(200));
    sample().is_some_and(|(i, t)| i.saturating_sub(idle) * 100 < t.saturating_sub(total) * 15)
}
#[test]
fn argv_roundtrip() {
    let args = ["", "a b", "a\"b", r"C:\folder name\", r#"a\\"b"#];
    let raw = format!("test.exe {}", args.map(quote).join(" "));
    assert_eq!(crate::registry::split_command_line(&raw).1, args);
}

// 调用方必须已进入 STA，接口不能跨线程传递。
unsafe fn desktop_shell() -> windows::core::Result<IShellDispatch2> {
    let shell: IShellWindows = CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
    let empty = VARIANT::default();
    let desktop = shell.FindWindowSW(
        &VARIANT::from(0i32),
        &empty,
        SWC_DESKTOP,
        &mut 0,
        SWFO_NEEDDISPATCH,
    )?;
    let provider: IServiceProvider = desktop.cast()?;
    let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
    let view = browser.QueryActiveShellView()?;
    let dispatch: IDispatch = view.GetItemObject(SVGIO_BACKGROUND)?;
    let folder: IShellFolderViewDual = dispatch.cast()?;
    let app: IShellDispatch2 = folder.Application()?.cast()?;

    Ok(app)
}
pub fn target(path: &str) -> Option<String> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return Some(path.into());
    }
    // SAFETY: 只读取本地快捷方式，不解析交互式提示，不实际启动。
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().ok()?;
        let result = (|| {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
            let file: IPersistFile = link.cast().ok()?;
            file.Load(&windows::core::HSTRING::from(path), STGM_READ)
                .ok()?;
            let mut buf = [0u16; 32768];
            link.GetPath(&mut buf, std::ptr::null_mut(), 0).ok()?;
            let len = buf.iter().position(|v| *v == 0)?;
            (len > 0).then(|| String::from_utf16_lossy(&buf[..len]))
        })();
        CoUninitialize();
        result
    }
}
#[test]
#[ignore = "需要已登录的 Windows 桌面，仅获取 Explorer 接口"]
fn explorer_dispatch_available() {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        let result = desktop_shell().map(drop);
        CoUninitialize();
        result.unwrap();
    }
}
#[test]
fn detects_current_executable() {
    assert!(running(&std::env::current_exe().unwrap().to_string_lossy()));
}

#[test]
#[ignore = "需要已解锁的 Windows 交互桌面"]
fn unlocked_session_is_visible() {
    assert!(desktop_visible());
    assert!(shell_ready());
}
