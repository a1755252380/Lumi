use std::{
    fs, io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{LazyLock, Mutex},
};

use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, HANDLE, HLOCAL, LocalFree,
            WAIT_OBJECT_0,
        },
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, TOKEN_QUERY, TOKEN_USER,
            TokenUser,
        },
        System::{
            Registry::{HKEY_CURRENT_USER, REG_SZ, RegDeleteKeyValueW, RegSetKeyValueW},
            Threading::{
                ABOVE_NORMAL_PRIORITY_CLASS, GetCurrentProcess, GetExitCodeProcess,
                NORMAL_PRIORITY_CLASS, OpenProcessToken, SetPriorityClass, WaitForSingleObject,
            },
        },
        UI::{
            Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

/// 计划任务名称；与 `installer/Lumi.iss` 卸载清理保持一致
pub const AUTOSTART_TASK_NAME: &str = "LumiAutoStart";
/// Task Scheduler 优先级：4 对应 ABOVE_NORMAL_PRIORITY_CLASS（系统默认为 7 / Below Normal）
const HIGH_PRIORITY_TASK_LEVEL: u8 = 4;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const ELEVATED_WAIT_TIMEOUT_MS: u32 = 30_000;

#[derive(Clone, Copy)]
struct PendingSync {
    enabled: bool,
    high_priority: bool,
    allow_elevation: bool,
}

struct SyncQueue {
    running: bool,
    pending: Option<PendingSync>,
}

static SYNC_QUEUE: LazyLock<Mutex<SyncQueue>> = LazyLock::new(|| {
    Mutex::new(SyncQueue {
        running: false,
        pending: None,
    })
});

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// 异步串行同步开机自启配置，避免在 Win32 UI 线程上阻塞等待 `schtasks` 或 UAC 授权弹窗。
/// 连续快速切换时自动合并中间状态，仅执行最新一次请求。
pub fn sync_autostart_async(enabled: bool, high_priority: bool, allow_elevation: bool) {
    let mut queue = SYNC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
    let merged_elevation = queue
        .pending
        .map_or(allow_elevation, |prev| prev.allow_elevation || allow_elevation);
    queue.pending = Some(PendingSync {
        enabled,
        high_priority,
        allow_elevation: merged_elevation,
    });
    if queue.running {
        return;
    }
    queue.running = true;
    drop(queue);

    let _ = std::thread::Builder::new()
        .name("lumi-autostart-sync".into())
        .spawn(|| loop {
            let next = {
                let mut queue = SYNC_QUEUE.lock().unwrap_or_else(|e| e.into_inner());
                match queue.pending.take() {
                    Some(req) => req,
                    None => {
                        queue.running = false;
                        return;
                    }
                }
            };
            if let Err(error) = set_autostart(next.enabled, next.high_priority, next.allow_elevation)
            {
                eprintln!("Unable to configure Lumi startup: {error}");
            }
        });
}

/// 根据高优先级自启设置调整当前进程调度优先级。
/// 由计划任务以 `<Priority>4</Priority>` 启动时已默认生效，此处保证手动启动或热切换后行为一致。
pub fn apply_process_priority(high_priority: bool) {
    let class = if high_priority {
        ABOVE_NORMAL_PRIORITY_CLASS
    } else {
        NORMAL_PRIORITY_CLASS
    };
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), class) };
}

/// 同步开机自启状态：
/// - `enabled = false`：清理注册表 `Run` 项与计划任务（仅在计划任务存在时删除）。
/// - `enabled = true, high_priority = false`：使用 `HKCU\...\Run` 常规自启，并清理已有计划任务。
/// - `enabled = true, high_priority = true`：使用 Windows 计划任务（`LogonTrigger` + 优先级 4）
///   跳过 Explorer 的启动延迟提前自启，成功后移除注册表 `Run` 项防止双开；若注册失败则回退保留注册表 `Run` 项。
pub fn set_autostart(enabled: bool, high_priority: bool, allow_elevation: bool) -> io::Result<()> {
    if !enabled {
        let reg_res = set_registry_run(false);
        let task_res = if scheduled_task_exists() {
            delete_scheduled_task(allow_elevation)
        } else {
            Ok(())
        };
        return reg_res.and(task_res);
    }

    if !high_priority {
        let reg_res = set_registry_run(true);
        let task_res = if scheduled_task_exists() {
            delete_scheduled_task(allow_elevation)
        } else {
            Ok(())
        };
        return reg_res.and(task_res);
    }

    let exe = std::env::current_exe()?;
    if let Some(existing_xml) = query_scheduled_task_xml()
        && task_xml_matches(&existing_xml, &exe)
    {
        // 计划任务已就绪且路径/优先级一致：不触发 UAC，仅确保移除注册表 Run 避免重复启动
        return set_registry_run(false);
    }

    match install_scheduled_task(&exe, allow_elevation) {
        Ok(()) => set_registry_run(false),
        Err(error) => {
            // 计划任务注册失败（例如用户取消 UAC 授权）时回退至常规注册表自启，避免丢失自启能力
            let _ = set_registry_run(true);
            Err(error)
        }
    }
}

fn set_registry_run(enabled: bool) -> io::Result<()> {
    const KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
    const NAME: PCWSTR = w!("Lumi");
    // 兼容清理更名前旧版 AetherBar 写入的开机自启项，避免重复启动或残留失效项
    const LEGACY_NAME: PCWSTR = w!("AetherBar");

    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, LEGACY_NAME) };

    let result = if enabled {
        let exe = std::env::current_exe()?;
        let command: Vec<u16> = [b'"' as u16]
            .into_iter()
            .chain(exe.as_os_str().encode_wide())
            .chain("\" --lumi-login".encode_utf16())
            .chain([0])
            .collect();
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                KEY,
                NAME,
                REG_SZ.0,
                Some(command.as_ptr().cast()),
                (command.len() * size_of::<u16>()) as u32,
            )
        }
    } else {
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, KEY, NAME) }
    };
    if result == ERROR_SUCCESS || (!enabled && result == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result.0 as i32))
    }
}

fn scheduled_task_exists() -> bool {
    Command::new("schtasks.exe")
        .args(["/Query", "/TN", AUTOSTART_TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .is_ok_and(|out| out.status.success())
}

fn query_scheduled_task_xml() -> Option<String> {
    let output = Command::new("schtasks.exe")
        .args(["/Query", "/TN", AUTOSTART_TASK_NAME, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    Some(decode_schtasks_output(&output.stdout))
}

fn install_scheduled_task(exe: &Path, allow_elevation: bool) -> io::Result<()> {
    let user_sid = current_user_sid()?;
    let xml = build_task_xml(&user_sid, exe);
    let xml_path = std::env::temp_dir().join(format!(
        "lumi-autostart-{}-{}.xml",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    write_utf16le_bom(&xml_path, &xml)?;
    let _guard = TempFileGuard(xml_path.clone());

    let xml_str = xml_path.to_string_lossy();
    let direct = Command::new("schtasks.exe")
        .args(["/Create", "/TN", AUTOSTART_TASK_NAME, "/XML", &xml_str, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if direct.status.success() {
        return Ok(());
    }

    if !allow_elevation {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "创建高优先级自启计划任务需要管理员权限：{}",
                decode_schtasks_output(&direct.stderr).trim()
            ),
        ));
    }

    let params = format!(
        "/Create /TN \"{AUTOSTART_TASK_NAME}\" /XML \"{}\" /F",
        xml_str
    );
    run_elevated_schtasks(&params)
}

fn delete_scheduled_task(allow_elevation: bool) -> io::Result<()> {
    let direct = Command::new("schtasks.exe")
        .args(["/Delete", "/TN", AUTOSTART_TASK_NAME, "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if direct.status.success() || !scheduled_task_exists() {
        return Ok(());
    }

    if !allow_elevation {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "移除高优先级自启计划任务需要管理员权限：{}",
                decode_schtasks_output(&direct.stderr).trim()
            ),
        ));
    }

    let params = format!("/Delete /TN \"{AUTOSTART_TASK_NAME}\" /F");
    run_elevated_schtasks(&params)
}

/// 通过 `ShellExecuteExW("runas")` 静默提权执行 `schtasks.exe` 并等待完成。
fn run_elevated_schtasks(params: &str) -> io::Result<()> {
    let file_w: Vec<u16> = "schtasks.exe\0".encode_utf16().collect();
    let params_w: Vec<u16> = params.encode_utf16().chain(std::iter::once(0)).collect();

    let mut sei = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file_w.as_ptr()),
        lpParameters: PCWSTR(params_w.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };

    unsafe { ShellExecuteExW(&mut sei) }.map_err(|err| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("未能获取管理员授权以更新自启计划任务：{err}"),
        )
    })?;

    if sei.hProcess.is_invalid() {
        return Ok(());
    }

    let wait = unsafe { WaitForSingleObject(sei.hProcess, ELEVATED_WAIT_TIMEOUT_MS) };
    let mut exit_code = 1u32;
    let got_code = unsafe { GetExitCodeProcess(sei.hProcess, &mut exit_code) }.is_ok();
    let _ = unsafe { CloseHandle(sei.hProcess) };

    if wait != WAIT_OBJECT_0 {
        return Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "等待计划任务命令执行超时",
        ));
    }
    if got_code && exit_code == 0 {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "schtasks 提权执行失败（退出码 {exit_code}）"
        )))
    }
}

/// 获取当前登录用户的 Windows SID 字符串（例如 `S-1-5-21-...`），兼容本地账户、微软账户与域账户。
fn current_user_sid() -> io::Result<String> {
    let mut token = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }
        .map_err(|e| io::Error::other(format!("OpenProcessToken failed: {e}")))?;

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
    let _token_guard = HandleGuard(token);

    let mut needed = 0u32;
    let _ = unsafe { GetTokenInformation(token, TokenUser, None, 0, &mut needed) };
    if needed == 0 {
        return Err(io::Error::other("GetTokenInformation returned zero length"));
    }

    let mut buffer = vec![0u8; needed as usize];
    unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )
    }
    .map_err(|e| io::Error::other(format!("GetTokenInformation failed: {e}")))?;

    let token_user = unsafe { &*(buffer.as_ptr().cast::<TOKEN_USER>()) };
    let mut sid_ptr = PWSTR::null();
    unsafe { ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) }
        .map_err(|e| io::Error::other(format!("ConvertSidToStringSidW failed: {e}")))?;

    let sid = unsafe { sid_ptr.to_string() }
        .map_err(|e| io::Error::other(format!("Invalid SID UTF-16: {e}")));
    let _ = unsafe { LocalFree(HLOCAL(sid_ptr.0.cast())) };
    sid
}

fn write_utf16le_bom(path: &Path, content: &str) -> io::Result<()> {
    let mut bytes = Vec::with_capacity(2 + content.len() * 2);
    bytes.extend_from_slice(&[0xFF, 0xFE]);
    for unit in content.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(path, bytes)
}

fn decode_schtasks_output(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    if bytes.len() >= 4 && bytes[0] != 0 && bytes[1] == 0 && bytes[2] != 0 && bytes[3] == 0 {
        let units: Vec<u16> = bytes
            .as_chunks::<2>().0.iter()
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        return String::from_utf16_lossy(&units);
    }
    String::from_utf8_lossy(bytes).into_owned()
}

fn escape_xml(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn unescape_xml(input: &str) -> String {
    input
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

fn build_task_xml(user_sid: &str, exe: &Path) -> String {
    let exe_str = exe.to_string_lossy();
    let command = if exe_str.chars().any(char::is_whitespace) {
        format!("\"{exe_str}\"")
    } else {
        exe_str.into_owned()
    };
    let working_dir = exe
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();

    let sid_escaped = escape_xml(user_sid);
    let cmd_escaped = escape_xml(&command);
    let dir_escaped = escape_xml(&working_dir);
    let dir_tag = if dir_escaped.is_empty() {
        String::new()
    } else {
        format!("\n      <WorkingDirectory>{dir_escaped}</WorkingDirectory>")
    };

    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\r\n\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\r\n\
  <RegistrationInfo>\r\n\
    <Description>Lumi (微光) 高优先级开机自启动</Description>\r\n\
  </RegistrationInfo>\r\n\
  <Triggers>\r\n\
    <LogonTrigger>\r\n\
      <Enabled>true</Enabled>\r\n\
      <UserId>{sid_escaped}</UserId>\r\n\
    </LogonTrigger>\r\n\
  </Triggers>\r\n\
  <Principals>\r\n\
    <Principal id=\"Author\">\r\n\
      <UserId>{sid_escaped}</UserId>\r\n\
      <LogonType>InteractiveToken</LogonType>\r\n\
      <RunLevel>LeastPrivilege</RunLevel>\r\n\
    </Principal>\r\n\
  </Principals>\r\n\
  <Settings>\r\n\
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>\r\n\
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\r\n\
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>\r\n\
    <AllowHardTerminate>true</AllowHardTerminate>\r\n\
    <StartWhenAvailable>true</StartWhenAvailable>\r\n\
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>\r\n\
    <IdleSettings>\r\n\
      <StopOnIdleEnd>false</StopOnIdleEnd>\r\n\
      <RestartOnIdle>false</RestartOnIdle>\r\n\
    </IdleSettings>\r\n\
    <AllowStartOnDemand>true</AllowStartOnDemand>\r\n\
    <Enabled>true</Enabled>\r\n\
    <Hidden>false</Hidden>\r\n\
    <RunOnlyIfIdle>false</RunOnlyIfIdle>\r\n\
    <WakeToRun>false</WakeToRun>\r\n\
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>\r\n\
    <Priority>{HIGH_PRIORITY_TASK_LEVEL}</Priority>\r\n\
  </Settings>\r\n\
  <Actions Context=\"Author\">\r\n\
    <Exec>\r\n\
      <Command>{cmd_escaped}</Command><Arguments>--lumi-login</Arguments>{dir_tag}\r\n\
    </Exec>\r\n\
  </Actions>\r\n\
</Task>\r\n"
    )
}

fn extract_xml_tag<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let start = xml.find(&open)? + open.len();
    let end = xml[start..].find(&close)? + start;
    Some(&xml[start..end])
}

fn task_xml_matches(xml: &str, exe: &Path) -> bool {
    if extract_xml_tag(xml, "Arguments") != Some("--lumi-login") {
        return false;
    }
    let Some(cmd) = extract_xml_tag(xml, "Command") else {
        return false;
    };
    let Some(priority) = extract_xml_tag(xml, "Priority") else {
        return false;
    };
    if priority.trim() != HIGH_PRIORITY_TASK_LEVEL.to_string() {
        return false;
    }
    let normalized = unescape_xml(cmd.trim());
    let unquoted = normalized.trim().trim_matches('"');
    unquoted.eq_ignore_ascii_case(&exe.to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_and_matches_high_priority_task_xml() {
        let exe = Path::new(r"C:\Program Files\Lumi & Co\lumi.exe");
        let xml = build_task_xml("S-1-5-21-1000", exe);
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<Priority>4</Priority>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>"));
        assert!(xml.contains("<RunLevel>LeastPrivilege</RunLevel>"));
        assert!(task_xml_matches(&xml, exe));
        assert!(!task_xml_matches(&xml, Path::new(r"D:\Other\lumi.exe")));
    }

    #[test]
    fn rejects_default_low_priority_task_xml() {
        let exe = Path::new(r"D:\Lumi\lumi.exe");
        let xml = build_task_xml("S-1-5-21-1000", exe)
            .replace("<Priority>4</Priority>", "<Priority>7</Priority>");
        assert!(!task_xml_matches(&xml, exe));
    }

    #[test]
    fn decodes_utf16le_bom_and_utf8_schtasks_output() {
        let sample = "<?xml version=\"1.0\"?><Task/>";
        let mut utf16 = vec![0xFF, 0xFE];
        for unit in sample.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(decode_schtasks_output(&utf16), sample);
        assert_eq!(decode_schtasks_output(sample.as_bytes()), sample);
    }
}
